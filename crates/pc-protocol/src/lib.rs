//! Wire protocol: JSON messages exchanged over WebSocket (or an in-process
//! channel for the local player). The host is authoritative and only ever
//! sends each client the view of its own seat.

use pc_core::{GameMeta, Level, Outcome, RuleError, Seat};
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
}

#[derive(Clone, Debug, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClientMsg {
    /// First message. `token` resumes an earlier session after a disconnect.
    Hello { name: String, token: Option<String>, version: u32 },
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
    /// `code` is stable for translation (with `args`); `message` is a Chinese fallback.
    Error { code: String, message: String, args: Vec<String> },
    Chat { from: String, text: String },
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
