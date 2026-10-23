//! A small climbing ruleset used only by this crate's tests: singles, pairs,
//! triples (+1 kicker), 4-card bombs, straights of 3+ (3..=A) and a joker
//! bomb. Jokers are only playable as the joker bomb.

use pc_core::card::{ACE, BIG_JOKER, LITTLE_JOKER};
use pc_core::Card;

use crate::combo::{Combo, ComboKind, ComboRules, RankCounts};

#[derive(Clone, Copy)]
pub struct Toy;

impl ComboRules for Toy {
    fn enumerate(&self, hand: &[Card]) -> Vec<Combo> {
        use ComboKind::*;
        let rc = RankCounts::new(hand.iter().copied());
        let mut out = Vec::new();
        for r in 2..=ACE {
            let c = rc.count(r);
            for (n, kind) in [(1, Single), (2, Pair), (3, Triple), (4, Bomb)] {
                if c >= n {
                    out.push(Combo::new(kind, r, 1, rc.take(r, n).to_vec()));
                }
            }
            if c >= 3 {
                for k in (2..=ACE).filter(|&k| k != r && rc.count(k) > 0) {
                    let mut cards = rc.take(r, 3).to_vec();
                    cards.push(rc.take(k, 1)[0]);
                    out.push(Combo::new(TripleWithOne, r, 1, cards));
                }
            }
        }
        for start in 3..=ACE {
            let mut len = 0;
            while start + len <= ACE && rc.count(start + len) > 0 {
                len += 1;
                if len >= 3 {
                    let cards = (start..start + len).map(|r| rc.take(r, 1)[0]).collect();
                    out.push(Combo::new(Straight, start + len - 1, len, cards));
                }
            }
        }
        if rc.count(LITTLE_JOKER) > 0 && rc.count(BIG_JOKER) > 0 {
            out.push(Combo::new(JokerBomb, 17, 2, vec![Card::LITTLE_JOKER, Card::BIG_JOKER]));
        }
        out
    }

    fn beats(&self, a: &Combo, b: &Combo) -> bool {
        use ComboKind::*;
        match (a.kind, b.kind) {
            (_, JokerBomb) => false,
            (JokerBomb, _) => true,
            (Bomb, Bomb) => a.key > b.key,
            (Bomb, _) => true,
            (_, Bomb) => false,
            _ => a.kind == b.kind && a.len == b.len && a.size() == b.size() && a.key > b.key,
        }
    }

    fn order(&self, card: Card) -> u8 {
        card.rank
    }

    fn strength(&self, c: &Combo) -> f32 {
        if c.is_bomb() {
            1.0
        } else {
            ((c.key as f32 - 2.0) / 12.0).clamp(0.0, 1.0)
        }
    }
}
