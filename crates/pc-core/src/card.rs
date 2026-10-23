//! Playing cards.
//!
//! A [`Card`] is a `(rank, suit)` pair. Ranks use natural poker numbering
//! (`2..=14`, ace high) plus two joker ranks. Games define their own ordering on
//! top of this (e.g. 掼蛋 promotes the level rank), so `Card`'s derived `Ord` is
//! only a stable sort key, not a game strength.
//!
//! On the wire a card is a short string: rank char then suit char (`"AS"`,
//! `"TH"`, `"2D"`), or `"LJ"` / `"BJ"` for the little / big joker.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum Suit {
    #[serde(rename = "S")]
    Spades,
    #[serde(rename = "H")]
    Hearts,
    #[serde(rename = "C")]
    Clubs,
    #[serde(rename = "D")]
    Diamonds,
    #[serde(rename = "J")]
    Joker,
}

impl Suit {
    pub const STANDARD: [Suit; 4] = [Suit::Spades, Suit::Hearts, Suit::Clubs, Suit::Diamonds];

    pub fn to_char(self) -> char {
        match self {
            Suit::Spades => 'S',
            Suit::Hearts => 'H',
            Suit::Clubs => 'C',
            Suit::Diamonds => 'D',
            Suit::Joker => 'J',
        }
    }
}

/// Natural rank. `2..=14` for standard cards (14 = ace), then jokers.
pub type Rank = u8;

pub const TWO: Rank = 2;
pub const TEN: Rank = 10;
pub const JACK: Rank = 11;
pub const QUEEN: Rank = 12;
pub const KING: Rank = 13;
pub const ACE: Rank = 14;
pub const LITTLE_JOKER: Rank = 16;
pub const BIG_JOKER: Rank = 17;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, TS)]
#[ts(export, type = "string")]
pub struct Card {
    pub rank: Rank,
    pub suit: Suit,
}

impl Card {
    pub const LITTLE_JOKER: Card = Card { rank: LITTLE_JOKER, suit: Suit::Joker };
    pub const BIG_JOKER: Card = Card { rank: BIG_JOKER, suit: Suit::Joker };

    pub const fn new(rank: Rank, suit: Suit) -> Card {
        Card { rank, suit }
    }

    pub fn is_joker(self) -> bool {
        self.suit == Suit::Joker
    }

    pub fn rank_char(rank: Rank) -> char {
        match rank {
            2..=9 => (b'0' + rank) as char,
            TEN => 'T',
            JACK => 'J',
            QUEEN => 'Q',
            KING => 'K',
            ACE => 'A',
            _ => '?',
        }
    }

    fn rank_from_char(c: char) -> Option<Rank> {
        Some(match c {
            '2'..='9' => c as u8 - b'0',
            'T' => TEN,
            'J' => JACK,
            'Q' => QUEEN,
            'K' => KING,
            'A' => ACE,
            _ => return None,
        })
    }
}

impl fmt::Display for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.rank {
            LITTLE_JOKER => f.write_str("LJ"),
            BIG_JOKER => f.write_str("BJ"),
            r => write!(f, "{}{}", Card::rank_char(r), self.suit.to_char()),
        }
    }
}

impl fmt::Debug for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("invalid card code {0:?}")]
pub struct ParseCardError(pub String);

impl FromStr for Card {
    type Err = ParseCardError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "LJ" => return Ok(Card::LITTLE_JOKER),
            "BJ" => return Ok(Card::BIG_JOKER),
            _ => {}
        }
        let err = || ParseCardError(s.to_string());
        let mut chars = s.chars();
        let (r, su) = (chars.next().ok_or_else(err)?, chars.next().ok_or_else(err)?);
        if chars.next().is_some() {
            return Err(err());
        }
        let rank = Card::rank_from_char(r).ok_or_else(err)?;
        let suit = match su {
            'S' => Suit::Spades,
            'H' => Suit::Hearts,
            'C' => Suit::Clubs,
            'D' => Suit::Diamonds,
            _ => return Err(err()),
        };
        Ok(Card { rank, suit })
    }
}

impl Serialize for Card {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Card {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// Parse a whitespace-separated card list, e.g. `"AS KH LJ"`. Handy in tests.
pub fn cards(s: &str) -> Vec<Card> {
    s.split_whitespace()
        .map(|c| c.parse().unwrap_or_else(|e| panic!("{e}")))
        .collect()
}

/// Build `decks` copies of a 52-card deck, optionally with both jokers per deck.
pub fn build_deck(decks: usize, with_jokers: bool) -> Vec<Card> {
    let mut out = Vec::with_capacity(decks * 54);
    for _ in 0..decks {
        for suit in Suit::STANDARD {
            for rank in TWO..=ACE {
                out.push(Card::new(rank, suit));
            }
        }
        if with_jokers {
            out.push(Card::LITTLE_JOKER);
            out.push(Card::BIG_JOKER);
        }
    }
    out
}

/// Remove `taken` (as a multiset) from `hand`. Returns `false` and leaves
/// `hand` untouched if some card is missing.
pub fn remove_cards(hand: &mut Vec<Card>, taken: &[Card]) -> bool {
    let mut next = hand.clone();
    for c in taken {
        match next.iter().position(|h| h == c) {
            Some(i) => {
                next.swap_remove(i);
            }
            None => return false,
        }
    }
    next.sort();
    *hand = next;
    true
}

/// Whether `sub` is contained in `hand` as a multiset.
pub fn contains_all(hand: &[Card], sub: &[Card]) -> bool {
    let mut used = vec![false; hand.len()];
    sub.iter().all(|c| {
        match hand.iter().enumerate().position(|(i, h)| !used[i] && h == c) {
            Some(i) => {
                used[i] = true;
                true
            }
            None => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        for c in build_deck(1, true) {
            let s = c.to_string();
            assert_eq!(s.parse::<Card>().unwrap(), c);
            let json = serde_json::to_string(&c).unwrap();
            assert_eq!(serde_json::from_str::<Card>(&json).unwrap(), c);
        }
        assert_eq!(build_deck(2, true).len(), 108);
    }

    #[test]
    fn multiset_ops() {
        let mut hand = cards("AS AS KH LJ");
        assert!(contains_all(&hand, &cards("AS AS")));
        assert!(!contains_all(&hand, &cards("AS AS AS")));
        assert!(remove_cards(&mut hand, &cards("AS LJ")));
        assert_eq!(hand, cards("KH AS"));
        assert!(!remove_cards(&mut hand, &cards("BJ")));
    }

    #[test]
    fn parse_errors() {
        for bad in ["", "A", "ASX", "1S", "AX", "LJJ", "aS", "XJ", "AJ", "10S"] {
            let e = bad.parse::<Card>().unwrap_err();
            assert_eq!(e.0, bad);
            assert!(e.to_string().contains("invalid card code"));
        }
        assert!(serde_json::from_str::<Card>("\"ZZ\"").is_err());
        assert!(serde_json::from_str::<Card>("17").is_err());
        assert_eq!(serde_json::from_str::<Vec<Card>>("[\"LJ\",\"BJ\",\"TD\"]").unwrap(), cards("LJ BJ TD"));
    }

    #[test]
    #[should_panic(expected = "invalid card code")]
    fn cards_panics_on_bad_input() {
        cards("AS QQ");
    }

    #[test]
    fn display_and_helpers() {
        assert_eq!(format!("{:?}", cards("AS LJ BJ 2C")), "[AS, LJ, BJ, 2C]");
        assert_eq!(Card::rank_char(1), '?');
        assert_eq!(Card::rank_char(15), '?');
        assert_eq!(Card::rank_char(TEN), 'T');
        assert_eq!(Suit::Joker.to_char(), 'J');
        assert_eq!(Suit::STANDARD.map(Suit::to_char), ['S', 'H', 'C', 'D']);
        assert!(Card::BIG_JOKER.is_joker() && !Card::new(ACE, Suit::Spades).is_joker());
        assert_eq!(Card::new(QUEEN, Suit::Hearts).to_string(), "QH");
        assert_eq!(Card::new(KING, Suit::Clubs).to_string(), "KC");
        assert_eq!(Card::new(JACK, Suit::Diamonds).to_string(), "JD");
        assert_eq!(build_deck(1, false).len(), 52);
        assert_eq!(build_deck(0, true).len(), 0);
        assert!(contains_all(&[], &[]));
        assert!(!contains_all(&[], &cards("AS")));
        let mut hand = cards("3S");
        assert!(remove_cards(&mut hand, &[]));
        assert!(remove_cards(&mut hand, &cards("3S")));
        assert!(hand.is_empty());
    }
}
