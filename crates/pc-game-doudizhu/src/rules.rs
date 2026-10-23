//! 斗地主 combos: the 争上游 set with one deck (3 < … < A < 2 < 小王 < 大王;
//! straights ≥ 5 without 2; 连对 ≥ 3 pairs; 飞机带翅膀; 4-card 炸弹; 王炸),
//! plus 四带二 (four of a kind with two singles or two pairs), which is not a bomb.

use std::sync::OnceLock;

use pc_climbing::{Combo, ComboKind, ComboRules, RankCounts};
use pc_core::card::{BIG_JOKER, LITTLE_JOKER, TWO};
use pc_core::Card;
use pc_game_zhengshangyou::rules::{order_of, Kicker, Options as ZsyOptions, Rules as ZsyRules};

fn base() -> ZsyRules<'static> {
    static OPTS: OnceLock<ZsyOptions> = OnceLock::new();
    ZsyRules {
        opts: OPTS.get_or_init(|| ZsyOptions {
            decks: 1,
            rounds: 1,
            min_straight: 5,
            min_pair_straight: 3,
            kicker: Kicker::Any,
            two_in_straight: false,
            heart_three_leads: false,
        }),
    }
}

#[derive(Clone, Copy, Default)]
pub struct Rules;

fn rank_of(order: u8) -> u8 {
    if order == 15 {
        TWO
    } else {
        order
    }
}

impl ComboRules for Rules {
    fn order(&self, card: Card) -> u8 {
        order_of(card.rank)
    }

    fn strength(&self, c: &Combo) -> f32 {
        match c.kind {
            ComboKind::FourWithTwoSingles | ComboKind::FourWithTwoPairs => ((c.key as f32 - 3.0) / 14.0).clamp(0.0, 1.0),
            _ => base().strength(c),
        }
    }

    fn beats(&self, a: &Combo, b: &Combo) -> bool {
        base().beats(a, b)
    }

    fn classify(&self, cards: &[Card]) -> Vec<Combo> {
        let mut out = base().classify(cards);
        let mut counts = [0usize; 18];
        for c in cards {
            counts[order_of(c.rank) as usize] += 1;
        }
        let jokers = counts[LITTLE_JOKER as usize] + counts[BIG_JOKER as usize];
        for four in (3..=15u8).filter(|&o| counts[o as usize] == 4) {
            let mut rest = counts;
            rest[four as usize] = 0;
            match cards.len() {
                // Two singles (any two cards except the rocket).
                6 if jokers < 2 => out.push(Combo::new(ComboKind::FourWithTwoSingles, four, 1, cards.to_vec())),
                // Two pairs (of different ranks).
                8 if (3..=17).all(|o| rest[o] == 0 || rest[o] == 2) && rest.iter().filter(|&&c| c == 2).count() == 2 => {
                    out.push(Combo::new(ComboKind::FourWithTwoPairs, four, 1, cards.to_vec()))
                }
                _ => {}
            }
        }
        out
    }

    fn enumerate(&self, hand: &[Card]) -> Vec<Combo> {
        let mut out = base().enumerate(hand);
        let rc = RankCounts::new(hand.iter().copied());
        let count = |o: u8| rc.count(rank_of(o));
        for four in (3..=15u8).filter(|&o| count(o) == 4) {
            let quad = rc.take(rank_of(four), 4).to_vec();
            // Cheapest kickers: two lowest singles (not both jokers), two lowest pairs.
            let singles: Vec<Card> = {
                let mut v: Vec<Card> = hand.iter().filter(|c| order_of(c.rank) != four).copied().collect();
                v.sort_by_key(|c| order_of(c.rank));
                v
            };
            if singles.len() >= 2 && !(singles[0].is_joker() && singles[1].is_joker()) {
                let mut cards = quad.clone();
                cards.extend_from_slice(&singles[..2]);
                out.push(Combo::new(ComboKind::FourWithTwoSingles, four, 1, cards));
            }
            let pairs: Vec<u8> = (3..=15u8).filter(|&o| o != four && count(o) >= 2).take(2).collect();
            if pairs.len() == 2 {
                let mut cards = quad;
                for o in pairs {
                    cards.extend_from_slice(rc.take(rank_of(o), 2));
                }
                out.push(Combo::new(ComboKind::FourWithTwoPairs, four, 1, cards));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::cards;
    use ComboKind::*;

    fn kinds(s: &str) -> Vec<ComboKind> {
        let mut k: Vec<_> = Rules.classify(&cards(s)).iter().map(|c| c.kind).collect();
        k.sort();
        k
    }

    #[test]
    fn four_with_two() {
        assert_eq!(kinds("9S 9H 9D 9C 3S 5D"), vec![FourWithTwoSingles]);
        assert_eq!(kinds("9S 9H 9D 9C 3S 3D"), vec![FourWithTwoSingles]);
        assert_eq!(kinds("9S 9H 9D 9C 3S 3D 5S 5D"), vec![FourWithTwoPairs]);
        assert_eq!(kinds("9S 9H 9D 9C LJ BJ"), vec![], "the rocket cannot be kickers");
        assert_eq!(kinds("9S 9H 9D 9C"), vec![Bomb]);
        let a = Rules.classify(&cards("9S 9H 9D 9C 3S 5D")).remove(0);
        let b = Rules.classify(&cards("TS TH TD TC 3H 4D")).remove(0);
        let bomb = Rules.classify(&cards("3S 3H 3D 3C")).remove(0);
        assert!(Rules.beats(&b, &a) && !Rules.beats(&a, &b));
        assert!(Rules.beats(&bomb, &b), "a bomb beats 四带二");
        assert!(!a.is_bomb());
    }

    #[test]
    fn enumerate_finds_four_with_two() {
        let hand = cards("9S 9H 9D 9C 3S 3D 5S 5D KC");
        let all = Rules.enumerate(&hand);
        assert!(all.iter().any(|c| c.kind == FourWithTwoSingles && c.key == 9));
        assert!(all.iter().any(|c| c.kind == FourWithTwoPairs && c.key == 9));
        for c in &all {
            assert!(Rules.classify(&c.cards).iter().any(|x| x.same_play(c)), "{c:?} must classify");
        }
    }
}
