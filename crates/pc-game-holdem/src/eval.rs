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

/// The five cards (of 5–7) that make the best hand.
pub fn best_five(cards: &[Card]) -> Vec<Card> {
    let n = cards.len();
    if n <= 5 {
        return cards.to_vec();
    }
    let mut best: Option<(u32, Vec<Card>)> = None;
    // Choose which cards to leave out (at most two for seven cards).
    for skip_a in 0..n {
        for skip_b in skip_a..n {
            if (n == 6 && skip_b != skip_a) || (n == 7 && skip_b == skip_a) {
                continue;
            }
            let five: Vec<Card> = (0..n).filter(|&i| i != skip_a && i != skip_b).map(|i| cards[i]).collect();
            if five.len() != 5 {
                continue;
            }
            let v = evaluate(&five);
            if best.as_ref().is_none_or(|(b, _)| v > *b) {
                best = Some((v, five));
            }
        }
    }
    best.map(|(_, f)| f).unwrap_or_default()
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
    fn best_five_picks_the_hand() {
        let seven = cards("AS KS QS JS TS 2D 3C");
        let mut best = best_five(&seven);
        best.sort();
        let mut want = cards("AS KS QS JS TS");
        want.sort();
        assert_eq!(best, want);
        assert_eq!(evaluate(&best_five(&cards("9S 9H 2D 2C 5S 7D"))), evaluate(&cards("9S 9H 2D 2C 7D")));
        assert_eq!(best_five(&cards("2S 3S 4S")).len(), 3);
        assert_eq!(evaluate(&best_five(&cards("9S 9H 9D 2C 2S 3S 3D"))), evaluate(&cards("9S 9H 9D 3S 3D")));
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

    #[test]
    fn edge_cases() {
        let e = |s: &str| evaluate(&cards(s));
        // Quads take the best remaining kicker, even from a pair.
        assert_eq!(e("9S 9H 9D 9C KS KD 2C"), pack(QUADS, &[9, 13]));
        // Two sets: the higher is the trips, the lower fills the house.
        assert_eq!(e("AS AD AC KS KD KC QS"), pack(FULL_HOUSE, &[14, 13]));
        assert_eq!(e("2S 2D 2C KS KD KC QS QH"), pack(FULL_HOUSE, &[13, 12]));
        // Three pairs: the best two plus the best kicker (here the third pair).
        assert_eq!(e("AS AD KS KD QS QD 2C"), pack(TWO_PAIR, &[14, 13, 12]));
        // A flush beats a straight made from the same cards.
        assert_eq!(category(e("9S 8S 7S 6S 2S 5D")), FLUSH);
        assert_eq!(e("AS KS 9S 7S 5S 3S 2S"), pack(FLUSH, &[14, 13, 9, 7, 5]), "best five of six suited");
        // Six in a row: the higher straight.
        assert_eq!(e("4S 5D 6C 7H 8S 9D"), pack(STRAIGHT, &[9]));
        assert_eq!(e("AS 2D 3C 4H 5S 6D"), pack(STRAIGHT, &[6]));
        // Straight flush outranks quads present in the same seven.
        assert_eq!(category(e("5H 6H 7H 8H 9H 9S 9D 9C")), STRAIGHT_FLUSH);
        assert!(e("AH 2H 3H 4H 5H") < e("2H 3H 4H 5H 6H"));
        // Trips kickers.
        assert_eq!(e("7S 7H 7D AS 2C 3D 9H"), pack(TRIPS, &[7, 14, 9]));
        assert_eq!(e("7S 2H 4D 9S JC"), pack(HIGH_CARD, &[11, 9, 7, 4, 2]));
        assert!(e("KS QD 9C 7H 5S") > e("KS QD 9C 7H 4S"));
    }

    #[test]
    fn names() {
        let n = |s: &str| category_name_zh(evaluate(&cards(s)));
        assert_eq!(n("AS KS QS JS TS"), "皇家同花顺");
        assert_eq!(n("9S KS QS JS TS"), "同花顺");
        assert_eq!(n("9S 9H 9D 9C 2S"), "四条");
        assert_eq!(n("9S 9H 9D 2C 2S"), "葫芦");
        assert_eq!(n("AS 9S 7S 4S 2S"), "同花");
        assert_eq!(n("AS 2D 3C 4H 5S"), "顺子");
        assert_eq!(n("9S 9H 9D 2C 5S"), "三条");
        assert_eq!(n("9S 9H 2D 2C 5S"), "两对");
        assert_eq!(n("9S 9H 2D 3C 5S"), "一对");
        assert_eq!(n("9S KH 2D 3C 5S"), "高牌");
        assert_eq!(category_name_zh(0), "高牌");
    }
}
