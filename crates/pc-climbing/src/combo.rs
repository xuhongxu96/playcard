//! Combinations ("牌型") shared by climbing games, and the [`ComboRules`] trait
//! each game implements to define which combos exist and how they compare.

use pc_core::Card;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ComboKind {
    Single,
    Pair,
    Triple,
    TripleWithOne,
    TripleWithPair,
    /// 顺子
    Straight,
    /// 连对 / 木板
    PairStraight,
    /// 飞机（不带）/ 钢板
    TripleStraight,
    /// 飞机带单
    PlaneWithSingles,
    /// 飞机带对
    PlaneWithPairs,
    Bomb,
    StraightFlush,
    JokerBomb,
}

/// One playable combination. `key` is the comparison value in the game's own
/// ordering; `len` is the number of units (straight length, pair count, ...).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Combo {
    pub kind: ComboKind,
    pub key: u8,
    pub len: u8,
    pub cards: Vec<Card>,
}

impl Combo {
    pub fn new(kind: ComboKind, key: u8, len: u8, mut cards: Vec<Card>) -> Combo {
        cards.sort();
        Combo { kind, key, len, cards }
    }

    /// Same shape and strength, regardless of the concrete cards used.
    pub fn same_play(&self, other: &Combo) -> bool {
        self.kind == other.kind && self.key == other.key && self.len == other.len && self.size() == other.size()
    }

    pub fn size(&self) -> usize {
        self.cards.len()
    }

    pub fn is_bomb(&self) -> bool {
        matches!(self.kind, ComboKind::Bomb | ComboKind::StraightFlush | ComboKind::JokerBomb)
    }
}

pub trait ComboRules {
    /// Every distinct combo that can be formed from `hand`.
    fn enumerate(&self, hand: &[Card]) -> Vec<Combo>;

    /// All interpretations of exactly `cards` as a single combo.
    fn classify(&self, cards: &[Card]) -> Vec<Combo> {
        self.enumerate(cards).into_iter().filter(|c| c.size() == cards.len()).collect()
    }

    /// Whether `a` may be played on top of `b`.
    fn beats(&self, a: &Combo, b: &Combo) -> bool;

    /// Game-order value of a single card (higher is stronger).
    fn order(&self, card: Card) -> u8;

    /// Rough "control" of a combo in `[0, 1]`: how likely it is to win the trick.
    fn strength(&self, c: &Combo) -> f32;

    /// Legal plays from `hand` given the combo currently on the table.
    fn responses(&self, hand: &[Card], last: Option<&Combo>) -> Vec<Combo> {
        let all = self.enumerate(hand);
        match last {
            None => all,
            Some(b) => all.into_iter().filter(|a| self.beats(a, b)).collect(),
        }
    }
}

/// Per-rank histogram helper used by the enumerators.
#[derive(Clone, Debug, Default)]
pub struct RankCounts {
    /// Indexed by natural rank (`0..=17`); holds the actual cards.
    pub by_rank: [Vec<Card>; 18],
}

impl RankCounts {
    pub fn new(cards: impl IntoIterator<Item = Card>) -> RankCounts {
        let mut rc = RankCounts::default();
        for c in cards {
            rc.by_rank[c.rank as usize].push(c);
        }
        rc
    }

    pub fn count(&self, rank: u8) -> usize {
        self.by_rank[rank as usize].len()
    }

    pub fn take(&self, rank: u8, n: usize) -> &[Card] {
        &self.by_rank[rank as usize][..n]
    }
}
