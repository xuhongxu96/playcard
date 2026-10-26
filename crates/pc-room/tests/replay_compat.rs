//! Replays are saved on players' devices and opened by later versions.
//! Each fixture is a full match recorded by the room; if a rules change makes
//! one stop replaying (or end differently), this test fails, so the change is
//! made knowingly. Old replays still open in the app (playback stops at the
//! first move that no longer applies), but that is a fallback, not a goal.
//!
//! Regenerate after an intentional change: `PLAYCARD_REGEN_REPLAYS=1 cargo test -p pc-room --test replay_compat`

use pc_core::Level;
use pc_protocol::{ClientMsg, ReplayData, SeatKind, ServerMsg, PROTOCOL_VERSION};
use pc_room::replay::Replayer;
use pc_room::{run_local_bot, Input, Output, Room};
use serde_json::{json, Value};
use std::path::PathBuf;

const GAMES: &[(&str, u8, &str)] = &[
    ("zhengshangyou", 4, r#"{"rounds": 2}"#),
    ("doudizhu", 3, r#"{"rounds": 2}"#),
    ("guandan", 4, r#"{"startLevel": 14}"#),
    ("texas-holdem", 4, r#"{"maxHands": 6}"#),
];

fn path(game: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/replays").join(format!("{game}.json"))
}

/// Play a whole match with bots in every seat; return the replay and final view.
fn record(game: &str, players: u8, options: Value) -> (ReplayData, Value) {
    let mut room = Room::new("r", "h", 11);
    let mut queue = vec![
        Input::Connected(1),
        Input::Message(1, ClientMsg::Hello { name: "h".into(), token: Some("h".into()), version: PROTOCOL_VERSION, avatar: String::new() }),
        Input::Message(1, ClientMsg::Configure { game: game.into(), options, players }),
    ];
    for seat in 0..players {
        queue.push(Input::Message(1, ClientMsg::SetSeat { seat, kind: SeatKind::Bot { level: Level::Easy } }));
    }
    queue.push(Input::Message(1, ClientMsg::Start));
    queue.reverse();
    let mut last = None;
    while let Some(i) = queue.pop() {
        for o in room.handle(i) {
            match o {
                Output::Send(_, ServerMsg::Game(u)) => last = Some(u),
                Output::Send(..) => {}
                Output::RunBot(job) => {
                    let action = run_local_bot(&job, job.job);
                    queue.push(Input::BotDone { job: job.job, seat: job.seat, action, summary: None });
                }
            }
        }
    }
    let u = last.expect("game updates");
    let data = u.replay.expect("match finished with a replay");
    let mut r = Replayer::new(data.clone()).unwrap();
    r.seek(r.len()).unwrap();
    (data, r.frame(None)["view"].clone())
}

#[test]
fn saved_replays_from_this_version_still_replay() {
    let regen = std::env::var_os("PLAYCARD_REGEN_REPLAYS").is_some();
    for &(game, players, options) in GAMES {
        let p = path(game);
        if regen || !p.exists() {
            let (data, end) = record(game, players, serde_json::from_str(options).unwrap());
            std::fs::write(&p, serde_json::to_string(&json!({ "data": data, "end": end })).unwrap()).unwrap();
        }
        let fixture: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        let data: ReplayData = serde_json::from_value(fixture["data"].clone()).unwrap();
        let n = data.actions.len();
        let mut r = Replayer::new(data).unwrap();
        assert_eq!(r.dropped(), 0, "{game}: recorded moves no longer apply — rules changed? see header");
        assert_eq!(r.len(), n);
        assert!(r.markers().len() >= 2, "{game}: several deals / hands");
        r.seek(n).unwrap();
        assert_eq!(r.frame(None)["view"], fixture["end"], "{game}: the match now ends differently");
        // Every intermediate frame renders for every seat.
        for pos in (0..=n).step_by(7) {
            r.seek(pos).unwrap();
            for seat in 0..players {
                assert_eq!(r.frame(Some(seat))["hands"].as_array().unwrap().len(), players as usize);
            }
        }
    }
}

/// A real replay saved by an earlier build (6-player hold'em, before later
/// rule fixes): it must open and play up to where it diverges.
#[test]
fn replay_from_an_older_build_opens_and_plays_its_valid_prefix() {
    let data: ReplayData = serde_json::from_str(&std::fs::read_to_string(path("old-holdem-6p")).unwrap()).unwrap();
    let total = data.actions.len();
    let mut r = Replayer::new(data).unwrap();
    assert!(r.dropped() > 0 && r.len() > 0 && r.len() + r.dropped() == total);
    r.seek(r.len()).unwrap();
    assert!(r.frame(Some(0))["next"].is_null(), "playback ends cleanly at the cut");
}
