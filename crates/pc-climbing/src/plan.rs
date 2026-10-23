//! Hand planning and the heuristic climbing-game policy.
//!
//! The planner splits a hand into the cheapest set of "core" combos (singles,
//! pairs, triples, straights, bombs...) via memoised search on the lowest card,
//! then lets triples absorb kickers. The resulting cost (≈ number of turns
//! needed to shed the hand, discounted for strong combos) drives every
//! heuristic decision.

use std::collections::HashMap;

use pc_core::{remove_cards, Card, Level, Rng, Seat};
use rand::Rng as _;

use crate::combo::{Combo, ComboKind, ComboRules};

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
    /// Partnership game (seat `s` and `s + n/2` are partners).
    pub teams: bool,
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
        self.teams.then(|| (self.me + self.n() as Seat / 2) % self.n() as Seat)
    }

    pub fn is_opponent(&self, s: Seat) -> bool {
        s != self.me && Some(s) != self.partner()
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
        let pick = &responses[rng.gen_range(0..responses.len())];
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
