//! ISMCTS adapter for climbing games: determinization from a player's view,
//! pruned candidate moves, and a cheap rollout policy.

use std::marker::PhantomData;

use pc_ai::{search_stats, SearchConfig, SearchGame};
use pc_core::{Card, Level, Rng, Seat};
use rand::seq::SliceRandom;

use crate::combo::{Combo, ComboKind, ComboRules, Teams};
use crate::query::sort_for_hints;
use crate::trick::{PassRecord, TrickPlay};

#[derive(Clone)]
pub struct ClimbState<R: ComboRules + Clone> {
    pub rules: R,
    pub trick: TrickPlay,
    pub teams: Teams,
    /// Play rollouts with the full Normal heuristic (accurate but slower;
    /// worthwhile once hands are small).
    pub heuristic_rollout: bool,
}

impl<R: ComboRules + Clone> ClimbState<R> {
    fn deal_over(&self) -> bool {
        let t = &self.trick;
        match self.teams {
            Teams::Opposite => (0..2).any(|team| t.finished.iter().filter(|&&s| s as usize % 2 == team).count() == 2),
            Teams::None => t.finished.len() + 1 >= t.players(),
            // 斗地主: the deal ends as soon as anyone goes out.
            Teams::Landlord(_) => !t.finished.is_empty(),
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
        match s.teams {
            Teams::Opposite => {
                let winner = ranking[0] as usize % 2;
                let partner_place = place((ranking[0] + 2) % 4);
                let up = [0.0, 3.0, 2.0, 1.0][partner_place];
                (0..n).map(|p| if p % 2 == winner { 0.5 + up / 6.0 } else { 0.5 - up / 6.0 }).collect()
            }
            Teams::None => (0..n as Seat).map(|p| 1.0 - place(p) as f32 / (n - 1) as f32).collect(),
            Teams::Landlord(_) => {
                let first = ranking[0];
                (0..n as Seat).map(|p| if s.teams.allied(p, first, n) { 1.0 } else { 0.0 }).collect()
            }
        }
    }
}

/// Cheap policy: lead the lowest rank group; follow singles/pairs/triples with
/// the cheapest same-size group; otherwise pass. Never overplays a partner.
fn fast_move<R: ComboRules>(rules: &R, t: &TrickPlay, seat: Seat, teams: Teams, rng: &mut Rng) -> Move {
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
            if *top_seat != seat && teams.allied(*top_seat, seat, t.players()) {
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
                !teams.allied(s, seat, t.players()) && t.is_active(s) && t.hands[s as usize].len() <= 4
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
    /// Public passes: sampled hands should rarely be able to beat what a
    /// player declined (see [`determinize_with`]).
    pub passes: &'a [PassRecord],
    pub teams: Teams,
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

/// Samples per determinization when pass inference is on.
const INFERENCE_TRIES: usize = 10;

/// Could `hand` beat `combo` with a same-kind single / pair / triple? (Bombs
/// are ignored: players keep them on purpose.) Wild cards are not counted, so
/// this errs towards "could not".
fn could_beat<R: ComboRules>(rules: &R, hand: &[Card], combo: &Combo) -> bool {
    let need = match combo.kind {
        ComboKind::Single => 1,
        ComboKind::Pair => 2,
        ComboKind::Triple => 3,
        _ => return false,
    };
    let mut groups: Vec<(u8, u8, usize)> = Vec::new(); // (order, rank, count)
    for &c in hand {
        let o = rules.order(c);
        match groups.iter_mut().find(|g| g.0 == o && g.1 == c.rank) {
            Some(g) => g.2 += 1,
            None => groups.push((o, c.rank, 1)),
        }
    }
    groups.iter().any(|&(o, _, cnt)| o > combo.key && cnt >= need)
}

/// Like [`determinize`], but prefers samples consistent with the public
/// passes: a player who declined to beat an opponent's single / pair / triple
/// probably can't. (Hands only shrink during play, so a pass stays informative.)
/// Takes the most consistent of a few samples, so inference never blocks play.
pub fn determinize_with<R: ComboRules>(k: &Knowledge, rules: &R, rng: &mut Rng) -> Vec<Vec<Card>> {
    let n = k.hand_counts.len();
    let relevant: Vec<&PassRecord> = k
        .passes
        .iter()
        .filter(|p| p.seat != k.me && !k.teams.allied(p.seat, p.over, n))
        .filter(|p| matches!(p.combo.kind, ComboKind::Single | ComboKind::Pair | ComboKind::Triple))
        .collect();
    if relevant.is_empty() {
        return determinize(k, rng);
    }
    let mut best: Option<(usize, Vec<Vec<Card>>)> = None;
    for _ in 0..INFERENCE_TRIES {
        let hands = determinize(k, rng);
        let violations = relevant.iter().filter(|p| could_beat(rules, &hands[p.seat as usize], &p.combo)).count();
        if best.as_ref().is_none_or(|(v, _)| violations < *v) {
            let done = violations == 0;
            best = Some((violations, hands));
            if done {
                break;
            }
        }
    }
    best.expect("at least one sample").1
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
    teams: Teams,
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
            trick.hands = determinize_with(knowledge, rules, rng);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testrules::Toy;
    use pc_core::{cards, rng_from_seed};

    fn c(s: &str) -> Combo {
        Toy.classify(&cards(s)).into_iter().max_by_key(|c| c.kind).unwrap()
    }

    fn state(hands: &[&str], leader: Seat, teams: bool) -> ClimbState<Toy> {
        let partner_lead = teams;
        let teams = if teams { Teams::Opposite } else { Teams::None };
        let hands = hands.iter().map(|h| cards(h)).collect();
        ClimbState { rules: Toy, trick: TrickPlay::new(hands, leader, partner_lead), teams, heuristic_rollout: false }
    }

    #[test]
    fn deal_over_ranking_and_rewards() {
        let mut s = state(&["3S", "4S", "5S 6S"], 0, false);
        assert!(!s.deal_over());
        assert_eq!(Climb::<Toy>::actor(&s), Some(0));
        s.trick.finished = vec![1];
        s.trick.hands[1].clear();
        assert_eq!(s.ranking(), vec![1, 0, 2], "unfinished by cards left");
        s.trick.finished = vec![1, 0];
        assert!(s.deal_over());
        assert_eq!(Climb::<Toy>::actor(&s), None);
        assert_eq!(Climb::<Toy>::rewards(&s), vec![0.5, 1.0, 0.0]);

        let mut t = state(&["3S", "4S", "5S", "6S"], 0, true);
        t.trick.finished = vec![1];
        assert!(!t.deal_over());
        t.trick.finished = vec![1, 3];
        assert!(t.deal_over());
        let r = Climb::<Toy>::rewards(&t);
        assert_eq!(r, vec![0.0, 1.0, 0.0, 1.0], "双上");
        t.trick.finished = vec![0, 1, 2];
        let r = Climb::<Toy>::rewards(&t);
        assert!(r[0] > 0.5 && r[1] < 0.5 && (r[0] - (0.5 + 2.0 / 6.0)).abs() < 1e-6);
    }

    #[test]
    fn actions_are_pruned_and_include_pass() {
        let mut hand = String::new();
        for r in ["3", "4", "5", "6", "7", "8", "9", "T", "J", "Q", "K"] {
            hand += &format!("{r}S {r}H {r}D {r}C ");
        }
        let s = state(&[&hand, "AS"], 0, false);
        let acts = Climb::<Toy>::actions(&s, 0);
        assert!(acts.iter().all(Option::is_some), "no pass on lead");
        let bombs = acts.iter().filter(|a| a.as_ref().unwrap().is_bomb()).count();
        assert_eq!(bombs, 3);
        assert_eq!(acts.len(), 14 + 3);
        let mut s = state(&["AS 3D", "4S 5S"], 1, false);
        s.trick.play(1, &c("4S"), &Toy).unwrap();
        let acts = Climb::<Toy>::actions(&s, 0);
        assert_eq!(acts[0], None);
        assert_eq!(acts.len(), 2);
        // apply: plays and passes; illegal moves are ignored.
        Climb::<Toy>::apply(&mut s, 0, &None);
        assert_eq!(s.trick.turn, 1);
        Climb::<Toy>::apply(&mut s, 0, &Some(c("3D")));
        assert_eq!(s.trick.hands[0].len(), 2);
    }

    #[test]
    fn rollout_policy() {
        let mut rng = rng_from_seed(4);
        // Leading: a low group (or occasionally a random one).
        let s = state(&["3S 3H 3D 9C", "4S"], 0, false);
        for _ in 0..20 {
            let m = Climb::<Toy>::rollout_action(&s, 0, &mut rng).unwrap();
            assert!(m.cards == cards("3S 3H 3D") || m.cards == cards("9C"), "{m:?}");
        }
        // Following singles / pairs with the cheapest same-size group.
        let mut s = state(&["3S", "5S 5H 9D", "8C"], 0, false);
        s.trick.play(0, &c("3S"), &Toy).unwrap();
        assert_eq!(Climb::<Toy>::rollout_action(&s, 1, &mut rng).unwrap().cards, cards("5S"), "lowest group first");
        let mut s = state(&["3S 3D", "5S 5H 9D", "8C"], 0, false);
        s.trick.play(0, &c("3S 3D"), &Toy).unwrap();
        assert_eq!(Climb::<Toy>::rollout_action(&s, 1, &mut rng).unwrap().cards, cards("5S 5H"));
        // Straights: the cheapest same-kind answer.
        let mut s = state(&["3S 4S 5S", "6D 7D 8D 9D", "8C"], 0, false);
        s.trick.play(0, &c("3S 4S 5S"), &Toy).unwrap();
        assert_eq!(Climb::<Toy>::rollout_action(&s, 1, &mut rng).unwrap().cards, cards("6D 7D 8D"));
        // Never overplay the partner.
        let mut s = state(&["3S", "9S", "4S", "TS"], 0, true);
        s.trick.play(0, &c("3S"), &Toy).unwrap();
        s.trick.pass(1).unwrap();
        assert_eq!(Climb::<Toy>::rollout_action(&s, 2, &mut rng), None);
        // Can't follow: bomb only when an opponent is close to going out.
        let mut s = state(&["AS 2C", "7S 7H 7D 7C 3D", "8C 9C TC JC QC"], 0, false);
        s.trick.play(0, &c("AS"), &Toy).unwrap();
        assert_eq!(Climb::<Toy>::rollout_action(&s, 1, &mut rng).unwrap().kind, ComboKind::Bomb, "seat 0 has 1 card");
        let mut s = state(&["AS 2C 3C 4C 5C 6C", "7S 7H 7D 7C 3D", "8C 9C TC JC QC"], 0, false);
        s.trick.play(0, &c("AS"), &Toy).unwrap();
        assert_eq!(Climb::<Toy>::rollout_action(&s, 1, &mut rng), None, "nobody close: pass");
    }

    #[test]
    fn determinize_respects_counts_and_known_cards() {
        let deck = pc_core::build_deck(1, false);
        let my_hand = cards("3S 4S");
        let played = cards("5S");
        let counts = [2, 3, 4];
        let k = Knowledge {
            me: 0,
            deck: deck.clone(),
            my_hand: &my_hand,
            played: &played,
            hand_counts: &counts,
            // Mine (ignored), a known card for seat 2, and a card no longer in the pool.
            known: vec![(0, Card::new(9, pc_core::Suit::Hearts)), (2, Card::new(13, pc_core::Suit::Hearts)), (1, Card::new(5, pc_core::Suit::Spades))],
            passes: &[],
            teams: Teams::None,
        };
        let mut rng = rng_from_seed(5);
        let hands = determinize(&k, &mut rng);
        assert_eq!(hands[0], my_hand);
        assert_eq!(hands.iter().map(Vec::len).collect::<Vec<_>>(), vec![2, 3, 4]);
        assert!(hands[2].contains(&Card::new(13, pc_core::Suit::Hearts)));
        let all: Vec<Card> = hands.concat();
        assert!(!all.contains(&cards("5S")[0]));
        // Pool runs dry: hands are filled as far as possible.
        let tiny = cards("3S 4S 5S");
        let big = [1, 10];
        let k = Knowledge { me: 0, deck: tiny, my_hand: &my_hand[..1], played: &[], hand_counts: &big, known: vec![], passes: &[], teams: Teams::None };
        assert_eq!(determinize(&k, &mut rng)[1].len(), 2);
    }

    #[test]
    fn passes_steer_the_sampled_hands() {
        // Seat 1 declined my pair of queens; seat 2 is my partner (Opposite, 4 seats)
        // and its passes over me are not informative.
        let deck = pc_core::build_deck(1, false);
        let my_hand = cards("2C 3C");
        let counts = [2usize, 12, 12, 12];
        let queens = Combo::new(ComboKind::Pair, 12, 1, cards("QS QH"));
        let over_nine = PassRecord { seat: 1, over: 0, combo: queens.clone() };
        let partner = PassRecord { seat: 2, over: 0, combo: queens };
        let passes = [over_nine, partner];
        let k = Knowledge { me: 0, deck, my_hand: &my_hand, played: &[], hand_counts: &counts, known: vec![], passes: &passes, teams: Teams::Opposite };
        let mut rng = rng_from_seed(9);
        let (mut consistent, mut plain) = (0, 0);
        for _ in 0..200 {
            let with = determinize_with(&k, &Toy, &mut rng);
            let without = determinize(&k, &mut rng);
            consistent += usize::from(!could_beat(&Toy, &with[1], &passes[0].combo));
            plain += usize::from(!could_beat(&Toy, &without[1], &passes[0].combo));
        }
        assert!(consistent > plain + 20, "inference: {consistent} vs {plain} consistent samples");
        // Kinds other than single/pair/triple are not used; no passes → plain sampling.
        assert!(!could_beat(&Toy, &cards("AS AH"), &Combo::new(ComboKind::Straight, 5, 5, vec![])));
        let k2 = Knowledge { passes: &[], ..k };
        assert_eq!(determinize_with(&k2, &Toy, &mut rng_from_seed(1)), determinize(&k2, &mut rng_from_seed(1)));
    }

    #[test]
    fn search_moves() {
        assert_eq!((iterations(Level::Easy), iterations(Level::Normal)), (0, 0));
        assert!(iterations(Level::Master) > iterations(Level::Hard));
        let mut rng = rng_from_seed(6);
        // Me: a winning straight vs. weak singles. The opponent holds one card.
        let base = TrickPlay::new(vec![cards("3S 4S 5S 6S"), Vec::new()], 0, false);
        let my_hand = cards("3S 4S 5S 6S");
        let counts = [4, 1];
        let k = Knowledge { me: 0, deck: pc_core::build_deck(1, false), my_hand: &my_hand, played: &[], hand_counts: &counts, known: vec![], passes: &[], teams: Teams::None };
        let heuristic = Some(c("3S"));
        let free = search_move(&Toy, &base, Teams::None, &k, Level::Hard, &heuristic, false, false, &mut rng).unwrap();
        assert_eq!(free.unwrap().kind, ComboKind::Straight, "a straight the lone card can't answer wins");
        let anchored = search_move(&Toy, &base, Teams::None, &k, Level::Hard, &heuristic, true, false, &mut rng).unwrap();
        assert_eq!(anchored.unwrap().kind, ComboKind::Straight, "a clearly better move overrides the anchor");
        // A heuristic move pruned from the candidates is kept.
        let pruned = Some(Combo::new(ComboKind::Bomb, 2, 1, cards("2S 2H 2D 2C")));
        let kept = search_move(&Toy, &base, Teams::None, &k, Level::Hard, &pruned, true, false, &mut rng).unwrap();
        assert_eq!(kept, pruned);
        // Anchored on the best move: keeps it.
        let best = Some(c("3S 4S 5S 6S"));
        assert_eq!(search_move(&Toy, &base, Teams::None, &k, Level::Hard, &best, true, false, &mut rng).unwrap(), best);
    }
}
