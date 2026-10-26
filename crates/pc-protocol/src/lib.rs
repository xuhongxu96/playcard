//! Wire protocol: JSON messages exchanged over WebSocket (or an in-process
//! channel for the local player). The host is authoritative and only ever
//! sends each client the view of its own seat.

use pc_core::{GameMeta, Level, Outcome, RuleError, Seat};
use pc_llm::{LlmProfile, LlmTurn};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

pub const PROTOCOL_VERSION: u32 = 1;

pub type ClientId = u64;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum SeatKind {
    /// A seat for a human; `occupant` says who sits there.
    Human,
    Bot { level: Level },
    /// Language-model player; falls back to a local bot of `fallback` level.
    Llm { profile: String, fallback: Level },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct SeatInfo {
    pub kind: SeatKind,
    pub occupant: Option<ClientId>,
    pub name: String,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct RoomInfo {
    pub name: String,
    pub game: GameMeta,
    pub options: Value,
    pub seats: Vec<SeatInfo>,
    pub started: bool,
    pub host: ClientId,
    pub clients: Vec<ClientInfo>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ClientInfo {
    pub id: ClientId,
    pub name: String,
    pub connected: bool,
    #[serde(default)]
    pub avatar: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientMsg {
    /// First message. `token` resumes an earlier session after a disconnect.
    Hello {
        name: String,
        token: Option<String>,
        version: u32,
        /// Avatar (an emoji) shown to other players.
        #[serde(default)]
        avatar: String,
    },
    TakeSeat { seat: Seat },
    LeaveSeat,
    /// Host only: choose the game, its options and the number of seats.
    Configure { game: String, options: Value, players: u8 },
    /// Host only.
    SetSeat { seat: Seat, kind: SeatKind },
    /// Host only: deal the first hand (or restart after the match).
    Start,
    /// Host only: abandon the match and return to the lobby.
    Stop,
    Action { action: Value },
    /// Ask the host to evaluate a client helper query against my view.
    Query { id: u32, query: Value },
    /// Ask the host to call an LLM on my behalf (web clients cannot make
    /// cross-origin requests). The profile is only sent to the LAN host.
    LlmExplain {
        id: u32,
        profile: LlmProfile,
        game: String,
        view: Value,
        seat: Seat,
        question: String,
        /// Earlier coach turns in this match (bounded by the client).
        #[serde(default)]
        history: Vec<LlmTurn>,
        /// Match-scoped routing/caching key.
        #[serde(default)]
        session: Option<String>,
    },
    LlmListModels { id: u32, profile: LlmProfile },
    Chat { text: String },
    Ping { t: f64 },
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerMsg {
    Welcome { client: ClientId, token: String, host: bool, version: u32 },
    Room { room: RoomInfo },
    Game(GameUpdate),
    QueryResult { id: u32, result: Result<Value, RuleError> },
    /// Result of [`ClientMsg::LlmExplain`].
    LlmExplain { id: u32, text: Option<String>, error: Option<String> },
    /// Result of [`ClientMsg::LlmListModels`].
    LlmListModels { id: u32, models: Vec<String>, error: Option<String> },
    /// A non-fatal host notice, e.g. an LLM seat falling back to a local bot.
    /// `code` is stable for translation (with `args`); `message` is a Chinese fallback.
    Notice { code: String, message: String, args: Vec<String> },
    /// `code` is stable for translation (with `args`); `message` is a Chinese fallback.
    Error { code: String, message: String, args: Vec<String> },
    /// `seat` is the sender's seat (for showing emotes at their place).
    Chat { from: String, seat: Option<Seat>, text: String },
    Pong { t: f64 },
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdate {
    /// Increments on every state change.
    pub seq: u64,
    pub game: String,
    /// The receiver's seat, if seated.
    pub seat: Option<Seat>,
    pub view: Value,
    /// Events since the previous update (for animation).
    pub events: Vec<Value>,
    pub to_act: Vec<Seat>,
    pub outcome: Option<Outcome>,
    /// Which seat produced `events` (for attribution in the UI).
    pub actor: Option<Seat>,
    /// Full record of the match, included only once it is over.
    pub replay: Option<ReplayData>,
}

/// Everything needed to replay a match deterministically.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct ReplayData {
    pub game: String,
    pub options: Value,
    pub players: u8,
    /// Decimal string: u64 does not fit in a JS number.
    pub seed: String,
    pub actions: Vec<ReplayStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ReplayStep {
    pub seat: Seat,
    pub action: Value,
}

impl ServerMsg {
    pub fn error(message: impl Into<String>) -> ServerMsg {
        ServerMsg::Error { code: "other".into(), message: message.into(), args: vec![] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::{Level, Outcome, RuleError};
    use serde_json::json;

    /// Serialize, parse back, serialize again: the JSON must be identical and
    /// carry the expected `type` tag.
    fn roundtrip<T: Serialize + serde::de::DeserializeOwned>(msg: &T, tag: &str) -> Value {
        let v = serde_json::to_value(msg).unwrap();
        assert_eq!(v["type"], tag, "{v}");
        let text = serde_json::to_string(msg).unwrap();
        let back: T = serde_json::from_str(&text).unwrap();
        assert_eq!(serde_json::to_value(&back).unwrap(), v);
        v
    }

    fn room() -> RoomInfo {
        RoomInfo {
            name: "房间".into(),
            game: GameMeta {
                id: "guandan".into(),
                name_zh: "掼蛋".into(),
                name_en: "Guan Dan".into(),
                min_players: 4,
                max_players: 4,
                default_players: 4,
                teams: true,
            },
            options: json!({"startLevel": 2}),
            seats: vec![
                SeatInfo { kind: SeatKind::Human, occupant: Some(1), name: "a".into(), connected: true },
                SeatInfo { kind: SeatKind::Bot { level: Level::Master }, occupant: None, name: String::new(), connected: true },
                SeatInfo {
                    kind: SeatKind::Llm { profile: "claude".into(), fallback: Level::Easy },
                    occupant: None,
                    name: String::new(),
                    connected: false,
                },
            ],
            started: false,
            host: 1,
            clients: vec![ClientInfo { id: 1, name: "a".into(), connected: true, avatar: "🐼".into() }],
        }
    }

    #[test]
    fn client_messages_roundtrip() {
        let profile = pc_llm::presets().into_iter().next().unwrap();
        let cases = [
            (ClientMsg::Hello { name: "张三".into(), token: Some("t".into()), version: PROTOCOL_VERSION, avatar: String::new() }, "hello"),
            (ClientMsg::Hello { name: "x".into(), token: None, version: 0, avatar: String::new() }, "hello"),
            (ClientMsg::TakeSeat { seat: 3 }, "takeSeat"),
            (ClientMsg::LeaveSeat, "leaveSeat"),
            (ClientMsg::Configure { game: "texas-holdem".into(), options: Value::Null, players: 6 }, "configure"),
            (ClientMsg::SetSeat { seat: 1, kind: SeatKind::Bot { level: Level::Hard } }, "setSeat"),
            (ClientMsg::SetSeat { seat: 1, kind: SeatKind::Llm { profile: "p".into(), fallback: Level::Normal } }, "setSeat"),
            (ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human }, "setSeat"),
            (ClientMsg::Start, "start"),
            (ClientMsg::Stop, "stop"),
            (ClientMsg::Action { action: json!({"type": "play", "cards": ["3H"]}) }, "action"),
            (ClientMsg::Query { id: 7, query: json!({"type": "hints"}) }, "query"),
            (
                ClientMsg::LlmExplain {
                    id: 8,
                    profile: profile.clone(),
                    game: "guandan".into(),
                    view: json!({}),
                    seat: 0,
                    question: "怎么打？".into(),
                    history: vec![LlmTurn::user("上一问"), LlmTurn::assistant("上一答")],
                    session: Some("match-1".into()),
                },
                "llmExplain",
            ),
            (ClientMsg::LlmListModels { id: 9, profile }, "llmListModels"),
            (ClientMsg::Chat { text: "你好".into() }, "chat"),
            (ClientMsg::Ping { t: 12.5 }, "ping"),
        ];
        for (msg, tag) in &cases {
            roundtrip(msg, tag);
        }
        // The exact shapes the web client sends.
        let m: ClientMsg = serde_json::from_str(r#"{"type":"setSeat","seat":2,"kind":{"type":"llm","profile":"c","fallback":"master"}}"#).unwrap();
        assert!(matches!(m, ClientMsg::SetSeat { seat: 2, kind: SeatKind::Llm { fallback: Level::Master, .. } }));
        let m: ClientMsg = serde_json::from_str(r#"{"type":"hello","name":"a","token":null,"version":1}"#).unwrap();
        assert!(matches!(m, ClientMsg::Hello { token: None, version: 1, .. }));
        assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"explode"}"#).is_err());
        assert!(serde_json::from_str::<ClientMsg>(r#"{"type":"takeSeat"}"#).is_err());
    }

    #[test]
    fn server_messages_roundtrip() {
        let replay = ReplayData {
            game: "zhengshangyou".into(),
            options: json!({"rounds": 1}),
            players: 3,
            seed: u64::MAX.to_string(),
            actions: vec![ReplayStep { seat: 2, action: json!({"type": "pass"}) }],
        };
        let update = GameUpdate {
            seq: 9,
            game: "zhengshangyou".into(),
            seat: Some(1),
            view: json!({"hand": []}),
            events: vec![json!({"type": "deal"})],
            to_act: vec![0, 2],
            outcome: Some(Outcome { scores: vec![1, -1, 0], ranking: vec![0, 2, 1], summary: "s".into() }),
            actor: Some(2),
            replay: Some(replay.clone()),
        };
        let cases = [
            (ServerMsg::Welcome { client: 3, token: "abc".into(), host: true, version: PROTOCOL_VERSION }, "welcome"),
            (ServerMsg::Room { room: room() }, "room"),
            (ServerMsg::Game(update), "game"),
            (ServerMsg::QueryResult { id: 1, result: Ok(json!([1, 2])) }, "queryResult"),
            (ServerMsg::QueryResult { id: 2, result: Err(RuleError::Illegal("no".into())) }, "queryResult"),
            (ServerMsg::QueryResult { id: 3, result: Err(RuleError::NotYourTurn) }, "queryResult"),
            (ServerMsg::Error { code: "seatEmpty".into(), message: "座位 2".into(), args: vec!["2".into()] }, "error"),
            (ServerMsg::Notice { code: "llmFallback".into(), message: "改用本地 AI".into(), args: vec!["2".into(), "超时".into()] }, "notice"),
            (ServerMsg::Chat { from: "a".into(), seat: Some(1), text: "b".into() }, "chat"),
            (ServerMsg::Pong { t: 0.25 }, "pong"),
        ];
        for (msg, tag) in &cases {
            roundtrip(msg, tag);
        }
        // Game updates are flattened into the tagged object (newtype variant).
        let v = roundtrip(&cases[2].0, "game");
        assert_eq!(v["seq"], 9);
        assert_eq!(v["toAct"], json!([0, 2]));
        assert_eq!(v["replay"]["seed"], "18446744073709551615", "u64 seed travels as a string");
        let v = roundtrip(&cases[1].0, "room");
        assert_eq!(v["room"]["seats"][1]["kind"], json!({"type": "bot", "level": "master"}));
        assert_eq!(v["room"]["game"]["nameZh"], "掼蛋");
        let back: RoomInfo = serde_json::from_value(v["room"].clone()).unwrap();
        assert_eq!(back, room());
        let back: ReplayData = serde_json::from_value(serde_json::to_value(&replay).unwrap()).unwrap();
        assert_eq!(back, replay);
    }

    #[test]
    fn error_helper_uses_the_generic_code() {
        let ServerMsg::Error { code, message, args } = ServerMsg::error("出错了") else { panic!() };
        assert_eq!((code.as_str(), message.as_str(), args.len()), ("other", "出错了", 0));
        let ServerMsg::Error { message, .. } = ServerMsg::error(String::from("x")) else { panic!() };
        assert_eq!(message, "x");
    }
}
