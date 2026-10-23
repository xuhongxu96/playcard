//! 掼蛋 combos for a given level rank.
//!
//! Order: 2 < 3 < … < A, with the level rank lifted above A, then 小王, 大王.
//! The two ♥level cards are wild (逢人配) and may stand in for any non-joker.
//! Straights, 木板 and 钢板 use natural positions (A may be low or high).
//! Bomb hierarchy: 4 < 5 < 同花顺 < 6 < 7 < 8 < 9 < 10 < 四王.

use pc_climbing::{Combo, ComboKind, ComboRules};
use pc_core::card::{ACE, BIG_JOKER, LITTLE_JOKER, TEN, TWO};
use pc_core::{Card, Suit};

#[derive(Clone, Copy)]
pub struct Rules {
    pub level: u8,
}

/// Slot value used for straights: A-low is position 1.
fn natural_rank(pos: u8) -> u8 {
    if pos == 1 {
        ACE
    } else {
        pos
    }
}

impl Rules {
    pub fn wild(&self) -> Card {
        Card::new(self.level, Suit::Hearts)
    }

    pub fn is_wild(&self, c: Card) -> bool {
        c == self.wild()
    }

    fn bomb_tier(c: &Combo) -> Option<(u16, u8)> {
        match c.kind {
            ComboKind::Bomb if c.size() <= 5 => Some((c.size() as u16 * 10, c.key)),
            ComboKind::StraightFlush => Some((55, c.key)),
            ComboKind::Bomb => Some((c.size() as u16 * 10, c.key)),
            ComboKind::JokerBomb => Some((1000, 0)),
            _ => None,
        }
    }
}

/// Hand split into naturals by `(rank, suit)` plus a wild count.
struct Pool {
    naturals: Vec<Card>,
    wilds: Vec<Card>,
}

impl Pool {
    fn new(rules: &Rules, hand: &[Card]) -> Pool {
        let (wilds, naturals) = hand.iter().partition(|c| rules.is_wild(**c));
        Pool { naturals, wilds }
    }

    fn count(&self, rank: u8) -> usize {
        self.naturals.iter().filter(|c| c.rank == rank).count()
    }

    fn count_suited(&self, rank: u8, suit: Suit) -> usize {
        self.naturals.iter().filter(|c| c.rank == rank && c.suit == suit).count()
    }

    /// Pick cards for the requirement list `(rank, suit?, n)`, filling gaps with
    /// wilds. Returns `None` when there are not enough wilds.
    fn fill(&self, needs: &[(u8, Option<Suit>, usize)]) -> Option<Vec<Card>> {
        let mut used = vec![false; self.naturals.len()];
        let mut out = Vec::new();
        let mut wilds = 0usize;
        for &(rank, suit, n) in needs {
            let mut got = 0;
            for (i, c) in self.naturals.iter().enumerate() {
                if got == n {
                    break;
                }
                if !used[i] && c.rank == rank && suit.is_none_or(|s| c.suit == s) {
                    used[i] = true;
                    out.push(*c);
                    got += 1;
                }
            }
            wilds += n - got;
        }
        if wilds > self.wilds.len() {
            return None;
        }
        out.extend_from_slice(&self.wilds[..wilds]);
        Some(out)
    }
}

impl ComboRules for Rules {
    fn order(&self, card: Card) -> u8 {
        match card.rank {
            r if r == self.level => 15,
            r => r,
        }
    }

    fn strength(&self, c: &Combo) -> f32 {
        if c.is_bomb() {
            return 1.0;
        }
        match c.kind {
            ComboKind::Straight | ComboKind::PairStraight | ComboKind::TripleStraight => {
                (c.key as f32 - 4.0) / 10.0
            }
            _ => (c.key as f32 - 2.0) / 15.0,
        }
        .clamp(0.0, 1.0)
    }

    fn beats(&self, a: &Combo, b: &Combo) -> bool {
        match (Self::bomb_tier(a), Self::bomb_tier(b)) {
            (Some(x), Some(y)) => x > y,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => a.kind == b.kind && a.len == b.len && a.size() == b.size() && a.key > b.key,
        }
    }

    fn enumerate(&self, hand: &[Card]) -> Vec<Combo> {
        use ComboKind::*;
        let pool = Pool::new(self, hand);
        let w = pool.wilds.len();
        let mut out = Vec::new();
        let ord = |r: u8| self.order(Card::new(r, Suit::Spades));
        // A rank may anchor a same-rank group if we hold a natural of it, or it is the level.
        let anchor = |r: u8| pool.count(r) > 0 || r == self.level;
        let ranks = TWO..=ACE;

        for r in ranks.clone().filter(|&r| anchor(r)) {
            let have = pool.count(r) + w;
            for (n, kind) in [(1, Single), (2, Pair), (3, Triple)] {
                if have >= n {
                    if let Some(cards) = pool.fill(&[(r, None, n)]) {
                        out.push(Combo::new(kind, ord(r), 1, cards));
                    }
                }
            }
            for size in 4..=have {
                if let Some(cards) = pool.fill(&[(r, None, size)]) {
                    out.push(Combo::new(Bomb, ord(r), size as u8, cards));
                }
            }
        }
        for (joker, n) in [(LITTLE_JOKER, 1), (LITTLE_JOKER, 2), (BIG_JOKER, 1), (BIG_JOKER, 2)] {
            if pool.count(joker) >= n {
                let cards = vec![Card::new(joker, Suit::Joker); n];
                out.push(Combo::new(if n == 1 { Single } else { Pair }, joker, 1, cards));
            }
        }
        if pool.count(LITTLE_JOKER) == 2 && pool.count(BIG_JOKER) == 2 {
            let cards = vec![Card::LITTLE_JOKER, Card::LITTLE_JOKER, Card::BIG_JOKER, Card::BIG_JOKER];
            out.push(Combo::new(JokerBomb, 17, 4, cards));
        }

        // 三带二: triple rank t + pair rank p (a natural pair of jokers also counts).
        for t in ranks.clone().filter(|&t| anchor(t)) {
            for p in ranks.clone().filter(|&p| p != t && anchor(p)) {
                if let Some(cards) = pool.fill(&[(t, None, 3), (p, None, 2)]) {
                    out.push(Combo::new(TripleWithPair, ord(t), 1, cards));
                }
            }
            for joker in [LITTLE_JOKER, BIG_JOKER] {
                if pool.count(joker) == 2 {
                    if let Some(mut cards) = pool.fill(&[(t, None, 3)]) {
                        cards.extend([Card::new(joker, Suit::Joker); 2]);
                        out.push(Combo::new(TripleWithPair, ord(t), 1, cards));
                    }
                }
            }
        }

        // Runs by natural position: straights (5×1), 木板 (3×2), 钢板 (2×3).
        for (kind, units, width) in [(Straight, 5u8, 1usize), (PairStraight, 3, 2), (TripleStraight, 2, 3)] {
            for start in 1..=(15 - units) {
                let needs: Vec<_> = (start..start + units).map(|p| (natural_rank(p), None, width)).collect();
                if let Some(cards) = pool.fill(&needs) {
                    out.push(Combo::new(kind, start + units - 1, units, cards));
                }
            }
        }
        // 同花顺
        for suit in Suit::STANDARD {
            for start in 1..=10u8 {
                let needs: Vec<_> = (start..start + 5).map(|p| (natural_rank(p), Some(suit), 1)).collect();
                let missing: usize = needs.iter().map(|&(r, s, _)| usize::from(pool.count_suited(r, s.unwrap()) == 0)).sum();
                if missing <= w {
                    if let Some(cards) = pool.fill(&needs) {
                        out.push(Combo::new(StraightFlush, start + 4, 5, cards));
                    }
                }
            }
        }
        out
    }

    fn responses(&self, hand: &[Card], last: Option<&Combo>) -> Vec<Combo> {
        let all = self.enumerate(hand);
        match last {
            None => all,
            Some(b) => all.into_iter().filter(|a| self.beats(a, b)).collect(),
        }
    }
}

/// The card a tributing player must give: their highest by level order, wilds excluded.
pub fn tribute_candidates(rules: &Rules, hand: &[Card]) -> Vec<Card> {
    let best = hand.iter().filter(|c| !rules.is_wild(**c)).map(|c| rules.order(*c)).max();
    let mut out: Vec<Card> = hand
        .iter()
        .filter(|c| !rules.is_wild(**c) && Some(rules.order(**c)) == best)
        .copied()
        .collect();
    out.dedup();
    out
}

/// Cards a tribute receiver may hand back: rank 10 or lower; if the whole
/// hand is above 10, only the smallest card(s).
pub fn return_candidates(rules: &Rules, hand: &[Card]) -> Vec<Card> {
    let mut low: Vec<Card> = hand.iter().filter(|c| !c.is_joker() && c.rank <= TEN).copied().collect();
    if low.is_empty() {
        let min = hand.iter().map(|c| rules.order(*c)).min();
        low = hand.iter().filter(|c| Some(rules.order(**c)) == min).copied().collect();
    }
    low.dedup();
    low
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::cards;

    fn kinds(r: &Rules, s: &str) -> Vec<(ComboKind, u8, u8)> {
        let mut k: Vec<_> = r.classify(&cards(s)).iter().map(|c| (c.kind, c.key, c.len)).collect();
        k.sort();
        k.dedup();
        k
    }

    #[test]
    fn level_and_wild_ordering() {
        let r = Rules { level: 5 };
        use ComboKind::*;
        assert_eq!(kinds(&r, "5S"), vec![(Single, 15, 1)]);
        assert_eq!(kinds(&r, "5H"), vec![(Single, 15, 1)], "a wild alone is just the level card");
        assert_eq!(kinds(&r, "9S 5H"), vec![(Pair, 9, 1)]);
        assert_eq!(kinds(&r, "9S 9C 9D 5H"), vec![(Bomb, 9, 4)]);
        assert_eq!(kinds(&r, "3S 4D 6C 7C 5H"), vec![(Straight, 7, 5)]);
        assert_eq!(kinds(&r, "AS 2D 3C 4C 5S"), vec![(Straight, 5, 5)], "A-low straight with natural level");
        assert_eq!(kinds(&r, "TS JS QS KS AS"), vec![(Straight, 14, 5), (StraightFlush, 14, 5)]);
        assert_eq!(kinds(&r, "TS JS QS 5H AS"), vec![(Straight, 14, 5), (StraightFlush, 14, 5)]);
        assert_eq!(kinds(&r, "QS QD KS KD AS AH"), vec![(PairStraight, 14, 3)]);
        assert_eq!(kinds(&r, "AS AD AC 2S 2D 2H"), vec![(TripleStraight, 2, 2)]);
        assert_eq!(kinds(&r, "8S 8D 8C LJ LJ"), vec![(TripleWithPair, 8, 1)]);
        assert_eq!(kinds(&r, "LJ LJ BJ BJ"), vec![(JokerBomb, 17, 4)]);
        assert_eq!(kinds(&r, "LJ BJ"), vec![]);
    }

    #[test]
    fn bomb_hierarchy() {
        let r = Rules { level: 2 };
        let c = |s: &str| {
            let mut v = r.classify(&cards(s));
            v.sort_by_key(|c| c.kind);
            v.pop().unwrap()
        };
        let four = c("3S 3D 3C 3H");
        let five = c("3S 3D 3C 3H 3S");
        let sf = c("4S 5S 6S 7S 8S");
        let six = c("3S 3D 3C 3H 3S 3D");
        let jokers = c("LJ LJ BJ BJ");
        assert!(r.beats(&five, &four));
        assert!(r.beats(&sf, &five));
        assert!(r.beats(&six, &sf));
        assert!(r.beats(&jokers, &six));
        assert!(r.beats(&four, &c("2S 2D")), "any bomb beats a pair of level cards");
        assert!(r.beats(&c("2S"), &c("AS")), "level card beats ace");
        assert!(!r.beats(&c("BJ"), &c("BJ")));
    }

    #[test]
    fn tribute_skips_wilds() {
        let r = Rules { level: 7 };
        let hand = cards("7H 7S 3D AS");
        assert_eq!(tribute_candidates(&r, &hand), cards("7S"));
        assert_eq!(return_candidates(&r, &cards("JS 3D AS")), cards("3D"));
        // Nothing of rank ≤ 10: only the smallest card may go back.
        assert_eq!(return_candidates(&r, &cards("JS QD AS BJ")), cards("JS"));
    }
}
