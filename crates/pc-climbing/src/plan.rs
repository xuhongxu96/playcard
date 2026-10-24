//! Hand planning and the heuristic climbing-game policy.
//!
//! The planner splits a hand into the cheapest set of "core" combos (singles,
//! pairs, triples, straights, bombs...) via memoised search on the lowest card,
//! then lets triples absorb kickers. The resulting cost (≈ number of turns
//! needed to shed the hand, discounted for strong combos) drives every
//! heuristic decision.

use std::collections::HashMap;

use pc_core::{random_index, remove_cards, Card, Level, Rng, Seat};
use rand::Rng as _;

use crate::combo::{Combo, ComboKind, ComboRules, Teams};

const NODE_BUDGET: usize = 2500;

fn is_core(kind: ComboKind) -> bool {
    !matches!(
        kind,
        ComboKind::TripleWithOne | ComboKind::TripleWithPair | ComboKind::PlaneWithSingles | ComboKind::PlaneWithPairs
    )
}

pub struct Planner<'a, R: ComboRules> {
    rules: &'a R,
    memo: HashMap<Vec<Card>, (f32, Vec<Combo>)>,
    nodes: usize,
}

impl<'a, R: ComboRules> Planner<'a, R> {
    pub fn new(rules: &'a R) -> Self {
        Planner { rules, memo: HashMap::new(), nodes: 0 }
    }

    fn unit_cost(&self, c: &Combo) -> f32 {
        if c.is_bomb() {
            -0.6
        } else {
            1.0 - 0.6 * self.rules.strength(c)
        }
    }

    /// Best core decomposition of `hand` (sorted) and its raw cost.
    fn search(&mut self, hand: &[Card]) -> (f32, Vec<Combo>) {
        if hand.is_empty() {
            return (0.0, Vec::new());
        }
        if let Some(hit) = self.memo.get(hand) {
            return hit.clone();
        }
        self.nodes += 1;
        let pivot = *hand.iter().min_by_key(|c| self.rules.order(**c)).expect("non-empty");
        let mut options: Vec<Combo> = self
            .rules
            .enumerate(hand)
            .into_iter()
            .filter(|c| is_core(c.kind) && c.cards.iter().any(|x| x.rank == pivot.rank))
            .collect();
        if self.nodes > NODE_BUDGET {
            // Out of budget: only take the largest same-rank group / longest run.
            options.sort_by_key(|c| std::cmp::Reverse(c.size()));
            options.truncate(1);
        }
        let mut best: Option<(f32, Vec<Combo>)> = None;
        for c in options {
            let mut rest = hand.to_vec();
            if !remove_cards(&mut rest, &c.cards) {
                continue;
            }
            let (sub, mut plan) = self.search(&rest);
            let total = sub + self.unit_cost(&c);
            if best.as_ref().is_none_or(|(b, _)| total < *b) {
                plan.push(c);
                best = Some((total, plan));
            }
        }
        let best = best.unwrap_or_else(|| {
            // No combo contains the pivot (shouldn't happen: singles always exist).
            (hand.len() as f32, Vec::new())
        });
        self.memo.insert(hand.to_vec(), best.clone());
        best
    }

    /// Decompose `hand`; returns `(cost, combos)` with kicker absorption applied.
    pub fn plan(&mut self, hand: &[Card]) -> (f32, Vec<Combo>) {
        let mut sorted = hand.to_vec();
        sorted.sort();
        let (mut cost, plan) = self.search(&sorted);
        // Each triple (or plane) can carry one weak single/pair kicker for free.
        let carriers = plan
            .iter()
            .filter(|c| matches!(c.kind, ComboKind::Triple | ComboKind::TripleStraight))
            .count();
        let mut kickers: Vec<f32> = plan
            .iter()
            .filter(|c| matches!(c.kind, ComboKind::Single | ComboKind::Pair))
            .map(|c| self.unit_cost(c))
            .collect();
        kickers.sort_by(|a, b| b.partial_cmp(a).unwrap());
        cost -= kickers.iter().take(carriers).sum::<f32>();
        (cost, plan)
    }

    pub fn cost(&mut self, hand: &[Card]) -> f32 {
        self.plan(hand).0
    }
}

/// Everything the heuristic policy needs to know about the table.
pub struct Situation<'a> {
    pub me: Seat,
    pub hand: &'a [Card],
    /// Current top play and who made it; `None` when leading.
    pub last: Option<(Seat, &'a Combo)>,
    pub hand_counts: &'a [usize],
    pub finished: &'a [Seat],
    /// Who plays with whom.
    pub teams: Teams,
    /// An opponent with at most this many cards is "about to go out"
    /// (3 suits 争上游; long 掼蛋 hands warrant reacting earlier).
    pub close: usize,
    /// Overrides the level's willingness to overplay (plan-cost increase allowed).
    pub follow_threshold: Option<f32>,
}

impl Situation<'_> {
    pub fn n(&self) -> usize {
        self.hand_counts.len()
    }

    pub fn partner(&self) -> Option<Seat> {
        self.teams.partner(self.me, self.n())
    }

    pub fn is_opponent(&self, s: Seat) -> bool {
        !self.teams.allied(self.me, s, self.n())
    }

    /// Fewest cards held by an active opponent.
    pub fn danger(&self) -> usize {
        (0..self.n() as Seat)
            .filter(|&s| self.is_opponent(s) && !self.finished.contains(&s))
            .map(|s| self.hand_counts[s as usize])
            .min()
            .unwrap_or(usize::MAX)
    }
}

/// Choose a play; `None` means pass.
pub fn heuristic_choose<R: ComboRules>(rules: &R, sit: &Situation, level: Level, rng: &mut Rng) -> Option<Combo> {
    let responses = rules.responses(sit.hand, sit.last.map(|(_, c)| c));
    if responses.is_empty() {
        return None;
    }
    // Finishing beats everything.
    if let Some(out) = responses.iter().find(|c| c.size() == sit.hand.len()) {
        return Some(out.clone());
    }
    if level == Level::Easy && rng.gen_bool(0.35) {
        let pick = &responses[random_index(rng, responses.len())];
        return (sit.last.is_none() || !pick.is_bomb()).then(|| pick.clone()).or_else(|| lowest(rules, &responses));
    }

    let mut planner = Planner::new(rules);
    let (base, plan) = planner.plan(sit.hand);
    let danger = sit.danger();

    match sit.last {
        None => Some(choose_lead(rules, sit, &plan, &responses, danger, &mut planner)),
        Some((top_seat, top)) => {
            if !sit.is_opponent(top_seat) {
                // Partner is winning the trick: only overplay to finish (handled above).
                return None;
            }
            let mut best: Option<(f32, Combo)> = None;
            for r in &responses {
                let mut rest = sit.hand.to_vec();
                remove_cards(&mut rest, &r.cards);
                let after = planner.cost(&rest);
                if r.is_bomb() && danger > sit.close + 2 && after > 1.6 && top.size() < 4 && level != Level::Easy {
                    continue; // keep bombs for when they matter
                }
                // Prefer cheap overplays; when an opponent is close, prefer strong ones.
                let score = (after - base) - if danger <= sit.close { rules.strength(r) * 2.0 } else { 0.0 };
                if best.as_ref().is_none_or(|(b, _)| score < *b) {
                    best = Some((score, r.clone()));
                }
            }
            let (delta, play) = best?;
            let threshold = sit.follow_threshold.unwrap_or(match level {
                Level::Easy => 0.9,
                Level::Normal => 0.6,
                _ => 0.45,
            });
            (delta <= threshold || danger <= sit.close).then_some(play)
        }
    }
}

fn lowest<R: ComboRules>(rules: &R, combos: &[Combo]) -> Option<Combo> {
    combos
        .iter()
        .filter(|c| !c.is_bomb())
        .min_by(|a, b| rules.strength(a).partial_cmp(&rules.strength(b)).unwrap())
        .or_else(|| combos.first())
        .cloned()
}

fn choose_lead<R: ComboRules>(
    rules: &R,
    sit: &Situation,
    plan: &[Combo],
    responses: &[Combo],
    danger: usize,
    planner: &mut Planner<R>,
) -> Combo {
    // Two moves left: play the stronger one first to keep control.
    if plan.len() == 2 {
        let strongest = plan
            .iter()
            .max_by(|a, b| rules.strength(a).partial_cmp(&rules.strength(b)).unwrap())
            .unwrap();
        if rules.strength(strongest) > 0.7 {
            return strongest.clone();
        }
    }
    // Help a partner who is about to go out.
    if let Some(p) = sit.partner() {
        if !sit.finished.contains(&p) && sit.hand_counts[p as usize] <= 2 && danger > 2 {
            if let Some(low) = responses
                .iter()
                .filter(|c| c.kind == ComboKind::Single || (c.kind == ComboKind::Pair && sit.hand_counts[p as usize] == 2))
                .min_by_key(|c| rules.order(c.cards[0]))
            {
                return low.clone();
            }
        }
    }
    // Candidates: plan units plus kicker-attached versions found in `responses`.
    let mut best: Option<(f32, Combo)> = None;
    for r in responses.iter().filter(|r| !r.is_bomb()) {
        let in_plan = plan.iter().any(|p| p.same_play(r)) || !is_core(r.kind);
        if !in_plan {
            continue;
        }
        if danger <= 2 && r.kind == ComboKind::Single && danger == 1 && rules.strength(r) < 0.9 {
            continue; // never feed a single to an opponent on their last card
        }
        let mut rest = sit.hand.to_vec();
        remove_cards(&mut rest, &r.cards);
        let after = planner.cost(&rest);
        // Shed weak cards first; longer combos are worth more.
        let score = after + rules.strength(r) * 0.8 - r.size() as f32 * 0.05;
        if best.as_ref().is_none_or(|(b, _)| score < *b) {
            best = Some((score, r.clone()));
        }
    }
    best.map(|(_, c)| c)
        .or_else(|| {
            if danger == 1 {
                responses.iter().max_by_key(|c| (c.size(), c.key)).cloned()
            } else {
                lowest(rules, responses)
            }
        })
        .expect("leading always has a legal play")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testrules::Toy;
    use pc_core::{cards, rng_from_seed};

    fn c(s: &str) -> Combo {
        Toy.classify(&cards(s)).into_iter().max_by_key(|c| c.kind).unwrap()
    }

    fn sit<'a>(me: Seat, hand: &'a [Card], last: Option<(Seat, &'a Combo)>, counts: &'a [usize], teams: bool) -> Situation<'a> {
        let teams = if teams { Teams::Opposite } else { Teams::None };
        Situation { me, hand, last, hand_counts: counts, finished: &[], teams, close: 3, follow_threshold: None }
    }

    #[test]
    fn planner_decomposes() {
        let mut p = Planner::new(&Toy);
        let (cost, plan) = p.plan(&cards("3S 4S 5S 9D 9H"));
        assert_eq!(plan.len(), 2, "{plan:?}");
        assert!(cost < 2.0);
        assert_eq!(p.cost(&[]), 0.0);
        // Triples absorb a kicker: 9-9-9 + 3 costs less than both units.
        let with = p.cost(&cards("9S 9H 9D 3C"));
        let alone = p.cost(&cards("9S 9H 9D"));
        assert!((with - alone).abs() < 1e-6, "{with} vs {alone}");
        // Bombs have negative cost.
        assert!(p.cost(&cards("7S 7H 7D 7C")) < 0.0);
        // A card no combo can contain (a lone joker) is costed by count.
        assert_eq!(p.cost(&cards("LJ")), 1.0);
    }

    #[test]
    fn planner_budget_exhaustion_still_plans() {
        // A long hand full of overlapping straights blows the node budget.
        let hand = pc_core::build_deck(2, false);
        let mut p = Planner::new(&Toy);
        let (_, plan) = p.plan(&hand);
        assert_eq!(plan.iter().map(Combo::size).sum::<usize>(), hand.len(), "the plan covers the hand");
        assert!(p.nodes > NODE_BUDGET);
    }

    #[test]
    fn situation_helpers() {
        let counts = [5, 1, 7, 2];
        let s = sit(0, &[], None, &counts, true);
        assert_eq!(s.n(), 4);
        assert_eq!(s.partner(), Some(2));
        assert!(s.is_opponent(1) && !s.is_opponent(2) && !s.is_opponent(0));
        assert_eq!(s.danger(), 1);
        let s = sit(0, &[], None, &counts, false);
        assert_eq!(s.partner(), None);
        assert!(s.is_opponent(2));
        let finished = [1, 3];
        let s = Situation { finished: &finished, ..sit(0, &[], None, &counts, true) };
        assert_eq!(s.danger(), usize::MAX, "no active opponents");
    }

    #[test]
    fn heuristic_basics() {
        let mut rng = rng_from_seed(1);
        let counts = [3, 9, 9];
        // Can go out in one play: always does.
        let hand = cards("4S 5S 6S");
        for level in [Level::Easy, Level::Normal, Level::Hard] {
            let play = heuristic_choose(&Toy, &sit(0, &hand, None, &counts, false), level, &mut rng).unwrap();
            assert_eq!(play.size(), 3);
        }
        // Nothing beats the table: pass.
        let top = c("AS");
        let hand = cards("3S 4D");
        assert!(heuristic_choose(&Toy, &sit(0, &hand, Some((1, &top)), &[2, 9, 9], false), Level::Normal, &mut rng).is_none());
        // Partner is winning the trick: don't overplay.
        let top = c("5S");
        let hand = cards("9S 3D 3C");
        let counts = [3, 9, 9, 9];
        assert!(heuristic_choose(&Toy, &sit(0, &hand, Some((2, &top)), &counts, true), Level::Normal, &mut rng).is_none());
        // Opponent's play: answer cheaply.
        let play = heuristic_choose(&Toy, &sit(0, &hand, Some((1, &top)), &counts, true), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.cards, cards("9S"));
    }

    #[test]
    fn bombs_are_saved_unless_needed() {
        let mut rng = rng_from_seed(2);
        let hand = cards("7S 7H 7D 7C 3S 5D 9C JH");
        let top = c("AS");
        // Opponents far from out: keep the bomb.
        let far = [8, 13, 13];
        assert!(heuristic_choose(&Toy, &sit(0, &hand, Some((1, &top)), &far, false), Level::Hard, &mut rng).is_none());
        // An opponent about to go out: bomb.
        let close = [8, 1, 13];
        let play = heuristic_choose(&Toy, &sit(0, &hand, Some((1, &top)), &close, false), Level::Hard, &mut rng).unwrap();
        assert!(play.is_bomb());
        // An explicit follow threshold overrides the level's.
        let small = c("3H");
        let s = Situation { follow_threshold: Some(-10.0), ..sit(0, &hand, Some((1, &small)), &far, false) };
        assert!(heuristic_choose(&Toy, &s, Level::Normal, &mut rng).is_none());
    }

    #[test]
    fn leading_choices() {
        let mut rng = rng_from_seed(3);
        // Two units left with a strong one: lead the strong one first.
        let hand = cards("AS AH 3D");
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[3, 9, 9], false), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.cards, cards("AS AH"));
        // Partner has one card left: feed them the lowest single.
        let hand = cards("9S 9D 4C KH QD");
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[5, 9, 1, 9], true), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.cards, cards("4C"));
        // Nothing small to feed them (only the joker bomb is playable): carry on.
        let hand = cards("LJ BJ LJ");
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[3, 9, 1, 9], true), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.kind, ComboKind::JokerBomb);
        // Partner has two: a low pair is fine too.
        let hand = cards("9S 9D KH");
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[3, 9, 2, 9], true), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.size(), 1, "lowest single or pair, singles rank first");
        // Opponent on their last card: never lead a weak single; with only
        // singles, lead the biggest.
        let hand = cards("3S 6D 9C");
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[3, 1, 9], false), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.cards, cards("9C"));
        let hand = cards("3S 3D 9C");
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[3, 1, 9], false), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.cards, cards("3S 3D"));
        // The plan is just a bomb (the joker can't be played): lead the lowest
        // non-bomb piece, or the biggest play when an opponent has one card.
        let hand = cards("7S 7H 7D 7C LJ");
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[5, 9, 9], false), Level::Normal, &mut rng).unwrap();
        assert_eq!(play.kind, ComboKind::Single);
        let play = heuristic_choose(&Toy, &sit(0, &hand, None, &[5, 1, 9], false), Level::Normal, &mut rng).unwrap();
        assert!(play.is_bomb());
    }

    #[test]
    fn easy_bots_play_randomly_but_legally() {
        let hand = cards("3S 3D 4C 5H 6S 7S 7H 7D 7C 9C KD");
        let top = c("4S");
        let mut lead_bombs = 0;
        for seed in 0..200 {
            let mut rng = rng_from_seed(seed);
            let lead = heuristic_choose(&Toy, &sit(0, &hand, None, &[11, 9, 9], false), Level::Easy, &mut rng).unwrap();
            lead_bombs += usize::from(lead.is_bomb());
            if let Some(p) = heuristic_choose(&Toy, &sit(0, &hand, Some((1, &top)), &[11, 9, 9], false), Level::Easy, &mut rng) {
                assert!(Toy.beats(&p, &top));
            }
        }
        assert!(lead_bombs > 0, "random leads may be bombs");
        // When following, a random bomb pick is replaced by the lowest non-bomb.
        let only = cards("7S 7H 7D 7C 9C");
        for seed in 0..50 {
            let mut rng = rng_from_seed(seed);
            if let Some(p) = heuristic_choose(&Toy, &sit(0, &only, Some((1, &top)), &[5, 9, 9], false), Level::Easy, &mut rng) {
                assert!(Toy.beats(&p, &top));
            }
        }
        let bombs_only = [c("7S 7H 7D 7C")];
        assert!(lowest(&Toy, &bombs_only).unwrap().is_bomb());
        assert!(lowest(&Toy, &[]).is_none());
    }
}
