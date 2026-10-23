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
