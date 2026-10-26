//! Step through a finished match (for the replay / review screen).

use pc_core::{rng_from_seed, GamePlugin, GameSession, Rng, RuleError, Seat};
use pc_protocol::ReplayData;
use serde_json::{json, Value};

pub struct Replayer {
    data: ReplayData,
    plugin: &'static dyn GamePlugin,
    session: Box<dyn GameSession>,
    rng: Rng,
    pos: usize,
    /// Step indices at which a new deal / hand begins.
    markers: Vec<usize>,
    /// Actions recorded but no longer replayable (e.g. incompatible rules or RNG behavior).
    dropped: usize,
}

fn bad(e: impl ToString) -> RuleError {
    RuleError::BadInput(e.to_string())
}

impl Replayer {
    pub fn new(data: ReplayData) -> Result<Replayer, RuleError> {
        let plugin = pc_games::plugin(&data.game).ok_or_else(|| bad("unknown game"))?;
        let seed: u64 = data.seed.parse().map_err(bad)?;
        let mut rng = rng_from_seed(seed);
        let session = plugin.new_session(&data.options, data.players as usize, &mut rng)?;
        let mut r = Replayer { data, plugin, session, rng, pos: 0, markers: vec![0], dropped: 0 };
        // One pass to find where deals start; then rewind.
        let mut markers = vec![0];
        for i in 0..r.data.actions.len() {
            let Ok(events) = r.step() else {
                r.dropped = r.data.actions.len() - i;
                r.data.actions.truncate(i);
                break;
            };
            if events.iter().any(|e| matches!(e["type"].as_str(), Some("deal" | "handStart"))) {
                markers.push(i + 1);
            }
        }
        r.markers = markers;
        r.rewind()?;
        Ok(r)
    }

    fn rewind(&mut self) -> Result<(), RuleError> {
        let seed: u64 = self.data.seed.parse().map_err(bad)?;
        self.rng = rng_from_seed(seed);
        self.session = self.plugin.new_session(&self.data.options, self.data.players as usize, &mut self.rng)?;
        self.pos = 0;
        Ok(())
    }

    fn step(&mut self) -> Result<Vec<Value>, RuleError> {
        let s = &self.data.actions[self.pos];
        let events = self.session.apply(s.seat, &s.action, &mut self.rng)?;
        self.pos += 1;
        Ok(events)
    }

    pub fn len(&self) -> usize {
        self.data.actions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.actions.is_empty()
    }

    pub fn markers(&self) -> &[usize] {
        &self.markers
    }

    /// How many recorded actions could not be replayed (0 for a sound replay).
    pub fn dropped(&self) -> usize {
        self.dropped
    }

    /// Move to the state after `pos` actions.
    pub fn seek(&mut self, pos: usize) -> Result<(), RuleError> {
        let pos = pos.min(self.len());
        if pos < self.pos {
            self.rewind()?;
        }
        while self.pos < pos {
            self.step()?;
        }
        Ok(())
    }

    /// The position as `viewer` saw it, plus every hand and the next action.
    pub fn frame(&self, viewer: Option<Seat>) -> Value {
        let next = self.data.actions.get(self.pos);
        json!({
            "step": self.pos,
            "view": self.session.view(viewer),
            "hands": self.session.hands(),
            "toAct": self.session.to_act(),
            "next": next,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_local_bot, Input, Output, Room};
    use pc_core::Level;
    use pc_protocol::{ClientMsg, SeatKind, ServerMsg, PROTOCOL_VERSION};
    use serde_json::json;

    #[test]
    fn finished_match_replays_to_the_same_outcome() {
        let mut room = Room::new("r", "h", 5);
        let mut inbox = Vec::new();
        let mut queue = vec![
            Input::Connected(1),
            Input::Message(1, ClientMsg::Hello { name: "h".into(), token: Some("h".into()), version: PROTOCOL_VERSION, avatar: String::new() }),
            Input::Message(1, ClientMsg::Configure { game: "zhengshangyou".into(), options: json!({"rounds": 2}), players: 3 }),
            Input::Message(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } }),
            Input::Message(1, ClientMsg::Start),
        ];
        queue.reverse();
        while let Some(i) = queue.pop() {
            for o in room.handle(i) {
                match o {
                    Output::Send(_, m) => inbox.push(m),
                    Output::RunBot(job) => {
                        let action = run_local_bot(&job, job.job);
                        queue.push(Input::BotDone { job: job.job, seat: job.seat, action, summary: None });
                    }
                }
            }
        }
        let last = inbox.iter().rev().find_map(|m| match m {
            ServerMsg::Game(u) => Some(u.clone()),
            _ => None,
        });
        let last = last.unwrap();
        let data = last.replay.clone().expect("replay attached at match end");
        let mut r = Replayer::new(data).unwrap();
        assert_eq!(r.markers().len(), 2, "two deals");
        r.seek(r.len()).unwrap();
        assert_eq!(r.frame(None)["view"], last.view);
        r.seek(3).unwrap();
        assert_eq!(r.frame(None)["step"], 3);
        assert_eq!(r.frame(None)["hands"].as_array().unwrap().len(), 3);
    }

    fn data(actions: Vec<pc_protocol::ReplayStep>) -> ReplayData {
        ReplayData { game: "zhengshangyou".into(), options: json!({"rounds": 1}), players: 3, seed: "7".into(), actions }
    }

    #[test]
    fn bad_replays_are_errors_not_panics() {
        let err = |d: ReplayData| Replayer::new(d).err().expect("should fail");
        assert!(matches!(err(ReplayData { game: "nope".into(), ..data(vec![]) }), RuleError::BadInput(m) if m == "unknown game"));
        assert!(matches!(err(ReplayData { seed: "-1".into(), ..data(vec![]) }), RuleError::BadInput(_)));
        assert!(matches!(err(ReplayData { seed: "18446744073709551616".into(), ..data(vec![]) }), RuleError::BadInput(_)));
        assert!(err(ReplayData { players: 9, ..data(vec![]) }) != RuleError::NotYourTurn);
        assert!(err(ReplayData { options: json!("x"), ..data(vec![]) }) != RuleError::NotYourTurn);
    }

    #[test]
    fn replays_from_older_versions_play_up_to_the_first_bad_move() {
        // A log with a move the game rejects (tampered, or rules changed since).
        let bogus = pc_protocol::ReplayStep { seat: 0, action: json!({"type": "fly"}) };
        let mut r = Replayer::new(data(vec![bogus.clone(), bogus])).unwrap();
        assert_eq!((r.len(), r.dropped()), (0, 2));
        r.seek(5).unwrap();
        assert!(r.frame(Some(0))["next"].is_null());

        // Valid prefix kept: replay a real first move, then garbage.
        let plugin = pc_games::plugin("zhengshangyou").unwrap();
        let mut rng = rng_from_seed(7);
        let s = plugin.new_session(&json!({"rounds": 1}), 3, &mut rng).unwrap();
        let seat = s.to_act()[0];
        let action = plugin.bot_decide(&s.view(Some(seat)), seat, pc_core::Level::Easy, &mut rng).unwrap();
        let good = pc_protocol::ReplayStep { seat, action };
        let bad = pc_protocol::ReplayStep { seat, action: json!({"type": "pass"}) };
        let r = Replayer::new(data(vec![good, bad.clone(), bad])).unwrap();
        assert_eq!((r.len(), r.dropped()), (1, 2));
    }

    #[test]
    fn empty_replay_and_seeking_bounds() {
        let mut r = Replayer::new(data(vec![])).unwrap();
        assert!(r.is_empty());
        assert_eq!(r.len(), 0);
        assert_eq!(r.markers(), [0]);
        r.seek(10).unwrap();
        let f = r.frame(Some(1));
        assert_eq!(f["step"], 0);
        assert!(f["next"].is_null());
        assert_eq!(f["view"]["me"], 1);
        assert_eq!(f["hands"].as_array().unwrap().len(), 3, "replays show every hand");

        // One real move: seek forward, back and past the end.
        let plugin = pc_games::plugin("zhengshangyou").unwrap();
        let mut rng = rng_from_seed(7);
        let s = plugin.new_session(&json!({"rounds": 1}), 3, &mut rng).unwrap();
        let seat = s.to_act()[0];
        let action = plugin.bot_decide(&s.view(Some(seat)), seat, pc_core::Level::Easy, &mut rng).unwrap();
        let mut r = Replayer::new(data(vec![pc_protocol::ReplayStep { seat, action: action.clone() }])).unwrap();
        assert!(!r.is_empty());
        assert_eq!(r.frame(None)["next"], json!({"seat": seat, "action": action}));
        r.seek(5).unwrap();
        assert_eq!(r.frame(None)["step"], 1);
        assert!(r.frame(None)["next"].is_null());
        r.seek(0).unwrap();
        assert_eq!(r.frame(None)["step"], 0);
    }
}
