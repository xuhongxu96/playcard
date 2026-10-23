//! The [`Game`] trait every card game implements, and the type-erased
//! [`GamePlugin`] / [`GameSession`] forms the platform layers (rooms, network,
//! Tauri commands, WASM bindings) work with.
//!
//! Games are pure state machines: all randomness comes from the [`Rng`] the
//! caller passes in, so a seed plus the action log replays a match exactly.

use std::fmt::Debug;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

pub type Seat = u8;
pub type Rng = rand_chacha::ChaCha8Rng;

pub fn rng_from_seed(seed: u64) -> Rng {
    use rand::SeedableRng;
    Rng::seed_from_u64(seed)
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum RuleError {
    #[error("not your turn")]
    NotYourTurn,
    #[error("illegal action: {0}")]
    Illegal(String),
    #[error("bad input: {0}")]
    BadInput(String),
}

pub fn illegal(msg: impl Into<String>) -> RuleError {
    RuleError::Illegal(msg.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Easy,
    Normal,
    Hard,
    Master,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct GameMeta {
    pub id: String,
    pub name_zh: String,
    pub name_en: String,
    pub min_players: u8,
    pub max_players: u8,
    pub default_players: u8,
    /// Seat `i` and `i + players/2` are partners.
    pub teams: bool,
}

/// Final (or per-round) result: one score delta per seat plus a summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub scores: Vec<i64>,
    /// Seats in finishing order (best first).
    pub ranking: Vec<Seat>,
    pub summary: String,
}

/// What a language-model player needs to choose a move: a rules primer, a
/// textual description of the situation, and the numbered legal options.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmContext {
    pub rules: String,
    pub situation: String,
    pub options: Vec<LlmOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmOption {
    pub label: String,
    pub action: Value,
}

pub trait Bot<G: Game + ?Sized>: Send {
    fn decide(&mut self, view: &G::View, seat: Seat, rng: &mut Rng) -> G::Action;
}

pub trait Game: 'static {
    type Options: Clone + Default + Send + Sync + Serialize + DeserializeOwned;
    type State: Clone + Send + Serialize + DeserializeOwned;
    type View: Clone + Send + Serialize + DeserializeOwned;
    type Action: Clone + Send + PartialEq + Debug + Serialize + DeserializeOwned;
    type Event: Clone + Send + Serialize;

    fn meta() -> GameMeta;
    fn setup(opts: &Self::Options, players: usize, rng: &mut Rng) -> Result<Self::State, RuleError>;
    /// Seats whose input the game is waiting for (several during e.g. tribute).
    fn to_act(state: &Self::State) -> Vec<Seat>;
    /// What `viewer` may see. `None` is a spectator (no hidden information).
    fn view(state: &Self::State, viewer: Option<Seat>) -> Self::View;
    fn apply(
        state: &mut Self::State,
        seat: Seat,
        action: &Self::Action,
        rng: &mut Rng,
    ) -> Result<Vec<Self::Event>, RuleError>;
    /// `Some` once the whole match is over.
    fn outcome(state: &Self::State) -> Option<Outcome>;

    fn bot(level: Level) -> Box<dyn Bot<Self>>;

    /// Game-specific client helpers (hints, selection matching, ...), computed
    /// from the requesting player's own view so clients never need the state.
    fn query(_view: &Self::View, _query: &Value) -> Result<Value, RuleError> {
        Err(RuleError::BadInput("no queries supported".into()))
    }

    /// Every player's private cards, for after-the-fact replays only.
    fn hands(_state: &Self::State) -> Vec<Vec<crate::Card>> {
        Vec::new()
    }

    fn llm_context(view: &Self::View, seat: Seat) -> Option<LlmContext> {
        let _ = (view, seat);
        None
    }
}

// ---------------------------------------------------------------------------
// Type erasure
// ---------------------------------------------------------------------------

pub trait GameSession: Send {
    fn game_id(&self) -> String;
    fn to_act(&self) -> Vec<Seat>;
    fn view(&self, viewer: Option<Seat>) -> Value;
    fn apply(&mut self, seat: Seat, action: &Value, rng: &mut Rng) -> Result<Vec<Value>, RuleError>;
    fn outcome(&self) -> Option<Outcome>;
    fn snapshot(&self) -> Value;
    /// All private cards (replays only; never sent during a live match).
    fn hands(&self) -> Vec<Vec<crate::Card>>;
}

pub trait GamePlugin: Send + Sync {
    fn meta(&self) -> GameMeta;
    fn default_options(&self) -> Value;
    fn new_session(&self, options: &Value, players: usize, rng: &mut Rng)
        -> Result<Box<dyn GameSession>, RuleError>;
    fn restore(&self, snapshot: &Value) -> Result<Box<dyn GameSession>, RuleError>;
    fn bot_decide(&self, view: &Value, seat: Seat, level: Level, rng: &mut Rng) -> Result<Value, RuleError>;
    fn query(&self, view: &Value, query: &Value) -> Result<Value, RuleError>;
    fn llm_context(&self, view: &Value, seat: Seat) -> Result<Option<LlmContext>, RuleError>;
}

fn from_json<T: DeserializeOwned>(v: &Value) -> Result<T, RuleError> {
    T::deserialize(v).map_err(|e| RuleError::BadInput(e.to_string()))
}

fn to_json<T: Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("game types serialize infallibly")
}

pub struct Session<G: Game> {
    pub state: G::State,
}

impl<G: Game> GameSession for Session<G> {
    fn game_id(&self) -> String {
        G::meta().id
    }
    fn to_act(&self) -> Vec<Seat> {
        G::to_act(&self.state)
    }
    fn view(&self, viewer: Option<Seat>) -> Value {
        to_json(&G::view(&self.state, viewer))
    }
    fn apply(&mut self, seat: Seat, action: &Value, rng: &mut Rng) -> Result<Vec<Value>, RuleError> {
        let action: G::Action = from_json(action)?;
        let events = G::apply(&mut self.state, seat, &action, rng)?;
        Ok(events.iter().map(to_json).collect())
    }
    fn outcome(&self) -> Option<Outcome> {
        G::outcome(&self.state)
    }
    fn snapshot(&self) -> Value {
        to_json(&self.state)
    }
    fn hands(&self) -> Vec<Vec<crate::Card>> {
        G::hands(&self.state)
    }
}

pub struct Plugin<G: Game>(std::marker::PhantomData<fn() -> G>);

impl<G: Game> Default for Plugin<G> {
    fn default() -> Self {
        Plugin(std::marker::PhantomData)
    }
}

impl<G: Game> GamePlugin for Plugin<G> {
    fn meta(&self) -> GameMeta {
        G::meta()
    }
    fn default_options(&self) -> Value {
        to_json(&G::Options::default())
    }
    fn new_session(
        &self,
        options: &Value,
        players: usize,
        rng: &mut Rng,
    ) -> Result<Box<dyn GameSession>, RuleError> {
        let opts: G::Options = if options.is_null() { G::Options::default() } else { from_json(options)? };
        Ok(Box::new(Session::<G> { state: G::setup(&opts, players, rng)? }))
    }
    fn restore(&self, snapshot: &Value) -> Result<Box<dyn GameSession>, RuleError> {
        Ok(Box::new(Session::<G> { state: from_json(snapshot)? }))
    }
    fn bot_decide(&self, view: &Value, seat: Seat, level: Level, rng: &mut Rng) -> Result<Value, RuleError> {
        let view: G::View = from_json(view)?;
        Ok(to_json(&G::bot(level).decide(&view, seat, rng)))
    }
    fn query(&self, view: &Value, query: &Value) -> Result<Value, RuleError> {
        G::query(&from_json(view)?, query)
    }
    fn llm_context(&self, view: &Value, seat: Seat) -> Result<Option<LlmContext>, RuleError> {
        Ok(G::llm_context(&from_json(view)?, seat))
    }
}
