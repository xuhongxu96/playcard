//! Hold'em AI: Monte Carlo equity against modelled opponent ranges, compared
//! with pot odds, plus level-dependent bet sizing, bluffing and mixing.
//!
//! Opponent ranges come from public stats (VPIP / PFR) and this hand's
//! aggression: a player who has raised is sampled from a tighter top-X% range
//! using a Chen-formula ranking of starting hands.

use std::sync::OnceLock;

use pc_core::card::build_deck;
use pc_core::{random_index, Bot, Card, Level, Rng, Seat};
use rand::Rng as _;

use crate::eval::evaluate;
use crate::{Action, Chips, Holdem, Phase, Street, View};

/// Chen formula score for a starting hand.
pub fn chen(a: Card, b: Card) -> f32 {
    let (hi, lo) = if a.rank >= b.rank { (a, b) } else { (b, a) };
    let base = |r: u8| match r {
        14 => 10.0,
        13 => 8.0,
        12 => 7.0,
        11 => 6.0,
        r => r as f32 / 2.0,
    };
    if hi.rank == lo.rank {
        return (base(hi.rank) * 2.0).max(5.0);
    }
    let mut s = base(hi.rank);
    if hi.suit == lo.suit {
        s += 2.0;
    }
    let gap = hi.rank - lo.rank - 1;
    s -= match gap {
        0 => 0.0,
        1 => 1.0,
        2 => 2.0,
        3 => 4.0,
        _ => 5.0,
    };
    if gap <= 1 && hi.rank < 12 {
        s += 1.0;
    }
    s.ceil()
}

/// Fraction of starting hands strictly weaker than `(a, b)`: 1.0 ≈ AA.
pub fn percentile(a: Card, b: Card) -> f32 {
    static SCORES: OnceLock<Vec<f32>> = OnceLock::new();
    let scores = SCORES.get_or_init(|| {
        let deck = build_deck(1, false);
        let mut v = Vec::with_capacity(1326);
        for i in 0..deck.len() {
            for j in i + 1..deck.len() {
                v.push(chen(deck[i], deck[j]));
            }
        }
        v.sort_by(|x, y| x.partial_cmp(y).unwrap());
        v
    });
    let s = chen(a, b);
    scores.partition_point(|&x| x < s) as f32 / scores.len() as f32
}

pub struct PokerBot {
    level: Level,
    sims: usize,
    noise: f32,
    bluff: f64,
    ranges: bool,
}

impl PokerBot {
    pub fn new(level: Level) -> PokerBot {
        let (sims, noise, bluff, ranges) = match level {
            Level::Easy => (150, 0.12, 0.0, false),
            Level::Normal => (400, 0.05, 0.05, false),
            Level::Hard => (1000, 0.0, 0.10, true),
            Level::Master => (2000, 0.0, 0.14, true),
        };
        PokerBot { level, sims, noise, bluff, ranges }
    }

    /// Range width (fraction of hands kept) for opponent `s`.
    fn range_width(&self, view: &View, s: Seat) -> f32 {
        if !self.ranges {
            return 1.0;
        }
        let p = &view.players[s as usize];
        let mut w = if p.stats.hands >= 8 { p.stats.vpip_rate().clamp(0.12, 1.0) } else { 0.55 };
        let raised = view.log.iter().filter(|e| e.seat == s && matches!(e.action, Action::Raise { .. })).count();
        for _ in 0..raised.min(3) {
            w *= if p.stats.hands >= 8 { (p.stats.pfr_rate() / p.stats.vpip_rate().max(0.01)).clamp(0.3, 0.8) } else { 0.55 };
        }
        w.max(0.04)
    }

    pub fn equity(&self, view: &View, seat: Seat, rng: &mut Rng) -> f32 {
        let me = &view.players[seat as usize];
        let opponents: Vec<Seat> = (0..view.players.len() as Seat)
            .filter(|&s| s != seat && !view.players[s as usize].folded && !view.players[s as usize].busted)
            .collect();
        if opponents.is_empty() {
            return 1.0;
        }
        let widths: Vec<f32> = opponents.iter().map(|&s| self.range_width(view, s)).collect();
        let known: Vec<Card> = me.hole.iter().chain(view.board.iter()).copied().collect();
        let deck: Vec<Card> = build_deck(1, false).into_iter().filter(|c| !known.contains(c)).collect();
        let mut total = 0.0f32;
        let mut used = vec![false; deck.len()];
        let draw = |used: &mut Vec<bool>, rng: &mut Rng| loop {
            let i = random_index(rng, deck.len());
            if !used[i] {
                used[i] = true;
                return i;
            }
        };
        let sims = if view.street == Street::Preflop { self.sims / 2 } else { self.sims };
        for _ in 0..sims {
            used.iter_mut().for_each(|u| *u = false);
            let mut opp_holes = Vec::with_capacity(opponents.len());
            for &w in &widths {
                let mut pick = (0, 0);
                for attempt in 0..12 {
                    let (i, j) = (draw(&mut used, rng), draw(&mut used, rng));
                    if w >= 1.0 || attempt == 11 || percentile(deck[i], deck[j]) >= 1.0 - w {
                        pick = (i, j);
                        break;
                    }
                    used[i] = false;
                    used[j] = false;
                }
                opp_holes.push([deck[pick.0], deck[pick.1]]);
            }
            let mut board = view.board.clone();
            while board.len() < 5 {
                board.push(deck[draw(&mut used, rng)]);
            }
            let score = |hole: &[Card]| {
                let mut seven = hole.to_vec();
                seven.extend_from_slice(&board);
                evaluate(&seven)
            };
            let mine = score(&me.hole);
            let best_opp = opp_holes.iter().map(|h| score(h)).max().unwrap();
            if mine > best_opp {
                total += 1.0;
            } else if mine == best_opp {
                let ties = opp_holes.iter().filter(|h| score(&h[..]) == mine).count();
                total += 1.0 / (ties as f32 + 1.0);
            }
        }
        total / sims as f32
    }
}

impl Bot<Holdem> for PokerBot {
    fn decide(&mut self, view: &View, seat: Seat, rng: &mut Rng) -> Action {
        if view.phase != Phase::Betting {
            return Action::Next;
        }
        // `legal` (and the hole cards) belong to the viewer: only decide for them.
        let Some(legal) = view.legal.clone().filter(|_| view.me == Some(seat)) else { return Action::Next };
        let active = view.players.iter().filter(|p| !p.folded && !p.busted).count();
        let k = (active - 1).max(1) as f32;
        let mut e = self.equity(view, seat, rng);
        if self.noise > 0.0 {
            e = (e + rng.gen_range(-self.noise..=self.noise)).clamp(0.0, 1.0);
        }
        let fair = 1.0 / (k + 1.0);
        let pot = (view.pot + legal.to_call) as f32;
        let pot_odds = if legal.to_call == 0 { 0.0 } else { legal.to_call as f32 / (pot + legal.to_call as f32) };
        let mix = if self.level == Level::Master { rng.gen_range(-0.04..0.04) } else { 0.0 };

        let raise_to = |frac: f32| -> Option<Action> {
            let min = legal.min_raise_to?;
            let to = (view.current_bet as f32 + frac * pot).round() as Chips;
            let to = to.clamp(min, legal.max_raise_to);
            if to as f32 >= legal.max_raise_to as f32 * 0.85 {
                Some(Action::AllIn)
            } else {
                Some(Action::Raise { to })
            }
        };
        // Value threshold scales with the number of opponents; experts bet thinner heads-up.
        let expert = matches!(self.level, Level::Hard | Level::Master);
        let thin = if expert && active == 2 { 0.25 } else { 0.35 };
        let value = fair + (1.0 - fair) * thin + mix;
        let strong = fair + (1.0 - fair) * 0.6 + mix;
        let size = match self.level {
            Level::Easy => 0.5,
            Level::Normal => 0.6,
            _ => 0.45 + (e - value).max(0.0) * 1.2,
        };
        // How bluff-prone the most aggressive remaining opponent is (1 ≈ balanced).
        let opp_aggr = view
            .players
            .iter()
            .enumerate()
            .filter(|(s, p)| *s != seat as usize && !p.folded && !p.busted && p.stats.hands >= 10)
            .map(|(_, p)| p.stats.aggression())
            .fold(1.0f32, f32::max);
        let drawing_street = matches!(view.street, Street::Flop | Street::Turn);

        // Unopened pot preflop: experts raise instead of limping.
        let unopened = view.street == Street::Preflop && view.current_bet <= view.blinds.1;
        if expert && unopened && e > fair + 0.04 && legal.min_raise_to.is_some() {
            let to = (view.blinds.1 as f32 * if active == 2 { 2.5 } else { 3.0 }).round() as Chips;
            let min = legal.min_raise_to.unwrap();
            return Action::Raise { to: to.clamp(min, legal.max_raise_to) };
        }

        if legal.can_check {
            if e > value {
                return raise_to(size).unwrap_or(Action::Check);
            }
            // Semi-bluff draws heads-up; plain bluffs otherwise.
            if expert && active == 2 && drawing_street && (0.33..0.5).contains(&e) && rng.gen_bool(0.35) {
                return raise_to(0.55).unwrap_or(Action::Check);
            }
            let bluff_spot = active <= 3 && view.street != Street::Preflop;
            if bluff_spot && rng.gen_bool(self.bluff) {
                return raise_to(0.5).unwrap_or(Action::Check);
            }
            return Action::Check;
        }
        if e > strong && rng.gen_bool(0.7) {
            if let Some(a) = raise_to(size + 0.25) {
                return a;
            }
        }
        // Easy bots are calling stations; stronger bots demand a margin, loosened
        // against aggressive (bluff-prone) opponents and tightened against passive ones.
        let margin = match self.level {
            Level::Easy => -0.08,
            Level::Normal => 0.0,
            _ => 0.03 - 0.04 * (opp_aggr - 1.0).clamp(-1.0, 1.5),
        };
        let implied = if view.street == Street::River { 0.0 } else { 0.03 };
        if e + implied >= pot_odds + margin {
            // Semi-bluff raise with a draw against a small bet.
            if expert && active == 2 && drawing_street && (0.38..0.55).contains(&e) && pot_odds < 0.3 && rng.gen_bool(0.2) {
                if let Some(a) = raise_to(0.9) {
                    return a;
                }
            }
            return Action::Call;
        }
        if active == 2 && view.street != Street::Preflop && rng.gen_bool(self.bluff / 2.0) {
            if let Some(a) = raise_to(0.8) {
                return a;
            }
        }
        Action::Fold
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::cards;

    #[test]
    fn chen_ranks_premiums_high() {
        let h = |s: &str| {
            let c = cards(s);
            percentile(c[0], c[1])
        };
        assert!(h("AS AD") > 0.99);
        assert!(h("AS KS") > 0.95);
        assert!(h("7C 2D") < 0.1);
        assert!(h("9S 8S") > h("9S 4D"));
    }
}
