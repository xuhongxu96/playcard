//! Client helper queries shared by climbing games.
//!
//! - `{"type":"hints"}` → legal plays, weakest first (the 提示 button cycles them)
//! - `{"type":"match","cards":[..]}` → legal interpretations of the selected cards
//! - `{"type":"arrange"}` → the hand in display order (game strength, descending)
//! - `{"type":"counter"}` → unseen cards per rank (记牌器)

use pc_core::{Card, RuleError};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::combo::{Combo, ComboRules};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Query {
    Hints,
    Match { cards: Vec<Card> },
    /// The hand sorted for display: strongest first, same ranks together.
    Arrange,
    /// 记牌器: cards not yet seen (not in my hand, not played), per rank.
    Counter,
}

pub struct QueryCtx<'a> {
    pub hand: &'a [Card],
    pub last: Option<&'a Combo>,
    pub played: &'a [Card],
    /// The full deck(s) in play, for the card counter.
    pub deck: Vec<Card>,
}

pub fn climbing_query<R: ComboRules>(rules: &R, ctx: QueryCtx, query: &Value) -> Result<Value, RuleError> {
    let QueryCtx { hand, last, played, deck } = ctx;
    let q = Query::deserialize(query).map_err(|e| RuleError::BadInput(e.to_string()))?;
    Ok(match q {
        Query::Hints => {
            let mut plays = rules.responses(hand, last);
            sort_for_hints(rules, &mut plays);
            json!(plays)
        }
        Query::Counter => {
            let mut unseen = deck;
            for c in hand.iter().chain(played) {
                if let Some(i) = unseen.iter().position(|x| x == c) {
                    unseen.swap_remove(i);
                }
            }
            // One entry per natural rank, strongest first.
            let mut ranks: Vec<(u8, u8)> = unseen.iter().map(|c| (rules.order(*c), c.rank)).collect();
            ranks.extend(deck_ranks(rules));
            ranks.sort_unstable_by(|a, b| b.cmp(a));
            ranks.dedup();
            let rows: Vec<Value> = ranks
                .into_iter()
                .map(|(_, rank)| {
                    let left = unseen.iter().filter(|c| c.rank == rank).count();
                    json!({ "rank": rank, "left": left })
                })
                .collect();
            json!(rows)
        }
        Query::Arrange => {
            let mut h = hand.to_vec();
            h.sort_by_key(|c| (std::cmp::Reverse(rules.order(*c)), std::cmp::Reverse(c.rank), c.suit));
            json!(h)
        }
        Query::Match { cards } => {
            if !pc_core::contains_all(hand, &cards) {
                return Ok(json!([]));
            }
            let mut plays: Vec<Combo> = rules
                .classify(&cards)
                .into_iter()
                .filter(|c| last.is_none_or(|b| rules.beats(c, b)))
                .collect();
            sort_for_hints(rules, &mut plays);
            json!(plays)
        }
    })
}

/// Non-bombs before bombs, then weakest first, then larger combos first.
pub fn sort_for_hints<R: ComboRules>(rules: &R, plays: &mut [Combo]) {
    plays.sort_by(|a, b| {
        (a.is_bomb(), rules.strength(a), std::cmp::Reverse(a.size()))
            .partial_cmp(&(b.is_bomb(), rules.strength(b), std::cmp::Reverse(b.size())))
            .unwrap()
    });
}

fn deck_ranks<R: ComboRules>(rules: &R) -> Vec<(u8, u8)> {
    let mut v: Vec<(u8, u8)> = (2..=14u8).map(|r| (rules.order(Card::new(r, pc_core::Suit::Spades)), r)).collect();
    v.push((rules.order(Card::LITTLE_JOKER), pc_core::card::LITTLE_JOKER));
    v.push((rules.order(Card::BIG_JOKER), pc_core::card::BIG_JOKER));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::combo::ComboKind;
    use crate::testrules::Toy;
    use pc_core::cards;

    fn q(hand: &[Card], last: Option<&Combo>, played: &[Card], query: Value) -> Result<Value, RuleError> {
        let ctx = QueryCtx { hand, last, played, deck: pc_core::build_deck(1, true) };
        climbing_query(&Toy, ctx, &query)
    }

    fn combos(v: Value) -> Vec<Combo> {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn hints_put_bombs_last_and_weak_plays_first() {
        let hand = cards("3S 3H 3D 3C 4S 5S 9D LJ BJ");
        let hints = combos(q(&hand, None, &[], json!({"type": "hints"})).unwrap());
        let first_bomb = hints.iter().position(Combo::is_bomb).unwrap();
        assert!(hints[first_bomb..].iter().all(Combo::is_bomb), "bombs come last");
        assert_eq!(hints[first_bomb].kind, ComboKind::Bomb);
        assert_eq!(hints.last().unwrap().kind, ComboKind::JokerBomb);
        // Among equally weak plays, larger combos first.
        assert_eq!(hints[0].key, 3);
        assert!(hints[0].size() >= hints[1].size() || hints[1].key > 3);
        // Following a pair of 4s: only higher pairs or bombs.
        let top = Toy.classify(&cards("4D 4H")).remove(0);
        let hints = combos(q(&hand, Some(&top), &[], json!({"type": "hints"})).unwrap());
        assert!(hints.iter().all(|c| c.is_bomb() || (c.kind == ComboKind::Pair && c.key > 4)));
        assert!(combos(q(&cards("2S"), Some(&top), &[], json!({"type": "hints"})).unwrap()).is_empty());
    }

    #[test]
    fn match_selection() {
        let hand = cards("3S 4S 5S 5H");
        let m = combos(q(&hand, None, &[], json!({"type": "match", "cards": ["3S", "4S", "5S"]})).unwrap());
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].kind, ComboKind::Straight);
        // Not held / not a combo / does not beat the table.
        assert!(combos(q(&hand, None, &[], json!({"type": "match", "cards": ["AS"]})).unwrap()).is_empty());
        assert!(combos(q(&hand, None, &[], json!({"type": "match", "cards": ["3S", "5H"]})).unwrap()).is_empty());
        let top = Toy.classify(&cards("9D")).remove(0);
        assert!(combos(q(&hand, Some(&top), &[], json!({"type": "match", "cards": ["5S"]})).unwrap()).is_empty());
        let m = combos(q(&hand, None, &[], json!({"type": "match", "cards": []})).unwrap());
        assert!(m.is_empty());
    }

    #[test]
    fn arrange_and_counter() {
        let hand = cards("3S AS 3H KD LJ");
        let a: Vec<Card> = serde_json::from_value(q(&hand, None, &[], json!({"type": "arrange"})).unwrap()).unwrap();
        assert_eq!(a, cards("LJ AS KD 3S 3H"));
        let played = cards("BJ AH AD");
        let rows = q(&hand, None, &played, json!({"type": "counter"})).unwrap();
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 15);
        assert_eq!(rows[0], json!({"rank": 17, "left": 0}));
        assert_eq!(rows[1], json!({"rank": 16, "left": 0}));
        assert_eq!(rows[2], json!({"rank": 14, "left": 1}));
        assert_eq!(rows[14], json!({"rank": 2, "left": 4}));
        // Cards outside the deck (e.g. a second copy) are simply not counted twice.
        let rows = q(&cards("AS AS"), None, &[], json!({"type": "counter"})).unwrap();
        assert_eq!(rows[2], json!({"rank": 14, "left": 3}));
    }

    #[test]
    fn bad_queries() {
        for bad in [json!(null), json!({}), json!({"type": "Hints"}), json!({"type": "match", "cards": "AS"}), json!([1])] {
            assert!(matches!(q(&[], None, &[], bad.clone()), Err(RuleError::BadInput(_))), "{bad}");
        }
    }

    #[test]
    fn sort_is_stable_for_equal_keys() {
        let mut v = vec![Toy.classify(&cards("5S 6S 7S")).remove(0), Toy.classify(&cards("7D")).remove(0), Toy.classify(&cards("6D 6H")).remove(0)];
        sort_for_hints(&Toy, &mut v);
        let keys: Vec<u8> = v.iter().map(|c| c.key).collect();
        assert_eq!(keys, vec![6, 7, 7], "weakest first, then the bigger combo");
        assert_eq!(v[1].kind, ComboKind::Straight);
    }
}
