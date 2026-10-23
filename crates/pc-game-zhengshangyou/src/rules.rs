//! 争上游 combos. Order: 3 < 4 < … < K < A < 2 < 小王 < 大王.

use pc_climbing::{Combo, ComboKind, ComboRules, RankCounts};
use pc_core::card::{ACE, BIG_JOKER, LITTLE_JOKER, TWO};
use pc_core::Card;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, rename = "ZsyKicker")]
#[serde(rename_all = "camelCase")]
pub enum Kicker {
    None,
    Single,
    Pair,
    Any,
}

impl Kicker {
    fn single(self) -> bool {
        matches!(self, Kicker::Single | Kicker::Any)
    }
    fn pair(self) -> bool {
        matches!(self, Kicker::Pair | Kicker::Any)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, rename = "ZsyOptions")]
#[serde(rename_all = "camelCase", default)]
pub struct Options {
    /// 1 or 2 decks (two decks recommended for 5–6 players).
    pub decks: u8,
    /// Number of deals in a match.
    pub rounds: u8,
    pub min_straight: u8,
    pub min_pair_straight: u8,
    /// What triples and planes may carry.
    pub kicker: Kicker,
    /// Whether 2 may appear in straights (as the card above A).
    pub two_in_straight: bool,
    /// First deal is led by the holder of ♥3.
    pub heart_three_leads: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            decks: 1,
            rounds: 3,
            min_straight: 5,
            min_pair_straight: 3,
            kicker: Kicker::Any,
            two_in_straight: false,
            heart_three_leads: true,
        }
    }
}

/// Game-order value: 3..=14 natural, 2 → 15, jokers 16/17.
pub fn order_of(rank: u8) -> u8 {
    if rank == TWO {
        15
    } else {
        rank
    }
}

fn rank_of(order: u8) -> u8 {
    if order == 15 {
        TWO
    } else {
        order
    }
}

#[derive(Clone, Copy)]
pub struct Rules<'a> {
    pub opts: &'a Options,
}

impl Rules<'_> {
    fn straight_top(&self) -> u8 {
        if self.opts.two_in_straight {
            15
        } else {
            ACE
        }
    }

    fn joker_bomb_size(&self) -> usize {
        2 * self.opts.decks as usize
    }

    /// Counts indexed by game order (3..=17).
    fn order_counts(cards: &[Card]) -> [usize; 18] {
        let mut c = [0usize; 18];
        for card in cards {
            c[order_of(card.rank) as usize] += 1;
        }
        c
    }

    /// Runs of `width`-of-a-kind over `[lo, hi]` orders, of at least `min` units.
    fn runs(counts: &[usize; 18], width: usize, min: usize, top: u8) -> Vec<(u8, u8)> {
        let mut out = Vec::new();
        for start in 3..=top {
            let mut len = 0u8;
            while start + len <= top && counts[(start + len) as usize] >= width {
                len += 1;
                if len as usize >= min {
                    out.push((start, len));
                }
            }
        }
        out
    }
}

impl ComboRules for Rules<'_> {
    fn order(&self, card: Card) -> u8 {
        order_of(card.rank)
    }

    fn strength(&self, c: &Combo) -> f32 {
        match c.kind {
            ComboKind::JokerBomb | ComboKind::Bomb => 1.0,
            _ => ((c.key as f32 - 3.0) / 14.0).clamp(0.0, 1.0),
        }
    }

    fn beats(&self, a: &Combo, b: &Combo) -> bool {
        use ComboKind::*;
        match (a.kind, b.kind) {
            (_, JokerBomb) => false,
            (JokerBomb, _) => true,
            (Bomb, Bomb) => (a.size(), a.key) > (b.size(), b.key),
            (Bomb, _) => true,
            (_, Bomb) => false,
            _ => a.kind == b.kind && a.len == b.len && a.size() == b.size() && a.key > b.key,
        }
    }

    fn classify(&self, cards: &[Card]) -> Vec<Combo> {
        use ComboKind::*;
        let n = cards.len();
        let counts = Self::order_counts(cards);
        let ranks: Vec<u8> = (3..=17u8).filter(|&o| counts[o as usize] > 0).collect();
        let mut out = Vec::new();
        let mk = |kind, key, len| Combo::new(kind, key, len, cards.to_vec());
        if n == 0 {
            return out;
        }
        let jokers = cards.iter().filter(|c| c.is_joker()).count();
        if jokers == n && n == self.joker_bomb_size() && ranks.len() == 2 {
            out.push(mk(JokerBomb, 17, n as u8));
        }
        if ranks.len() == 1 {
            let o = ranks[0];
            match n {
                1 => out.push(mk(Single, o, 1)),
                2 => out.push(mk(Pair, o, 1)),
                3 if o < LITTLE_JOKER => out.push(mk(Triple, o, 1)),
                _ if n >= 4 && o < LITTLE_JOKER => out.push(mk(Bomb, o, n as u8)),
                _ => {}
            }
            return out;
        }
        let consecutive = ranks.windows(2).all(|w| w[1] == w[0] + 1);
        let top = *ranks.last().unwrap();
        let uniform = |w: usize| ranks.iter().all(|&o| counts[o as usize] == w);
        if consecutive && top <= self.straight_top() {
            if uniform(1) && n >= self.opts.min_straight as usize {
                out.push(mk(Straight, top, n as u8));
            }
            if uniform(2) && n / 2 >= self.opts.min_pair_straight as usize {
                out.push(mk(PairStraight, top, (n / 2) as u8));
            }
            if uniform(3) && n / 3 >= 2 {
                out.push(mk(TripleStraight, top, (n / 3) as u8));
            }
        }
        // Triples with kickers.
        let k = self.opts.kicker;
        if n == 4 && k.single() {
            if let Some(&t) = ranks.iter().find(|&&o| counts[o as usize] == 3) {
                out.push(mk(TripleWithOne, t, 1));
            }
        }
        if n == 5 && k.pair() && ranks.len() == 2 {
            let t = ranks.iter().find(|&&o| counts[o as usize] == 3);
            let p = ranks.iter().find(|&&o| counts[o as usize] == 2);
            if let (Some(&t), Some(_)) = (t, p) {
                out.push(mk(TripleWithPair, t, 1));
            }
        }
        // Planes with kickers: a run of ≥2 triples carrying one single / pair each.
        for (unit, kind, allowed) in [(4usize, PlaneWithSingles, k.single()), (5, PlaneWithPairs, k.pair())] {
            if !allowed || !n.is_multiple_of(unit) || n / unit < 2 {
                continue;
            }
            let len = n / unit;
            for (start, l) in Self::runs(&counts, 3, len, ACE) {
                if l as usize != len {
                    continue;
                }
                let mut rest = counts;
                for o in start..start + l {
                    rest[o as usize] -= 3;
                }
                let ok = unit == 4 || (3..=17).all(|o| rest[o] % 2 == 0);
                if ok {
                    out.push(mk(kind, start + l - 1, l));
                }
            }
        }
        out
    }

    fn enumerate(&self, hand: &[Card]) -> Vec<Combo> {
        use ComboKind::*;
        let rc = RankCounts::new(hand.iter().copied());
        let counts = Self::order_counts(hand);
        let cards_of = |o: u8, n: usize| rc.take(rank_of(o), n).to_vec();
        let mut out = Vec::new();
        for o in 3..=17u8 {
            let c = counts[o as usize];
            if c >= 1 {
                out.push(Combo::new(Single, o, 1, cards_of(o, 1)));
            }
            if c >= 2 {
                out.push(Combo::new(Pair, o, 1, cards_of(o, 2)));
            }
            if c >= 3 && o < LITTLE_JOKER {
                out.push(Combo::new(Triple, o, 1, cards_of(o, 3)));
            }
            if o < LITTLE_JOKER {
                for size in 4..=c {
                    out.push(Combo::new(Bomb, o, size as u8, cards_of(o, size)));
                }
            }
        }
        let jb = self.joker_bomb_size();
        if counts[LITTLE_JOKER as usize] * 2 >= jb && counts[BIG_JOKER as usize] * 2 >= jb {
            let mut cards = cards_of(LITTLE_JOKER, jb / 2);
            cards.extend(cards_of(BIG_JOKER, jb / 2));
            out.push(Combo::new(JokerBomb, 17, jb as u8, cards));
        }
        let top = self.straight_top();
        let run_cards = |start: u8, len: u8, w: usize| (start..start + len).flat_map(|o| cards_of(o, w)).collect::<Vec<_>>();
        for (start, len) in Self::runs(&counts, 1, self.opts.min_straight as usize, top) {
            out.push(Combo::new(Straight, start + len - 1, len, run_cards(start, len, 1)));
        }
        for (start, len) in Self::runs(&counts, 2, self.opts.min_pair_straight as usize, top) {
            out.push(Combo::new(PairStraight, start + len - 1, len, run_cards(start, len, 2)));
        }
        let planes = Self::runs(&counts, 3, 2, ACE);
        for &(start, len) in &planes {
            out.push(Combo::new(TripleStraight, start + len - 1, len, run_cards(start, len, 3)));
        }
        // Kickers: for triples every choice of kicker rank; for planes the lowest ones.
        let k = self.opts.kicker;
        for t in (3..=15u8).filter(|&o| counts[o as usize] >= 3) {
            for kr in (3..=17u8).filter(|&o| o != t) {
                if k.single() && counts[kr as usize] >= 1 {
                    let mut cards = cards_of(t, 3);
                    cards.extend(cards_of(kr, 1));
                    out.push(Combo::new(TripleWithOne, t, 1, cards));
                }
                if k.pair() && counts[kr as usize] >= 2 {
                    let mut cards = cards_of(t, 3);
                    cards.extend(cards_of(kr, 2));
                    out.push(Combo::new(TripleWithPair, t, 1, cards));
                }
            }
        }
        for &(start, len) in &planes {
            let in_run = |o: u8| o >= start && o < start + len;
            for (w, kind, allowed) in [(1usize, PlaneWithSingles, k.single()), (2, PlaneWithPairs, k.pair())] {
                if !allowed {
                    continue;
                }
                let kick: Vec<u8> = (3..=17u8)
                    .filter(|&o| !in_run(o) && counts[o as usize] >= w)
                    .take(len as usize)
                    .collect();
                if kick.len() == len as usize {
                    let mut cards = run_cards(start, len, 3);
                    kick.iter().for_each(|&o| cards.extend(cards_of(o, w)));
                    out.push(Combo::new(kind, start + len - 1, len, cards));
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::cards;

    fn kinds(r: &Rules, s: &str) -> Vec<(ComboKind, u8, u8)> {
        r.classify(&cards(s)).iter().map(|c| (c.kind, c.key, c.len)).collect()
    }

    #[test]
    fn classify_basics() {
        let o = Options::default();
        let r = Rules { opts: &o };
        use ComboKind::*;
        assert_eq!(kinds(&r, "3S"), vec![(Single, 3, 1)]);
        assert_eq!(kinds(&r, "2S 2H"), vec![(Pair, 15, 1)]);
        assert_eq!(kinds(&r, "LJ BJ"), vec![(JokerBomb, 17, 2)]);
        assert_eq!(kinds(&r, "LJ 2H"), vec![]);
        assert_eq!(kinds(&r, "3S 4S 5H 6D 7C"), vec![(Straight, 7, 5)]);
        assert_eq!(kinds(&r, "JS QS KH AD 2C"), vec![], "2 not in straights by default");
        assert_eq!(kinds(&r, "3S 3H 4S 4H 5S 5D"), vec![(PairStraight, 5, 3)]);
        assert_eq!(kinds(&r, "9S 9H 9D 4C"), vec![(TripleWithOne, 9, 1)]);
        assert_eq!(kinds(&r, "9S 9H 9D 4C 4D"), vec![(TripleWithPair, 9, 1)]);
        assert_eq!(kinds(&r, "9S 9H 9D 9C"), vec![(Bomb, 9, 4)]);
        assert_eq!(kinds(&r, "5S 5H 5D 6S 6H 6D"), vec![(TripleStraight, 6, 2)]);
        assert_eq!(kinds(&r, "5S 5H 5D 6S 6H 6D 3C 9C"), vec![(PlaneWithSingles, 6, 2)]);
        assert_eq!(kinds(&r, "5S 5H 5D 6S 6H 6D 3C 3D 9C 9D"), vec![(PlaneWithPairs, 6, 2)]);
    }

    #[test]
    fn comparisons() {
        let o = Options::default();
        let r = Rules { opts: &o };
        let c = |s: &str| r.classify(&cards(s)).remove(0);
        assert!(r.beats(&c("2S"), &c("AS")));
        assert!(!r.beats(&c("AS"), &c("2S")));
        assert!(r.beats(&c("4S 4H 4D 4C"), &c("2S 2H")));
        assert!(r.beats(&c("LJ BJ"), &c("2S 2H 2D 2C")));
        assert!(!r.beats(&c("4S 5S 6H 7D 8C 9C"), &c("3S 4S 5H 6D 7C")), "length must match");
        assert!(r.beats(&c("4S 5S 6H 7D 8C"), &c("3S 4S 5H 6D 7C")));
    }

    #[test]
    fn enumerate_contains_classified_plays() {
        let o = Options::default();
        let r = Rules { opts: &o };
        let hand = cards("3S 3H 3D 4S 4H 4D 5C 6C 7C 8D 9D 2S LJ BJ");
        let all = r.enumerate(&hand);
        for want in ["3S 3H 3D 4S 4H 4D", "5C 6C 7C 8D 9D", "LJ BJ", "3S 3H 3D 2S"] {
            let w = r.classify(&cards(want)).remove(0);
            assert!(all.iter().any(|c| c.same_play(&w)), "missing {want}");
        }
    }
}
