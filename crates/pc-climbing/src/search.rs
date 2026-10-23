//! ISMCTS adapter for climbing games: determinization from a player's view,
//! pruned candidate moves, and a cheap rollout policy.

use std::marker::PhantomData;

use pc_ai::{search_stats, SearchConfig, SearchGame};
use pc_core::{Card, Level, Rng, Seat};
use rand::seq::SliceRandom;

use crate::combo::{Combo, ComboKind, ComboRules};
use crate::query::sort_for_hints;
use crate::trick::TrickPlay;

#[derive(Clone)]
pub struct ClimbState<R: ComboRules + Clone> {
    pub rules: R,
    pub trick: TrickPlay,
    pub teams: bool,
    /// Play rollouts with the full Normal heuristic (accurate but slower;
    /// worthwhile once hands are small).
    pub heuristic_rollout: bool,
}

impl<R: ComboRules + Clone> ClimbState<R> {
    fn deal_over(&self) -> bool {
        let t = &self.trick;
        if self.teams {
            (0..2).any(|team| t.finished.iter().filter(|&&s| s as usize % 2 == team).count() == 2)
        } else {
            t.finished.len() + 1 >= t.players()
        }
    }

    fn ranking(&self) -> Vec<Seat> {
        let t = &self.trick;
        let mut r = t.finished.clone();
        let mut rest: Vec<Seat> = (0..t.players() as Seat).filter(|s| !r.contains(s)).collect();
        rest.sort_by_key(|&s| t.hands[s as usize].len());
        r.extend(rest);
        r
    }
}

pub struct Climb<R>(PhantomData<R>);

/// `None` = pass.
pub type Move = Option<Combo>;

impl<R: ComboRules + Clone> SearchGame for Climb<R> {
    type State = ClimbState<R>;
    type Action = Move;

    fn actor(s: &Self::State) -> Option<Seat> {
        (!s.deal_over()).then_some(s.trick.turn)
    }

    fn actions(s: &Self::State, seat: Seat) -> Vec<Move> {
        let t = &s.trick;
        let hand = &t.hands[seat as usize];
        let last = t.last.as_ref().map(|(_, c)| c);
        let mut plays = s.rules.responses(hand, last);
        sort_for_hints(&s.rules, &mut plays);
        let mut seen: Vec<Combo> = Vec::new();
        let (mut normal, mut bombs) = (0, 0);
        for c in plays {
            if seen.iter().any(|x| x.same_play(&c)) {
                continue;
            }
            let keep = if c.is_bomb() { bombs < 3 } else { normal < 14 };
            if keep || c.size() == hand.len() {
                if c.is_bomb() {
                    bombs += 1;
                } else {
                    normal += 1;
                }
                seen.push(c);
            }
        }
        let mut out: Vec<Move> = seen.into_iter().map(Some).collect();
        if last.is_some() {
            out.insert(0, None);
        }
        out
    }

    fn apply(s: &mut Self::State, seat: Seat, a: &Move) {
        let _ = match a {
            Some(c) => s.trick.play(seat, c, &s.rules),
            None => s.trick.pass(seat),
        };
    }

    fn rollout_action(s: &Self::State, seat: Seat, rng: &mut Rng) -> Move {
        fast_move(&s.rules, &s.trick, seat, s.teams, rng)
    }

    fn rewards(s: &Self::State) -> Vec<f32> {
        let n = s.trick.players();
        let ranking = s.ranking();
        let place = |seat: Seat| ranking.iter().position(|&x| x == seat).unwrap();
        if s.teams {
            let winner = ranking[0] as usize % 2;
            let partner_place = place((ranking[0] + 2) % 4);
            let up = [0.0, 3.0, 2.0, 1.0][partner_place];
            (0..n).map(|p| if p % 2 == winner { 0.5 + up / 6.0 } else { 0.5 - up / 6.0 }).collect()
        } else {
            (0..n as Seat).map(|p| 1.0 - place(p) as f32 / (n - 1) as f32).collect()
        }
    }
}

/// Cheap policy: lead the lowest rank group; follow singles/pairs/triples with
/// the cheapest same-size group; otherwise pass. Never overplays a partner.
fn fast_move<R: ComboRules>(rules: &R, t: &TrickPlay, seat: Seat, teams: bool, rng: &mut Rng) -> Move {
    let hand = &t.hands[seat as usize];
    let mut by_order: Vec<(u8, Vec<Card>)> = Vec::new();
    for &c in hand {
        let o = rules.order(c);
        match by_order.iter_mut().find(|(k, v)| *k == o && v[0].rank == c.rank) {
            Some((_, v)) => v.push(c),
            None => by_order.push((o, vec![c])),
        }
    }
    by_order.sort_by_key(|(o, _)| *o);
    let as_combo = |cards: &[Card], kind: ComboKind| {
        rules.classify(cards).into_iter().find(|c| c.kind == kind)
    };
    match &t.last {
        None => {
            // Occasionally lead a random group to diversify rollouts.
            let idx = if rand::Rng::gen_bool(rng, 0.2) { rand::Rng::gen_range(rng, 0..by_order.len()) } else { 0 };
            let (_, group) = &by_order[idx];
            let n = group.len().min(3);
            let kind = [ComboKind::Single, ComboKind::Pair, ComboKind::Triple][n - 1];
            as_combo(&group[..n], kind).or_else(|| as_combo(&group[..1], ComboKind::Single))
        }
        Some((top_seat, top)) => {
            if teams && (*top_seat + 2) % 4 == seat {
                return None;
            }
            let need = match top.kind {
                ComboKind::Single => 1,
                ComboKind::Pair => 2,
                ComboKind::Triple => 3,
                _ => usize::MAX,
            };
            let follow = if need == usize::MAX {
                // Straights, 木板, planes…: take the cheapest same-kind answer so
                // rollouts don't treat these combos as unbeatable.
                let mut answers: Vec<Combo> = rules.responses(hand, Some(top)).into_iter().filter(|c| !c.is_bomb()).collect();
                sort_for_hints(rules, &mut answers);
                answers.into_iter().next()
            } else {
                by_order
                    .iter()
                    .filter(|(_, g)| g.len() >= need && g.len() < 4)
                    .find_map(|(_, g)| as_combo(&g[..need], top.kind).filter(|c| rules.beats(c, top)))
            };
            if follow.is_some() {
                return follow;
            }
            // Bomb when an opponent is about to go out.
            let n = t.players() as Seat;
            let threatened = (0..n).any(|s| {
                s != seat && (!teams || (s + 2) % 4 != seat) && t.is_active(s) && t.hands[s as usize].len() <= 4
            });
            if !threatened {
                return None;
            }
            by_order
                .iter()
                .filter(|(_, g)| g.len() >= 4)
                .find_map(|(_, g)| as_combo(g, ComboKind::Bomb).filter(|c| rules.beats(c, top)))
        }
    }
}

/// Inputs for sampling the hidden hands.
pub struct Knowledge<'a> {
    pub me: Seat,
    pub deck: Vec<Card>,
    pub my_hand: &'a [Card],
    pub played: &'a [Card],
    pub hand_counts: &'a [usize],
    /// Cards known to sit in a particular hand (e.g. tribute exchanges).
    pub known: Vec<(Seat, Card)>,
}

pub fn determinize(k: &Knowledge, rng: &mut Rng) -> Vec<Vec<Card>> {
    let mut pool = k.deck.clone();
    for c in k.my_hand.iter().chain(k.played) {
        if let Some(i) = pool.iter().position(|x| x == c) {
            pool.swap_remove(i);
        }
    }
    let n = k.hand_counts.len();
    let mut hands: Vec<Vec<Card>> = vec![Vec::new(); n];
    hands[k.me as usize] = k.my_hand.to_vec();
    for &(s, c) in &k.known {
        if s != k.me && hands[s as usize].len() < k.hand_counts[s as usize] {
            if let Some(i) = pool.iter().position(|x| *x == c) {
                hands[s as usize].push(pool.swap_remove(i));
            }
        }
    }
    pool.shuffle(rng);
    for (s, hand) in hands.iter_mut().enumerate() {
        if s == k.me as usize {
            continue;
        }
        while hand.len() < k.hand_counts[s] {
            match pool.pop() {
                Some(c) => hand.push(c),
                None => break,
            }
        }
        hand.sort();
    }
    hands
}

pub fn iterations(level: Level) -> usize {
    match level {
        Level::Easy | Level::Normal => 0,
        Level::Hard => 300,
        Level::Master => 900,
    }
}

/// Choose a move by ISMCTS. When `anchored`, the heuristic's choice is kept unless
/// the search clearly prefers another (long 掼蛋 deals make rollouts noisy); an alternative
/// is only preferred when the search rates it clearly better (search noise in
/// long deals otherwise costs more than it gains). `base` is the current trick
/// as this player sees it; hidden hands are resampled each iteration.
#[allow(clippy::too_many_arguments)] // all are distinct inputs of one decision
pub fn search_move<R: ComboRules + Clone>(
    rules: &R,
    base: &TrickPlay,
    teams: bool,
    knowledge: &Knowledge,
    level: Level,
    heuristic: &Move,
    anchored: bool,
    heuristic_rollout: bool,
    rng: &mut Rng,
) -> Option<Move> {
    let cfg = SearchConfig { iterations: iterations(level), ..SearchConfig::default() };
    let stats = search_stats::<Climb<R>>(
        knowledge.me,
        |rng| {
            let mut trick = base.clone();
            trick.hands = determinize(knowledge, rng);
            ClimbState { rules: rules.clone(), trick, teams, heuristic_rollout }
        },
        cfg,
        rng,
    );
    let same = |a: &Move, b: &Move| match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.same_play(y),
        _ => false,
    };
    if !anchored {
        return stats.into_iter().max_by(|a, b| a.1.partial_cmp(&b.1).unwrap()).map(|s| s.0);
    }
    let anchor = stats.iter().find(|(a, _, _)| same(a, heuristic)).map(|s| s.2);
    let (best, visits, value) = stats.into_iter().max_by(|a, b| a.1.partial_cmp(&b.1).unwrap())?;
    let min_visits = cfg.iterations as f32 * 0.15;
    match anchor {
        // Override only with a clear, well-sampled improvement.
        Some(h) if !same(&best, heuristic) && value >= h + 0.08 && visits >= min_visits => Some(best),
        // Also when the heuristic move was pruned from the candidates: keep it.
        _ => Some(heuristic.clone()),
    }
}
