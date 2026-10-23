//! The trick-taking turn loop shared by climbing games: play or pass, the
//! trick ends when everyone else passes, finished players drop out, and the
//! lead passes on (to the partner under 掼蛋's 接风 rule).

use pc_core::{contains_all, illegal, remove_cards, Card, RuleError, Seat};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::combo::{Combo, ComboRules};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", content = "combo", rename_all = "camelCase")]
pub enum TableAct {
    Play(Combo),
    Pass,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TrickEvent {
    Played { seat: Seat, combo: Combo },
    Passed { seat: Seat },
    /// `seat` won the trick; `leader` leads the next one.
    TrickWon { seat: Seat, leader: Seat },
    Finished { seat: Seat, place: u8 },
}

/// A player declined to beat `combo` (played by `over`). Public information
/// the AI uses to infer what that player lacks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PassRecord {
    pub seat: Seat,
    pub over: Seat,
    pub combo: Combo,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrickPlay {
    pub hands: Vec<Vec<Card>>,
    pub turn: Seat,
    pub last: Option<(Seat, Combo)>,
    pub passes: u8,
    pub finished: Vec<Seat>,
    /// Latest act of each seat in the current trick (for display).
    pub table: Vec<Option<TableAct>>,
    /// Every card played so far this deal.
    pub played: Vec<Card>,
    /// 接风: when a finished player's last play wins the trick, their partner leads.
    pub partner_takes_lead: bool,
    /// Every pass this deal, with what it declined.
    #[serde(default)]
    pub pass_log: Vec<PassRecord>,
}

impl TrickPlay {
    pub fn new(mut hands: Vec<Vec<Card>>, leader: Seat, partner_takes_lead: bool) -> TrickPlay {
        for h in &mut hands {
            h.sort();
        }
        let n = hands.len();
        TrickPlay {
            hands,
            turn: leader,
            last: None,
            passes: 0,
            finished: Vec::new(),
            table: vec![None; n],
            played: Vec::new(),
            partner_takes_lead,
            pass_log: Vec::new(),
        }
    }

    pub fn players(&self) -> usize {
        self.hands.len()
    }

    pub fn is_active(&self, s: Seat) -> bool {
        !self.finished.contains(&s)
    }

    pub fn active_count(&self) -> usize {
        self.players() - self.finished.len()
    }

    pub fn partner(&self, s: Seat) -> Seat {
        let n = self.players() as Seat;
        (s + n / 2) % n
    }

    /// Next active seat strictly after `from`, wrapping around.
    pub fn next_active(&self, from: Seat) -> Option<Seat> {
        let n = self.players() as Seat;
        (1..=n).map(|d| (from + d) % n).find(|&s| self.is_active(s))
    }

    /// Whether `seat` is leading (free to play any combo).
    pub fn is_lead(&self) -> bool {
        self.last.is_none()
    }

    fn check_turn(&self, seat: Seat) -> Result<(), RuleError> {
        if seat != self.turn || !self.is_active(seat) {
            return Err(RuleError::NotYourTurn);
        }
        Ok(())
    }

    pub fn play(&mut self, seat: Seat, combo: &Combo, rules: &impl ComboRules) -> Result<Vec<TrickEvent>, RuleError> {
        self.check_turn(seat)?;
        if combo.cards.is_empty() {
            return Err(illegal("empty play"));
        }
        if !contains_all(&self.hands[seat as usize], &combo.cards) {
            return Err(illegal("cards not in hand"));
        }
        if !rules.classify(&combo.cards).iter().any(|c| c.same_play(combo)) {
            return Err(illegal("cards do not form the declared combo"));
        }
        if let Some((_, top)) = &self.last {
            if !rules.beats(combo, top) {
                return Err(illegal("does not beat the current play"));
            }
        }
        remove_cards(&mut self.hands[seat as usize], &combo.cards);
        self.played.extend_from_slice(&combo.cards);
        self.table[seat as usize] = Some(TableAct::Play(combo.clone()));
        self.last = Some((seat, combo.clone()));
        self.passes = 0;
        let mut events = vec![TrickEvent::Played { seat, combo: combo.clone() }];
        if self.hands[seat as usize].is_empty() {
            self.finished.push(seat);
            events.push(TrickEvent::Finished { seat, place: self.finished.len() as u8 });
        }
        if let Some(next) = self.next_active(seat) {
            self.turn = next;
        }
        Ok(events)
    }

    pub fn pass(&mut self, seat: Seat) -> Result<Vec<TrickEvent>, RuleError> {
        self.check_turn(seat)?;
        let Some((top_seat, _)) = &self.last else {
            return Err(illegal("cannot pass when leading"));
        };
        let top_seat = *top_seat;
        if let Some((_, combo)) = &self.last {
            self.pass_log.push(PassRecord { seat, over: top_seat, combo: combo.clone() });
        }
        self.table[seat as usize] = Some(TableAct::Pass);
        self.passes += 1;
        let mut events = vec![TrickEvent::Passed { seat }];
        let needed = if self.is_active(top_seat) { self.active_count() - 1 } else { self.active_count() };
        if self.passes as usize >= needed {
            let leader = if self.is_active(top_seat) {
                top_seat
            } else if self.partner_takes_lead && self.is_active(self.partner(top_seat)) {
                self.partner(top_seat)
            } else {
                self.next_active(top_seat).unwrap_or(top_seat)
            };
            self.last = None;
            self.passes = 0;
            self.table.iter_mut().for_each(|t| *t = None);
            self.turn = leader;
            events.push(TrickEvent::TrickWon { seat: top_seat, leader });
        } else if let Some(next) = self.next_active(seat) {
            self.turn = next;
        }
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testrules::Toy;
    use pc_core::cards;

    fn c(s: &str) -> Combo {
        Toy.classify(&cards(s)).remove(0)
    }

    #[test]
    fn errors() {
        let mut t = TrickPlay::new(vec![cards("3S 4S 9D"), cards("5S 6S"), cards("7S 8S")], 0, false);
        assert_eq!((t.players(), t.active_count(), t.is_lead()), (3, 3, true));
        assert_eq!(t.play(1, &c("5S"), &Toy).unwrap_err(), RuleError::NotYourTurn);
        assert_eq!(t.pass(2).unwrap_err(), RuleError::NotYourTurn);
        assert!(matches!(t.pass(0), Err(RuleError::Illegal(_))), "cannot pass on lead");
        let empty = Combo::new(crate::ComboKind::Single, 3, 1, vec![]);
        assert!(matches!(t.play(0, &empty, &Toy), Err(RuleError::Illegal(_))));
        assert!(matches!(t.play(0, &c("AS"), &Toy), Err(RuleError::Illegal(_))), "not in hand");
        let lie = Combo { key: 9, ..c("3S") };
        assert!(matches!(t.play(0, &lie, &Toy), Err(RuleError::Illegal(_))), "misdeclared");
        let not_combo = Combo::new(crate::ComboKind::Pair, 4, 1, cards("3S 4S"));
        assert!(matches!(t.play(0, &not_combo, &Toy), Err(RuleError::Illegal(_))));
        t.play(0, &c("9D"), &Toy).unwrap();
        assert!(!t.is_lead());
        assert!(matches!(t.play(1, &c("5S"), &Toy), Err(RuleError::Illegal(_))), "does not beat");
        assert_eq!(t.hands[0], cards("3S 4S"), "failed plays change nothing");
    }

    #[test]
    fn trick_won_by_active_player() {
        let mut t = TrickPlay::new(vec![cards("3S 4S"), cards("5S 6S"), cards("7S 8S")], 0, false);
        t.play(0, &c("3S"), &Toy).unwrap();
        t.play(1, &c("5S"), &Toy).unwrap();
        assert_eq!(t.pass(2).unwrap(), vec![TrickEvent::Passed { seat: 2 }]);
        assert_eq!(t.table[2], Some(TableAct::Pass));
        let evs = t.pass(0).unwrap();
        assert_eq!(evs[1], TrickEvent::TrickWon { seat: 1, leader: 1 });
        assert!(t.is_lead() && t.table.iter().all(Option::is_none));
        assert_eq!(t.turn, 1);
        assert_eq!(t.played, cards("3S 5S"));
    }

    #[test]
    fn finisher_hands_the_lead_on() {
        // 接风: the finished player's partner leads.
        let hands = || vec![cards("9S"), cards("3S 4S"), cards("5S 6S"), cards("7S 8S")];
        let mut t = TrickPlay::new(hands(), 0, true);
        let evs = t.play(0, &c("9S"), &Toy).unwrap();
        assert_eq!(evs[1], TrickEvent::Finished { seat: 0, place: 1 });
        assert!(!t.is_active(0));
        assert_eq!(t.active_count(), 3);
        assert_eq!(t.partner(0), 2);
        for s in [1, 2] {
            t.pass(s).unwrap();
        }
        let evs = t.pass(3).unwrap();
        assert_eq!(evs[1], TrickEvent::TrickWon { seat: 0, leader: 2 });
        // Without 接风 the next active seat leads.
        let mut t = TrickPlay::new(hands(), 0, false);
        t.play(0, &c("9S"), &Toy).unwrap();
        for s in [1, 2] {
            t.pass(s).unwrap();
        }
        assert_eq!(t.pass(3).unwrap()[1], TrickEvent::TrickWon { seat: 0, leader: 1 });
        // With 接风 but the partner already out: next active seat.
        let mut t = TrickPlay::new(hands(), 0, true);
        t.finished.push(2);
        t.play(0, &c("9S"), &Toy).unwrap();
        t.pass(1).unwrap();
        assert_eq!(t.pass(3).unwrap()[1], TrickEvent::TrickWon { seat: 0, leader: 1 });
        assert_eq!(t.next_active(3), Some(1));
    }

    #[test]
    fn last_player_out_keeps_turn() {
        let mut t = TrickPlay::new(vec![cards("3S"), cards("4S")], 0, false);
        t.finished.push(1);
        t.play(0, &c("3S"), &Toy).unwrap();
        assert_eq!(t.next_active(0), None);
        assert_eq!(t.turn, 0);
    }

    #[test]
    fn wire_format() {
        let a = TableAct::Play(c("3S"));
        let v = serde_json::to_value(&a).unwrap();
        assert_eq!(v["type"], "play");
        assert_eq!(serde_json::from_value::<TableAct>(v).unwrap(), a);
        assert_eq!(serde_json::to_value(TableAct::Pass).unwrap(), serde_json::json!({"type": "pass"}));
        let e = serde_json::to_value(TrickEvent::TrickWon { seat: 1, leader: 2 }).unwrap();
        assert_eq!(e, serde_json::json!({"type": "trickWon", "seat": 1, "leader": 2}));
    }
}
