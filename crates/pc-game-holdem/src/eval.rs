//! Poker hand evaluation for 5–7 cards using rank/suit bitmasks.
//!
//! The result is a `u32` where a larger value is a stronger hand:
//! `category << 20 | k1 << 16 | k2 << 12 | k3 << 8 | k4 << 4 | k5`.

use pc_core::Card;

pub const HIGH_CARD: u32 = 0;
pub const PAIR: u32 = 1;
pub const TWO_PAIR: u32 = 2;
pub const TRIPS: u32 = 3;
pub const STRAIGHT: u32 = 4;
pub const FLUSH: u32 = 5;
pub const FULL_HOUSE: u32 = 6;
pub const QUADS: u32 = 7;
pub const STRAIGHT_FLUSH: u32 = 8;

fn pack(cat: u32, kickers: &[u8]) -> u32 {
    let mut v = cat << 20;
    for (i, &k) in kickers.iter().take(5).enumerate() {
        v |= (k as u32) << (16 - 4 * i);
    }
    v
}

/// Highest straight top rank in a rank bitmask (bit r for rank r, A also low).
fn straight_top(mask: u16) -> Option<u8> {
    let m = if mask & (1 << 14) != 0 { mask | (1 << 1) } else { mask };
    (5..=14u8).rev().find(|&top| {
        let need = 0b11111u16 << (top - 4);
        m & need == need
    })
}

fn top_ranks(mask: u16, n: usize) -> Vec<u8> {
    (2..=14u8).rev().filter(|&r| mask & (1 << r) != 0).take(n).collect()
}

pub fn evaluate(cards: &[Card]) -> u32 {
    let mut counts = [0u8; 15];
    let mut suits = [0u16; 4];
    let mut ranks = 0u16;
    for c in cards {
        counts[c.rank as usize] += 1;
        suits[c.suit as usize] |= 1 << c.rank;
        ranks |= 1 << c.rank;
    }
    let mut flush = None;
    for &m in &suits {
        if m.count_ones() >= 5 {
            if let Some(top) = straight_top(m) {
                return pack(STRAIGHT_FLUSH, &[top]);
            }
            flush = Some(m);
        }
    }
    let (mut quads, mut trips, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
    for r in (2..=14u8).rev() {
        match counts[r as usize] {
            4 => quads.push(r),
            3 => trips.push(r),
            2 => pairs.push(r),
            _ => {}
        }
    }
    let kickers = |exclude: &[u8], n: usize| top_ranks(ranks & !exclude.iter().fold(0, |m, &r| m | (1 << r)), n);
    if let Some(&q) = quads.first() {
        return pack(QUADS, &[q, kickers(&[q], 1)[0]]);
    }
    if let Some(&t) = trips.first() {
        let pair = trips.get(1).copied().into_iter().chain(pairs.first().copied()).max();
        if let Some(p) = pair {
            return pack(FULL_HOUSE, &[t, p]);
        }
    }
    if let Some(m) = flush {
        return pack(FLUSH, &top_ranks(m, 5));
    }
    if let Some(top) = straight_top(ranks) {
        return pack(STRAIGHT, &[top]);
    }
    if let Some(&t) = trips.first() {
        let mut k = vec![t];
        k.extend(kickers(&[t], 2));
        return pack(TRIPS, &k);
    }
    if pairs.len() >= 2 {
        let (a, b) = (pairs[0], pairs[1]);
        return pack(TWO_PAIR, &[a, b, kickers(&[a, b], 1)[0]]);
    }
    if let Some(&p) = pairs.first() {
        let mut k = vec![p];
        k.extend(kickers(&[p], 3));
        return pack(PAIR, &k);
    }
    pack(HIGH_CARD, &top_ranks(ranks, 5))
}

pub fn category(value: u32) -> u32 {
    value >> 20
}

pub fn category_name_zh(value: u32) -> &'static str {
    match category(value) {
        STRAIGHT_FLUSH if (value >> 16) & 0xF == 14 => "皇家同花顺",
        STRAIGHT_FLUSH => "同花顺",
        QUADS => "四条",
        FULL_HOUSE => "葫芦",
        FLUSH => "同花",
        STRAIGHT => "顺子",
        TRIPS => "三条",
        TWO_PAIR => "两对",
        PAIR => "一对",
        _ => "高牌",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::cards;

    fn cat(s: &str) -> u32 {
        category(evaluate(&cards(s)))
    }

    #[test]
    fn categories() {
        assert_eq!(cat("AS KS QS JS TS 2D 3C"), STRAIGHT_FLUSH);
        assert_eq!(cat("AS 2S 3S 4S 5S 9D 9C"), STRAIGHT_FLUSH);
        assert_eq!(cat("9S 9H 9D 9C 2S"), QUADS);
        assert_eq!(cat("9S 9H 9D 2C 2S 3S 3D"), FULL_HOUSE);
        assert_eq!(cat("9S 9H 9D 2C 2S 2H 3D"), FULL_HOUSE);
        assert_eq!(cat("AS 9S 7S 4S 2S KD"), FLUSH);
        assert_eq!(cat("AS 2D 3C 4H 5S"), STRAIGHT);
        assert_eq!(cat("9S 9H 9D 2C 5S"), TRIPS);
        assert_eq!(cat("9S 9H 2D 2C 5S"), TWO_PAIR);
        assert_eq!(cat("9S 9H 2D 3C 5S"), PAIR);
        assert_eq!(cat("9S KH 2D 3C 5S"), HIGH_CARD);
    }

    #[test]
    fn ordering() {
        let e = |s: &str| evaluate(&cards(s));
        assert!(e("AS 2D 3C 4H 5S") < e("2S 3D 4C 5H 6S"), "wheel is the lowest straight");
        assert!(e("KS KD 3C 3H 9S") > e("KS KD 2C 2H AS"));
        assert!(e("AS AD 9C 8H 7S") > e("AS AD 9C 8H 6S"), "kickers decide");
        assert_eq!(e("AS AD 9C 8H 7S 2C 3D"), e("AH AC 9D 8S 7D 2S 4D"), "only best five count");
        assert!(e("2S 2D 2C 3H 3S") > e("AS KS QS JS 9S"), "full house beats flush");
    }
}
