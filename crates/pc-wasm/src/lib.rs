//! Browser bindings. All values cross the boundary as JSON strings so the
//! TypeScript side can use the ts-rs generated types directly.
//!
//! The web client runs [`LocalRoom`] inside a Web Worker for single-player
//! games, and uses [`query`] for hints when joined to a remote host.

use pc_core::{rng_from_seed, Level, Seat};
use pc_protocol::{ClientId, ClientMsg};
use pc_room::{BotJob, Input, Output, Room};
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

fn js_err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

#[wasm_bindgen]
pub fn catalog() -> String {
    serde_json::to_string(&pc_games::catalog()).unwrap()
}

#[wasm_bindgen]
pub fn default_options(game: &str) -> Result<String, JsError> {
    let p = pc_games::plugin(game).ok_or_else(|| js_err("unknown game"))?;
    Ok(p.default_options().to_string())
}

/// Client helper query (hints, selection matching …) against a view.
#[wasm_bindgen]
pub fn query(game: &str, view: &str, query: &str) -> Result<String, JsError> {
    let p = pc_games::plugin(game).ok_or_else(|| js_err("unknown game"))?;
    let view: Value = serde_json::from_str(view).map_err(js_err)?;
    let query: Value = serde_json::from_str(query).map_err(js_err)?;
    Ok(p.query(&view, &query).map_err(js_err)?.to_string())
}

/// Local bot decision for a bot job (JSON `BotJob`).
#[wasm_bindgen]
pub fn run_bot(job: &str) -> Result<String, JsError> {
    let job: BotJob = serde_json::from_str(job).map_err(js_err)?;
    Ok(pc_room::run_local_bot(&job, job.job.wrapping_mul(0x9e37_79b9)).to_string())
}

/// Ask a language model to decide a bot job; resolves to
/// `{"action": ..., "summary": "..."}` (summary may be null).
#[wasm_bindgen]
pub async fn llm_decide(profile: String, job: String) -> Result<String, JsError> {
    let profile: pc_llm::LlmProfile = serde_json::from_str(&profile).map_err(js_err)?;
    let job: BotJob = serde_json::from_str(&job).map_err(js_err)?;
    let plugin = pc_games::plugin(&job.game).ok_or_else(|| js_err("unknown game"))?;
    let Some(ctx) = plugin.llm_context(&job.view, job.seat).map_err(js_err)? else {
        // A "ready for the next hand" phase has no model decision to make.
        let action = pc_room::run_local_bot(&job, job.job.wrapping_mul(0x9e37_79b9));
        return Ok(json!({"action": action, "summary": null}).to_string());
    };
    let (action, choice) = pc_llm::decide_with_memory(&profile, &ctx, &job.memory, Some(&job.session))
        .await
        .map_err(js_err)?;
    let summary = pc_llm::decision_summary(&ctx, &choice);
    Ok(json!({"action": action, "summary": summary}).to_string())
}

/// Ask a language model to explain the current situation for `seat`.
#[wasm_bindgen]
pub async fn llm_explain(
    profile: String,
    game: String,
    view: String,
    seat: u8,
    question: String,
    history: String,
    session: Option<String>,
) -> Result<String, JsError> {
    let profile: pc_llm::LlmProfile = serde_json::from_str(&profile).map_err(js_err)?;
    let plugin = pc_games::plugin(&game).ok_or_else(|| js_err("unknown game"))?;
    let view: Value = serde_json::from_str(&view).map_err(js_err)?;
    let history: Vec<pc_llm::LlmTurn> = serde_json::from_str(&history).map_err(js_err)?;
    let ctx = plugin.llm_context(&view, seat).map_err(js_err)?.ok_or_else(|| js_err("现在无需决策"))?;
    pc_llm::explain_with_history(&profile, &ctx, &question, &history, session.as_deref())
        .await
        .map_err(js_err)
}

#[wasm_bindgen]
pub fn llm_presets() -> String {
    serde_json::to_string(&pc_llm::presets()).unwrap()
}

#[wasm_bindgen]
pub async fn llm_list_models(profile: String) -> Result<String, JsError> {
    let profile: pc_llm::LlmProfile = serde_json::from_str(&profile).map_err(js_err)?;
    let models = pc_llm::list_models(&profile).await.map_err(js_err)?;
    Ok(serde_json::to_string(&models).unwrap())
}

#[wasm_bindgen]
pub struct LocalRoom {
    room: Room,
}

fn outputs(out: Vec<Output>) -> String {
    let v: Vec<Value> = out
        .into_iter()
        .map(|o| match o {
            Output::Send(client, msg) => json!({"type": "send", "client": client, "msg": msg}),
            Output::RunBot(job) => json!({"type": "bot", "job": job}),
        })
        .collect();
    serde_json::to_string(&v).unwrap()
}

#[wasm_bindgen]
impl LocalRoom {
    #[wasm_bindgen(constructor)]
    pub fn new(name: &str, host_token: &str, seed: f64) -> LocalRoom {
        LocalRoom { room: Room::new(name, host_token, seed as u64) }
    }

    pub fn connect(&mut self, client: f64) -> String {
        outputs(self.room.handle(Input::Connected(client as ClientId)))
    }

    pub fn disconnect(&mut self, client: f64) -> String {
        outputs(self.room.handle(Input::Disconnected(client as ClientId)))
    }

    pub fn message(&mut self, client: f64, msg: &str) -> Result<String, JsError> {
        let msg: ClientMsg = serde_json::from_str(msg).map_err(js_err)?;
        Ok(outputs(self.room.handle(Input::Message(client as ClientId, msg))))
    }

    pub fn bot_done(&mut self, job: f64, seat: u8, action: &str, summary: Option<String>) -> Result<String, JsError> {
        let action: Value = serde_json::from_str(action).map_err(js_err)?;
        let summary = summary.filter(|s| !s.is_empty());
        Ok(outputs(self.room.handle(Input::BotDone { job: job as u64, seat: seat as Seat, action, summary })))
    }
}

/// Smoke test helper: does a bot produce a legal first move?
#[wasm_bindgen]
pub fn self_test(game: &str) -> Result<String, JsError> {
    let p = pc_games::plugin(game).ok_or_else(|| js_err("unknown game"))?;
    let mut rng = rng_from_seed(1);
    let players = p.meta().default_players as usize;
    let mut s = p.new_session(&Value::Null, players, &mut rng).map_err(js_err)?;
    let seat = s.to_act()[0];
    let a = p.bot_decide(&s.view(Some(seat)), seat, Level::Normal, &mut rng).map_err(js_err)?;
    s.apply(seat, &a, &mut rng).map_err(js_err)?;
    Ok(a.to_string())
}

/// What a local bot of `level` would play from `view` (for post-game review).
#[wasm_bindgen]
pub fn bot_suggest(game: &str, view: &str, seat: u8, level: &str) -> Result<String, JsError> {
    let p = pc_games::plugin(game).ok_or_else(|| js_err("unknown game"))?;
    let view: Value = serde_json::from_str(view).map_err(js_err)?;
    let level: Level = serde_json::from_value(Value::String(level.into())).map_err(js_err)?;
    let mut rng = rng_from_seed(0x5eed);
    Ok(p.bot_decide(&view, seat, level, &mut rng).map_err(js_err)?.to_string())
}

#[wasm_bindgen]
pub struct Replayer {
    inner: pc_room::replay::Replayer,
}

#[wasm_bindgen]
impl Replayer {
    #[wasm_bindgen(constructor)]
    pub fn new(data: &str) -> Result<Replayer, JsError> {
        let data: pc_protocol::ReplayData = serde_json::from_str(data).map_err(js_err)?;
        Ok(Replayer { inner: pc_room::replay::Replayer::new(data).map_err(js_err)? })
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }

    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Recorded actions that could not be replayed under the current engine.
    pub fn dropped(&self) -> usize {
        self.inner.dropped()
    }

    /// Step indices where a new deal / hand starts (JSON array).
    pub fn markers(&self) -> String {
        serde_json::to_string(self.inner.markers()).unwrap()
    }

    /// Frame after `pos` actions, seen by `viewer` (−1 = spectator).
    pub fn frame(&mut self, pos: usize, viewer: i32) -> Result<String, JsError> {
        self.inner.seek(pos).map_err(js_err)?;
        let viewer = (viewer >= 0).then_some(viewer as u8);
        Ok(self.inner.frame(viewer).to_string())
    }
}
