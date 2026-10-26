//! The authoritative room as a sans-IO state machine.
//!
//! Drivers (tokio on native hosts, a Web Worker in the browser, a plain loop
//! in tests) feed [`Input`]s and carry out the returned [`Output`]s: sending
//! messages to connections and running bot jobs (which may be slow or remote,
//! e.g. language models) whose results come back as [`Input::BotDone`].

use std::collections::{BTreeMap, HashMap};

pub mod replay;

use pc_core::{rng_from_seed, GamePlugin, GameSession, Level, Rng, Seat};
use pc_protocol::{
    ClientId, ClientInfo, ClientMsg, GameUpdate, ReplayData, ReplayStep, RoomInfo, SeatInfo, SeatKind, ServerMsg,
    PROTOCOL_VERSION,
};
use rand::Rng as _;
use serde_json::Value;

#[derive(Debug)]
pub enum Input {
    Connected(ClientId),
    Disconnected(ClientId),
    Message(ClientId, ClientMsg),
    BotDone {
        job: u64,
        seat: Seat,
        action: Value,
        /// Human-readable choice + reason from an LLM, kept as short memory.
        summary: Option<String>,
    },
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct BotJob {
    pub job: u64,
    pub seat: Seat,
    pub game: String,
    pub view: Value,
    /// `Bot` or `Llm`; a disconnected human is played as `Bot { Normal }`.
    pub kind: SeatKind,
    /// Extra wait before acting, so clients can finish an animation
    /// (e.g. 掼蛋 进贡/还贡) before play continues.
    #[serde(default)]
    pub pause_ms: u32,
    /// Match-scoped routing/caching key for this seat's LLM conversation.
    #[serde(default)]
    pub session: String,
    /// The seat's own last few LLM decisions (label + one-line reason).
    #[serde(default)]
    pub memory: Vec<String>,
}

// Outputs are consumed immediately; boxing would only add allocations.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Output {
    Send(ClientId, ServerMsg),
    RunBot(BotJob),
}

/// An error for a client: a stable `code` (+ `args`) the UI can translate,
/// and a Chinese fallback message.
#[derive(Debug)]
pub struct RoomError {
    pub code: &'static str,
    pub message: String,
    pub args: Vec<String>,
}

impl RoomError {
    fn new(code: &'static str, message: &str) -> RoomError {
        RoomError { code, message: message.into(), args: vec![] }
    }
    fn with<const N: usize>(code: &'static str, message: String, args: [String; N]) -> RoomError {
        RoomError { code, message, args: args.into() }
    }
    fn rule(e: pc_core::RuleError) -> RoomError {
        let m = e.to_string();
        RoomError { code: "rule", message: m.clone(), args: vec![m] }
    }
}

struct Client {
    name: String,
    avatar: String,
    token: String,
    connected: bool,
    greeted: bool,
}

pub struct Room {
    name: String,
    host_token: String,
    host: Option<ClientId>,
    game: &'static dyn GamePlugin,
    options: Value,
    seats: Vec<SeatInfo>,
    clients: BTreeMap<ClientId, Client>,
    session: Option<Box<dyn GameSession>>,
    rng: Rng,
    /// The current match: its own RNG (seeded) and action log, so it can be replayed.
    match_rng: Rng,
    record: Option<ReplayData>,
    seq: u64,
    next_job: u64,
    pending: HashMap<Seat, u64>,
    /// The seat each client has held during the current match: switching
    /// seats mid-match would show a player several hands.
    held: HashMap<ClientId, Seat>,
    /// Pause for the next bot jobs (set by events that clients animate).
    pause_ms: u32,
    /// Identifies the current match for LLM routing/caching.
    match_session: String,
    /// Short per-seat memory of recent LLM decisions.
    llm_memory: HashMap<Seat, Vec<String>>,
    out: Vec<Output>,
}

/// How long clients take to animate a 进贡/还贡 exchange.
const TRIBUTE_ANIMATION_MS: u32 = 2200;

/// How many of a seat's own decisions are fed back into the next prompt.
const LLM_MEMORY: usize = 2;

fn bot_seat(level: Level) -> SeatInfo {
    SeatInfo { kind: SeatKind::Bot { level }, occupant: None, name: String::new(), connected: true }
}

fn token(rng: &mut Rng) -> String {
    format!("{:016x}{:016x}", rng.gen::<u64>(), rng.gen::<u64>())
}

impl Room {
    /// A room whose host is whichever client says `Hello` with `host_token`.
    pub fn new(name: impl Into<String>, host_token: impl Into<String>, seed: u64) -> Room {
        let game = pc_games::plugin("guandan").expect("registry has guandan");
        let mut room = Room {
            name: name.into(),
            host_token: host_token.into(),
            host: None,
            game,
            options: game.default_options(),
            seats: Vec::new(),
            clients: BTreeMap::new(),
            session: None,
            rng: rng_from_seed(seed),
            match_rng: rng_from_seed(0),
            record: None,
            seq: 0,
            next_job: 1,
            pending: HashMap::new(),
            held: HashMap::new(),
            pause_ms: 0,
            match_session: String::new(),
            llm_memory: HashMap::new(),
            out: Vec::new(),
        };
        room.resize_seats(game.meta().default_players as usize);
        room
    }

    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::Connected(c) => {
                self.clients.insert(c, Client { name: String::new(), avatar: String::new(), token: String::new(), connected: true, greeted: false });
            }
            Input::Disconnected(c) => self.disconnect(c),
            Input::Message(c, msg) => {
                if let Err(e) = self.message(c, msg) {
                    self.send(c, ServerMsg::Error { code: e.code.into(), message: e.message, args: e.args });
                }
            }
            Input::BotDone { job, seat, action, summary } => self.bot_done(job, seat, action, summary),
        }
        self.schedule_bots();
        std::mem::take(&mut self.out)
    }

    pub fn started(&self) -> bool {
        self.session.is_some()
    }

    pub fn info(&self) -> RoomInfo {
        RoomInfo {
            name: self.name.clone(),
            game: self.game.meta(),
            options: self.options.clone(),
            seats: self.seats.clone(),
            started: self.started(),
            host: self.host.unwrap_or(0),
            clients: self
                .clients
                .iter()
                .filter(|(_, c)| c.greeted)
                .map(|(&id, c)| ClientInfo { id, name: c.name.clone(), connected: c.connected, avatar: c.avatar.clone() })
                .collect(),
        }
    }

    // -- internals ---------------------------------------------------------

    fn send(&mut self, c: ClientId, msg: ServerMsg) {
        if self.clients.get(&c).is_some_and(|cl| cl.connected) {
            self.out.push(Output::Send(c, msg));
        }
    }

    fn broadcast_room(&mut self) {
        let room = self.info();
        let ids: Vec<ClientId> = self.clients.iter().filter(|(_, c)| c.greeted).map(|(&id, _)| id).collect();
        for id in ids {
            self.send(id, ServerMsg::Room { room: room.clone() });
        }
    }

    /// Tell everyone about a non-fatal problem (for example an LLM seat that
    /// had to fall back to a local bot), so the table can show a warning.
    fn broadcast_notice(&mut self, code: &str, message: String, args: Vec<String>) {
        let msg = ServerMsg::Notice { code: code.into(), message, args };
        let ids: Vec<ClientId> = self.clients.iter().filter(|(_, c)| c.greeted).map(|(&id, _)| id).collect();
        for id in ids {
            self.send(id, msg.clone());
        }
    }

    fn seat_of(&self, c: ClientId) -> Option<Seat> {
        self.seats.iter().position(|s| s.occupant == Some(c)).map(|i| i as Seat)
    }

    fn update_for(&self, c: ClientId, events: &[Value], actor: Option<Seat>) -> Option<ServerMsg> {
        let session = self.session.as_ref()?;
        let seat = self.seat_of(c);
        Some(ServerMsg::Game(GameUpdate {
            seq: self.seq,
            game: self.game.meta().id,
            seat,
            view: session.view(seat),
            events: events.to_vec(),
            to_act: session.to_act(),
            outcome: session.outcome(),
            actor,
            replay: session.outcome().and_then(|_| self.record.clone()),
        }))
    }

    fn broadcast_game(&mut self, events: &[Value], actor: Option<Seat>) {
        let ids: Vec<ClientId> = self.clients.iter().filter(|(_, c)| c.greeted).map(|(&id, _)| id).collect();
        for id in ids {
            if let Some(msg) = self.update_for(id, events, actor) {
                self.send(id, msg);
            }
        }
    }

    fn is_host(&self, c: ClientId) -> bool {
        self.host == Some(c)
    }

    fn require_host(&self, c: ClientId) -> Result<(), RoomError> {
        if self.is_host(c) {
            Ok(())
        } else {
            Err(RoomError::new("notHost", "只有房主可以这样做"))
        }
    }

    fn resize_seats(&mut self, n: usize) {
        let host_seated = self.host.is_some_and(|h| self.seat_of(h).is_some());
        self.seats.truncate(n);
        while self.seats.len() < n {
            self.seats.push(bot_seat(Level::Normal));
        }
        if let Some(h) = self.host.filter(|_| host_seated) {
            // Re-seat a host whose seat was cut off (a spectating host stays a
            // spectator), and never evict another player to do it.
            let free = self.seats.iter().position(|s| s.occupant.is_none());
            if let (None, Some(i)) = (self.seat_of(h), free) {
                self.seats[i] = SeatInfo { kind: SeatKind::Human, occupant: Some(h), name: self.name_of(h), connected: true };
            }
        }
    }

    fn name_of(&self, c: ClientId) -> String {
        self.clients.get(&c).map(|c| c.name.clone()).unwrap_or_default()
    }

    fn disconnect(&mut self, c: ClientId) {
        let Some(client) = self.clients.get_mut(&c) else { return };
        client.connected = false;
        for s in &mut self.seats {
            if s.occupant == Some(c) {
                s.connected = false;
            }
        }
        if !self.started() {
            // Free lobby seats right away; mid-match the seat is held for a reconnect.
            for s in &mut self.seats {
                if s.occupant == Some(c) {
                    s.occupant = None;
                    s.name.clear();
                }
            }
        }
        self.broadcast_room();
    }

    fn message(&mut self, c: ClientId, msg: ClientMsg) -> Result<(), RoomError> {
        if !matches!(msg, ClientMsg::Hello { .. }) && !self.clients.get(&c).is_some_and(|cl| cl.greeted) {
            return Err(RoomError::new("helloFirst", "请先发送 hello"));
        }
        match msg {
            ClientMsg::Hello { name, token: tok, version, avatar } => self.hello(c, name, tok, version, avatar)?,
            ClientMsg::TakeSeat { seat } => {
                let s = self.seats.get(seat as usize).ok_or(RoomError::new("noSuchSeat", "没有这个座位"))?;
                if s.kind != SeatKind::Human {
                    return Err(RoomError::new("notHumanSeat", "该座位不是玩家座位"));
                }
                if s.occupant.is_some_and(|o| o != c) {
                    return Err(RoomError::new("seatTaken", "座位已被占用"));
                }
                if self.started() {
                    if self.held.get(&c).is_some_and(|&h| h != seat) {
                        return Err(RoomError::new("matchInProgress", "对局进行中不能换座位"));
                    }
                    self.held.insert(c, seat);
                }
                let name = self.name_of(c);
                for s in &mut self.seats {
                    if s.occupant == Some(c) {
                        s.occupant = None;
                        s.name.clear();
                    }
                }
                self.seats[seat as usize] = SeatInfo { kind: SeatKind::Human, occupant: Some(c), name, connected: true };
                self.broadcast_room();
                if self.started() {
                    if let Some(msg) = self.update_for(c, &[], None) {
                        self.send(c, msg);
                    }
                }
            }
            ClientMsg::LeaveSeat => {
                for s in &mut self.seats {
                    if s.occupant == Some(c) {
                        s.occupant = None;
                        s.name.clear();
                    }
                }
                self.broadcast_room();
            }
            ClientMsg::Configure { game, options, players } => {
                self.require_host(c)?;
                if self.started() {
                    return Err(RoomError::new("matchInProgress", "对局进行中"));
                }
                let plugin = pc_games::plugin(&game).ok_or(RoomError::new("unknownGame", "未知游戏"))?;
                let meta = plugin.meta();
                if players < meta.min_players || players > meta.max_players {
                    return Err(RoomError::with("playerCount", format!("{} 需要 {}–{} 人", meta.name_zh, meta.min_players, meta.max_players), [meta.id.clone(), meta.min_players.to_string(), meta.max_players.to_string()]));
                }
                // Validate everything before touching the room, so a rejected
                // request leaves the previous configuration intact.
                let options = if !options.is_null() {
                    // Validate by creating (and discarding) a session.
                    let mut probe = rng_from_seed(0);
                    plugin.new_session(&options, players as usize, &mut probe).map_err(RoomError::rule)?;
                    options
                } else if meta.id != self.game.meta().id {
                    plugin.default_options()
                } else {
                    self.options.clone()
                };
                self.game = plugin;
                self.options = options;
                self.resize_seats(players as usize);
                self.broadcast_room();
            }
            ClientMsg::SetSeat { seat, kind } => {
                self.require_host(c)?;
                let s = self.seats.get_mut(seat as usize).ok_or(RoomError::new("noSuchSeat", "没有这个座位"))?;
                if kind != SeatKind::Human {
                    s.occupant = None;
                    s.name.clear();
                    s.connected = true;
                }
                s.kind = kind;
                // A different model/profile should not inherit the old seat's memory.
                self.llm_memory.remove(&seat);
                self.pending.remove(&seat);
                self.broadcast_room();
            }
            ClientMsg::Start => {
                self.require_host(c)?;
                if let Some(i) = self.seats.iter().position(|s| s.kind == SeatKind::Human && s.occupant.is_none()) {
                    return Err(RoomError::with("seatEmpty", format!("座位 {} 还没有玩家（可设为 AI）", i + 1), [(i + 1).to_string()]));
                }
                let seed: u64 = self.rng.gen();
                self.match_rng = rng_from_seed(seed);
                self.match_session = format!("{}:{seed:016x}", self.game.meta().id);
                self.llm_memory.clear();
                let session = self
                    .game
                    .new_session(&self.options, self.seats.len(), &mut self.match_rng)
                    .map_err(RoomError::rule)?;
                self.record = Some(ReplayData {
                    game: self.game.meta().id,
                    options: self.options.clone(),
                    players: self.seats.len() as u8,
                    seed: seed.to_string(),
                    actions: Vec::new(),
                });
                self.session = Some(session);
                self.pending.clear();
                self.held = self.seats.iter().enumerate().filter_map(|(i, s)| Some((s.occupant?, i as Seat))).collect();
                self.seq += 1;
                self.broadcast_room();
                self.broadcast_game(&[], None);
            }
            ClientMsg::Stop => {
                self.require_host(c)?;
                self.session = None;
                self.match_session.clear();
                self.llm_memory.clear();
                self.pending.clear();
                self.held.clear();
                for s in &mut self.seats {
                    if s.occupant.is_some_and(|o| !self.clients.get(&o).is_some_and(|cl| cl.connected)) {
                        s.occupant = None;
                        s.name.clear();
                    }
                }
                self.broadcast_room();
            }
            ClientMsg::Action { action } => {
                let seat = self.seat_of(c).ok_or(RoomError::new("notSeated", "你还没有入座"))?;
                self.apply(seat, &action).map_err(RoomError::rule)?;
            }
            ClientMsg::Query { id, query } => {
                let session = self.session.as_ref().ok_or(RoomError::new("notStarted", "对局未开始"))?;
                let view = session.view(self.seat_of(c));
                let result = self.game.query(&view, &query);
                self.send(c, ServerMsg::QueryResult { id, result });
            }
            ClientMsg::LlmExplain { .. } | ClientMsg::LlmListModels { .. } => {
                return Err(RoomError::new("other", "大模型请求需要由局域网主机处理"));
            }
            ClientMsg::Chat { text } => {
                let from = self.name_of(c);
                let seat = self.seat_of(c);
                let text: String = text.chars().take(300).collect();
                let ids: Vec<ClientId> = self.clients.iter().filter(|(_, c)| c.greeted).map(|(&id, _)| id).collect();
                for id in ids {
                    self.send(id, ServerMsg::Chat { from: from.clone(), seat, text: text.clone() });
                }
            }
            ClientMsg::Ping { t } => self.send(c, ServerMsg::Pong { t }),
        }
        Ok(())
    }

    fn hello(&mut self, c: ClientId, name: String, tok: Option<String>, version: u32, avatar: String) -> Result<(), RoomError> {
        if version != PROTOCOL_VERSION {
            return Err(RoomError::with("versionMismatch", format!("协议版本不匹配（主机 {PROTOCOL_VERSION}，客户端 {version}）"), [PROTOCOL_VERSION.to_string(), version.to_string()]));
        }
        let name: String = name.trim().chars().take(24).collect();
        let name = if name.is_empty() { format!("玩家{c}") } else { name };
        // Resume: move an earlier identity with this token onto the new connection.
        // Only greeted identities have a token; a connection that has not said
        // hello yet (token "") must not be matched by an empty token.
        let resumed = tok.as_ref().filter(|t| !t.is_empty()).and_then(|t| {
            self.clients.iter().find(|(&id, cl)| id != c && cl.greeted && &cl.token == t).map(|(&id, _)| id)
        });
        let is_host_token = tok.as_deref() == Some(self.host_token.as_str());
        let token = match (&resumed, &tok) {
            (Some(_), Some(t)) => t.clone(),
            _ if is_host_token => self.host_token.clone(),
            _ => token(&mut self.rng),
        };
        if let Some(old) = resumed {
            self.clients.remove(&old);
            // A connection that already sat somewhere under another identity
            // gives that seat up: one connection must never hold two seats
            // (the second would wait for an action that can never come).
            if self.seats.iter().any(|s| s.occupant == Some(old)) {
                for s in &mut self.seats {
                    if s.occupant == Some(c) {
                        s.occupant = None;
                        s.name.clear();
                    }
                }
            }
            for s in &mut self.seats {
                if s.occupant == Some(old) {
                    s.occupant = Some(c);
                    s.connected = true;
                }
            }
            if self.host == Some(old) {
                self.host = Some(c);
            }
            if let Some(seat) = self.held.remove(&old) {
                self.held.insert(c, seat);
            }
        }
        if is_host_token {
            self.host = Some(c);
        }
        let client = self.clients.entry(c).or_insert(Client {
            name: String::new(),
            avatar: String::new(),
            token: String::new(),
            connected: true,
            greeted: false,
        });
        client.name = name.clone();
        // An emoji or two at most.
        client.avatar = avatar.trim().chars().take(4).collect();
        client.token = token.clone();
        client.greeted = true;
        client.connected = true;
        for s in &mut self.seats {
            if s.occupant == Some(c) {
                s.name = name.clone();
            }
        }
        if self.is_host(c) && self.seat_of(c).is_none() && !self.started() {
            if let Some(i) = self.seats.iter().position(|s| s.occupant.is_none()) {
                self.seats[i] = SeatInfo { kind: SeatKind::Human, occupant: Some(c), name, connected: true };
            }
        }
        let host = self.is_host(c);
        self.send(c, ServerMsg::Welcome { client: c, token, host, version: PROTOCOL_VERSION });
        self.broadcast_room();
        if let Some(msg) = self.update_for(c, &[], None) {
            self.send(c, msg);
        }
        Ok(())
    }

    fn apply(&mut self, seat: Seat, action: &Value) -> Result<(), pc_core::RuleError> {
        let session = self.session.as_mut().ok_or(pc_core::RuleError::NotYourTurn)?;
        let events = session.apply(seat, action, &mut self.match_rng)?;
        if let Some(r) = &mut self.record {
            r.actions.push(ReplayStep { seat, action: action.clone() });
        }
        self.seq += 1;
        self.pending.remove(&seat);
        if events.iter().any(|e| matches!(e["type"].as_str(), Some("tributes" | "returns" | "antiTribute"))) {
            self.pause_ms = TRIBUTE_ANIMATION_MS;
        }
        self.broadcast_game(&events, Some(seat));
        Ok(())
    }

    fn automated(&self, seat: Seat) -> Option<SeatKind> {
        let s = &self.seats[seat as usize];
        match &s.kind {
            SeatKind::Human => {
                let present = s.occupant.is_some_and(|o| self.clients.get(&o).is_some_and(|c| c.connected));
                (!present).then_some(SeatKind::Bot { level: Level::Normal })
            }
            k => Some(k.clone()),
        }
    }

    fn schedule_bots(&mut self) {
        let Some(session) = &self.session else { return };
        if session.outcome().is_some() {
            return;
        }
        // The pause applies to the jobs scheduled right after the event.
        let had_pause = self.pause_ms > 0;
        for seat in session.to_act() {
            if self.pending.contains_key(&seat) {
                continue;
            }
            let Some(kind) = self.automated(seat) else { continue };
            let job = self.next_job;
            self.next_job += 1;
            self.pending.insert(seat, job);
            self.out.push(Output::RunBot(BotJob {
                job,
                seat,
                game: self.game.meta().id,
                view: session.view(Some(seat)),
                kind,
                pause_ms: self.pause_ms,
                session: format!("{}:{seat}", self.match_session),
                memory: self.llm_memory.get(&seat).cloned().unwrap_or_default(),
            }));
        }
        if had_pause {
            self.pause_ms = 0;
        }
    }

    fn bot_done(&mut self, job: u64, seat: Seat, action: Value, summary: Option<String>) {
        if self.pending.get(&seat) != Some(&job) {
            return; // stale (seat reconfigured or match restarted)
        }
        self.pending.remove(&seat);
        if !self.session.as_ref().is_some_and(|s| s.to_act().contains(&seat)) {
            return;
        }
        let llm = matches!(self.seats.get(seat as usize).map(|s| &s.kind), Some(SeatKind::Llm { .. }));
        if let Err(e) = self.apply(seat, &action) {
            // Misbehaving bot (e.g. a language model): fall back to a local one.
            if llm {
                let reason: String = e.to_string().chars().take(160).collect();
                self.broadcast_notice(
                    "llmFallback",
                    format!("座位 {} 的大模型返回了无效动作，已改用本地 AI 出牌：{reason}", seat + 1),
                    vec![(seat + 1).to_string(), reason],
                );
            }
            let Some(view) = self.session.as_ref().map(|s| s.view(Some(seat))) else { return };
            if let Ok(a) = self.game.bot_decide(&view, seat, Level::Normal, &mut self.rng) {
                let _ = self.apply(seat, &a);
            }
        } else if llm {
            if let Some(summary) = summary {
                let entries = self.llm_memory.entry(seat).or_default();
                entries.push(summary);
                if entries.len() > LLM_MEMORY {
                    entries.remove(0);
                }
            }
        }
    }
}

/// Run a bot job locally (used by drivers for `SeatKind::Bot`).
pub fn run_local_bot(job: &BotJob, seed: u64) -> Value {
    let plugin = pc_games::plugin(&job.game).expect("job for a registered game");
    let level = match &job.kind {
        SeatKind::Bot { level } => *level,
        SeatKind::Llm { fallback, .. } => *fallback,
        SeatKind::Human => Level::Normal,
    };
    let mut rng = rng_from_seed(seed);
    plugin.bot_decide(&job.view, job.seat, level, &mut rng).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Drive the room synchronously: deliver outputs, run bots inline (or,
    /// in `manual` mode, queue the jobs so a test decides when they finish).
    /// Every game update is checked for leaked private information.
    struct Harness {
        room: Room,
        inbox: Vec<(ClientId, ServerMsg)>,
        manual: bool,
        jobs: Vec<BotJob>,
    }

    /// What a client may legitimately see: exactly its own seat's view, with
    /// no other seat's hand / hole cards / face-down 还贡.
    fn assert_private(room: &Room, c: ClientId, u: &GameUpdate) {
        let session = room.session.as_ref().expect("game updates are only sent during a match");
        let seat = room.seat_of(c);
        assert_eq!(u.seat, seat, "update for client {c} names its own seat");
        assert_eq!(u.view, session.view(seat), "client {c} gets exactly its seat's view");
        assert_eq!(u.view["me"], json!(seat));
        let hands = session.hands();
        let is_me = |v: &Value| seat.is_some() && *v == json!(seat);
        if u.game == "texas-holdem" {
            let showdown = u.view["phase"]["type"] != "betting";
            for (i, p) in u.view["players"].as_array().unwrap().iter().enumerate() {
                if Some(i as Seat) == seat {
                    assert_eq!(p["hole"], json!(hands[i]), "own hole cards");
                } else if !p["hole"].as_array().unwrap().is_empty() {
                    let shown = !u.view["lastResult"]["shown"][i].is_null();
                    assert!(showdown && shown, "client {c} (seat {seat:?}) sees seat {i}'s hole cards");
                }
            }
        } else {
            let mine = seat.map(|s| json!(hands[s as usize])).unwrap_or(json!([]));
            assert_eq!(u.view["hand"], mine, "client {c} sees only its own hand");
        }
        if u.game == "guandan" {
            let choosing = u.view["phase"]["type"] == "tribute";
            for l in u.view["tribute"].as_array().unwrap() {
                if !l["returned"].is_null() {
                    assert!(is_me(&l["giver"]) || is_me(&l["receiver"]), "client {c} sees someone else's 还贡: {l}");
                }
                if choosing && !l["card"].is_null() {
                    assert!(is_me(&l["giver"]), "client {c} sees an undecided tribute: {l}");
                }
            }
            if seat.is_none() {
                assert_eq!(u.view["tributeOptions"], json!([]));
            }
        }
        for e in &u.events {
            if e["type"] == "returns" {
                for l in e["links"].as_array().unwrap() {
                    assert!(l["returned"].is_null(), "returns event reveals a 还贡 to everyone: {e}");
                }
            }
        }
    }

    impl Harness {
        fn new(seed: u64) -> Harness {
            Harness { room: Room::new("t", "host", seed), inbox: vec![], manual: false, jobs: vec![] }
        }
        fn manual(seed: u64) -> Harness {
            Harness { manual: true, ..Harness::new(seed) }
        }
        fn feed(&mut self, input: Input) {
            let mut queue = vec![input];
            while let Some(i) = queue.pop() {
                for o in self.room.handle(i) {
                    match o {
                        Output::Send(c, m) => {
                            if let ServerMsg::Game(u) = &m {
                                assert_private(&self.room, c, u);
                            }
                            self.inbox.push((c, m))
                        }
                        Output::RunBot(job) if self.manual => self.jobs.push(job),
                        Output::RunBot(job) => {
                            let action = run_local_bot(&job, job.job);
                            queue.push(Input::BotDone { job: job.job, seat: job.seat, action, summary: None });
                        }
                    }
                }
            }
        }
        fn msg(&mut self, c: ClientId, m: ClientMsg) {
            self.feed(Input::Message(c, m));
        }
        fn hello(&mut self, c: ClientId, name: &str, token: Option<&str>) {
            self.feed(Input::Connected(c));
            self.feed(Input::Message(
                c,
                ClientMsg::Hello { name: name.into(), token: token.map(Into::into), version: PROTOCOL_VERSION, avatar: String::new() },
            ));
        }
        /// Run the oldest queued bot job (manual mode).
        fn run_job(&mut self) -> bool {
            if self.jobs.is_empty() {
                return false;
            }
            let job = self.jobs.remove(0);
            let action = run_local_bot(&job, job.job);
            self.feed(Input::BotDone { job: job.job, seat: job.seat, action, summary: None });
            true
        }
        fn last_update(&self, c: ClientId) -> Option<&GameUpdate> {
            self.inbox.iter().rev().find_map(|(to, m)| match m {
                ServerMsg::Game(u) if *to == c => Some(u),
                _ => None,
            })
        }
        fn last_room(&self, c: ClientId) -> Option<&RoomInfo> {
            self.inbox.iter().rev().find_map(|(to, m)| match m {
                ServerMsg::Room { room } if *to == c => Some(room),
                _ => None,
            })
        }
        fn welcome(&self, c: ClientId) -> (String, bool) {
            self.inbox
                .iter()
                .rev()
                .find_map(|(to, m)| match m {
                    ServerMsg::Welcome { token, host, client, .. } if *to == c => {
                        assert_eq!(*client, c);
                        Some((token.clone(), *host))
                    }
                    _ => None,
                })
                .expect("welcome")
        }
        fn errors(&self, c: ClientId) -> Vec<String> {
            self.inbox
                .iter()
                .filter_map(|(to, m)| match m {
                    ServerMsg::Error { message, .. } if *to == c => Some(message.clone()),
                    _ => None,
                })
                .collect()
        }
        fn codes(&self, c: ClientId) -> Vec<String> {
            self.inbox
                .iter()
                .filter_map(|(to, m)| match m {
                    ServerMsg::Error { code, .. } if *to == c => Some(code.clone()),
                    _ => None,
                })
                .collect()
        }
        fn last_error(&self, c: ClientId) -> (String, Vec<String>) {
            self.inbox
                .iter()
                .rev()
                .find_map(|(to, m)| match m {
                    ServerMsg::Error { code, args, .. } if *to == c => Some((code.clone(), args.clone())),
                    _ => None,
                })
                .expect("an error")
        }
        fn seq(&self) -> u64 {
            self.room.seq
        }
        fn to_act(&self) -> Vec<Seat> {
            self.room.session.as_ref().map(|s| s.to_act()).unwrap_or_default()
        }
        fn outcome(&self) -> bool {
            self.room.session.as_ref().is_some_and(|s| s.outcome().is_some())
        }
        /// A legal move for client `c` from its latest view.
        fn good_action(&self, c: ClientId) -> Value {
            let u = self.last_update(c).expect("client has a view");
            let seat = u.seat.expect("client is seated");
            pc_games::plugin(&u.game)
                .unwrap()
                .bot_decide(&u.view, seat, Level::Easy, &mut rng_from_seed(u.seq))
                .expect("bot finds a move")
        }
        /// One unit of progress in manual mode: a connected human whose turn
        /// it is acts, otherwise the oldest bot job finishes.
        fn step(&mut self) -> bool {
            for seat in self.to_act() {
                let occ = self.room.seats[seat as usize].occupant;
                if let Some(c) = occ.filter(|o| self.room.clients.get(o).is_some_and(|cl| cl.connected)) {
                    if self.room.automated(seat).is_none() {
                        let (seq, action) = (self.seq(), self.good_action(c));
                        self.msg(c, ClientMsg::Action { action });
                        assert_ne!(self.seq(), seq, "seat {seat} is stuck: its player (client {c}) cannot act for it");
                        return true;
                    }
                }
            }
            self.run_job()
        }
        fn play_out(&mut self, limit: usize) {
            for _ in 0..limit {
                if self.outcome() {
                    return;
                }
                assert!(self.step(), "match is stuck: to_act {:?}, pending {:?}", self.to_act(), self.room.pending);
            }
            panic!("match did not finish in {limit} steps");
        }
    }

    fn configure(h: &mut Harness, game: &str, options: Value, players: u8) {
        h.msg(1, ClientMsg::Configure { game: game.into(), options, players });
    }

    /// Host (client 1, seat 0) plus a guest (client 2) in seat 1; other seats bots.
    fn table(h: &mut Harness, game: &str, options: Value, players: u8) {
        h.hello(1, "房主", Some("host"));
        h.hello(2, "客人", None);
        configure(h, game, options, players);
        h.msg(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });
        h.msg(2, ClientMsg::TakeSeat { seat: 1 });
        assert!(h.errors(1).is_empty() && h.errors(2).is_empty(), "{:?} {:?}", h.errors(1), h.errors(2));
    }

    #[test]
    fn all_bot_match_runs_to_completion() {
        let mut h = Harness::new(1);
        h.hello(1, "房主", Some("host"));
        h.feed(Input::Message(1, ClientMsg::Configure { game: "zhengshangyou".into(), options: json!({"rounds": 1}), players: 4 }));
        h.feed(Input::Message(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } }));
        h.feed(Input::Message(1, ClientMsg::Start));
        assert!(h.errors(1).is_empty(), "{:?}", h.errors(1));
        let u = h.last_update(1).unwrap();
        assert!(u.outcome.is_some(), "bots should finish the match on their own");
        assert_eq!(u.seat, None, "host is a spectator");
    }

    #[test]
    fn humans_act_and_reconnect() {
        let mut h = Harness::new(2);
        h.hello(1, "房主", Some("host"));
        h.hello(2, "客人", None);
        h.feed(Input::Message(1, ClientMsg::Configure { game: "texas-holdem".into(), options: Value::Null, players: 3 }));
        h.feed(Input::Message(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human }));
        h.feed(Input::Message(2, ClientMsg::TakeSeat { seat: 1 }));
        h.feed(Input::Message(1, ClientMsg::Start));
        assert!(h.errors(1).is_empty(), "{:?}", h.errors(1));

        let (token, _) = h.welcome(2);
        // The guest only ever sees its own hole cards.
        let u = h.last_update(2).unwrap();
        assert_eq!(u.seat, Some(1));
        let holes: Vec<usize> = u.view["players"].as_array().unwrap().iter().map(|p| p["hole"].as_array().unwrap().len()).collect();
        assert_eq!(holes.iter().filter(|&&n| n == 2).count(), 1);

        // Disconnect → the seat is played by a bot; reconnect with the token resumes it.
        h.feed(Input::Disconnected(2));
        h.hello(3, "客人", Some(&token));
        let u = h.last_update(3).unwrap();
        assert_eq!(u.seat, Some(1));

        // Out-of-turn action is rejected with an error, not applied.
        let seq = u.seq;
        if !u.to_act.contains(&1) {
            h.feed(Input::Message(3, ClientMsg::Action { action: json!({"type": "fold"}) }));
            assert!(!h.errors(3).is_empty());
            assert_eq!(h.last_update(3).unwrap().seq, seq);
        }
    }

    #[test]
    fn hello_comes_first_and_versions_must_match() {
        let mut h = Harness::new(1);
        h.feed(Input::Connected(5));
        h.msg(5, ClientMsg::Ping { t: 1.0 });
        assert_eq!(h.codes(5), ["helloFirst"]);
        h.msg(5, ClientMsg::Hello { name: "x".into(), token: None, version: PROTOCOL_VERSION + 1, avatar: String::new() });
        assert_eq!(h.last_error(5), ("versionMismatch".into(), vec![PROTOCOL_VERSION.to_string(), (PROTOCOL_VERSION + 1).to_string()]));
        h.msg(5, ClientMsg::Chat { text: "hi".into() });
        assert_eq!(h.codes(5).last().unwrap(), "helloFirst", "a rejected hello does not greet");

        h.msg(5, ClientMsg::Hello { name: "   ".into(), token: None, version: PROTOCOL_VERSION, avatar: String::new() });
        assert!(!h.welcome(5).1, "not the host");
        h.hello(6, &"长".repeat(40), None);
        let room = h.last_room(6).unwrap();
        assert_eq!(room.clients.iter().map(|c| c.name.clone()).collect::<Vec<_>>(), ["玩家5".to_string(), "长".repeat(24)]);
        assert_eq!(room.host, 0, "no host has joined yet");

        // Messages from an id the driver never connected produce nothing (and don't panic).
        let n = h.inbox.len();
        h.msg(99, ClientMsg::LeaveSeat);
        h.feed(Input::Disconnected(99));
        h.feed(Input::BotDone { job: 1, seat: 0, action: Value::Null, summary: None });
        assert_eq!(h.inbox.len(), n);
    }

    #[test]
    fn only_the_host_manages_the_room() {
        let mut h = Harness::new(1);
        h.hello(1, "房主", Some("host"));
        h.hello(2, "客人", None);
        assert!(h.welcome(1).1);
        assert_eq!(h.welcome(1).0, "host", "the host keeps its token");
        for m in [
            ClientMsg::Configure { game: "texas-holdem".into(), options: Value::Null, players: 2 },
            ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human },
            ClientMsg::Start,
            ClientMsg::Stop,
        ] {
            h.msg(2, m);
        }
        assert_eq!(h.codes(2), ["notHost"; 4]);
        assert!(!h.room.started());
    }

    #[test]
    fn rejected_configure_leaves_the_room_unchanged() {
        let mut h = Harness::new(1);
        h.hello(1, "房主", Some("host"));
        let before = h.room.info();
        configure(&mut h, "no-such-game", Value::Null, 4);
        configure(&mut h, "guandan", Value::Null, 3);
        assert_eq!(h.last_error(1), ("playerCount".into(), vec!["guandan".into(), "4".into(), "4".into()]));
        // Invalid options for a *different* game must not switch the game.
        configure(&mut h, "texas-holdem", json!({"bigBlind": 0}), 6);
        configure(&mut h, "texas-holdem", json!("not an object"), 6);
        assert_eq!(h.codes(1), ["unknownGame", "playerCount", "rule", "rule"]);
        assert_eq!(h.room.info(), before, "rejected configure changed the room");

        // Switching games without options picks the new game's defaults.
        configure(&mut h, "texas-holdem", Value::Null, 6);
        let room = h.last_room(1).unwrap().clone();
        assert_eq!(room.game.id, "texas-holdem");
        assert_eq!(room.seats.len(), 6);
        assert_eq!(room.options, pc_games::plugin("texas-holdem").unwrap().default_options());
        assert_eq!(room.seats[0].occupant, Some(1), "host keeps seat 0");
        configure(&mut h, "texas-holdem", json!({"maxHands": 3}), 3);
        configure(&mut h, "texas-holdem", Value::Null, 4);
        assert_eq!(h.room.options, json!({"maxHands": 3}), "same game without options keeps them");
        assert_eq!(h.room.seats.len(), 4);
        configure(&mut h, "zhengshangyou", Value::Null, 4);
        assert_eq!(h.room.options, pc_games::plugin("zhengshangyou").unwrap().default_options());
        assert_eq!(h.codes(1).len(), 4, "no new errors");

        h.msg(1, ClientMsg::Start);
        configure(&mut h, "zhengshangyou", Value::Null, 3);
        assert_eq!(h.codes(1).last().unwrap(), "matchInProgress");
        assert_eq!(h.room.seats.len(), 4);
    }

    #[test]
    fn start_rejects_options_the_game_refuses() {
        let mut h = Harness::new(1);
        h.hello(1, "房主", Some("host"));
        configure(&mut h, "texas-holdem", Value::Null, 3);
        h.room.options = json!({"bigBlind": 0});
        h.msg(1, ClientMsg::Start);
        assert_eq!(h.codes(1), ["rule"]);
        assert!(!h.room.started());
        assert!(h.room.record.is_none());
    }

    #[test]
    fn taking_and_leaving_seats() {
        let mut h = Harness::new(1);
        h.hello(1, "房主", Some("host"));
        h.hello(2, "客人", None);
        h.msg(2, ClientMsg::TakeSeat { seat: 9 });
        h.msg(2, ClientMsg::TakeSeat { seat: 1 });
        h.msg(2, ClientMsg::TakeSeat { seat: 0 });
        assert_eq!(h.codes(2), ["noSuchSeat", "notHumanSeat", "seatTaken"]);

        h.msg(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });
        h.msg(1, ClientMsg::SetSeat { seat: 2, kind: SeatKind::Human });
        h.msg(2, ClientMsg::TakeSeat { seat: 1 });
        let s = &h.last_room(1).unwrap().seats[1];
        assert_eq!((s.occupant, s.name.as_str(), s.connected), (Some(2), "客人", true));
        h.msg(2, ClientMsg::TakeSeat { seat: 2 });
        h.msg(2, ClientMsg::TakeSeat { seat: 2 });
        assert_eq!(h.codes(2).len(), 3, "re-taking your own seat is fine");
        assert_eq!(h.room.seats[1].occupant, None, "moving frees the old seat");
        assert_eq!(h.room.seats[1].name, "");
        assert_eq!(h.room.seat_of(2), Some(2));
        h.msg(2, ClientMsg::LeaveSeat);
        assert_eq!(h.room.seat_of(2), None);
        assert_eq!(h.last_room(2).unwrap().seats[2].occupant, None);
        // The host can move too.
        h.msg(1, ClientMsg::TakeSeat { seat: 2 });
        assert_eq!(h.room.seat_of(1), Some(2));
        assert_eq!(h.room.seats[0].occupant, None);
    }

    #[test]
    fn host_sets_seats_to_bots_llms_or_humans() {
        let mut h = Harness::manual(1);
        table(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        let llm = SeatKind::Llm { profile: "claude".into(), fallback: Level::Hard };
        h.msg(1, ClientMsg::SetSeat { seat: 0, kind: llm.clone() });
        h.msg(1, ClientMsg::SetSeat { seat: 7, kind: SeatKind::Human });
        assert_eq!(h.codes(1), ["noSuchSeat"]);
        let s = &h.last_room(1).unwrap().seats[0];
        assert_eq!((&s.kind, s.occupant, s.name.as_str(), s.connected), (&llm, None, "", true), "host became a spectator");
        h.msg(1, ClientMsg::SetSeat { seat: 2, kind: SeatKind::Bot { level: Level::Easy } });
        h.msg(1, ClientMsg::SetSeat { seat: 3, kind: SeatKind::Human });
        h.msg(1, ClientMsg::SetSeat { seat: 3, kind: SeatKind::Bot { level: Level::Master } });
        // Re-marking an occupied human seat as human keeps its player.
        h.msg(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });
        assert_eq!(h.room.seats[1].occupant, Some(2));
        // Making a human's seat a bot unseats them.
        h.msg(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Bot { level: Level::Normal } });
        assert_eq!(h.room.seat_of(2), None);
        h.msg(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });
        h.msg(2, ClientMsg::TakeSeat { seat: 1 });

        h.msg(1, ClientMsg::Start);
        assert!(h.room.started(), "{:?}", h.errors(1));
        assert_eq!(h.room.automated(0), Some(llm));
        assert_eq!(h.room.automated(1), None, "a connected human plays for themselves");
        assert_eq!(h.room.automated(2), Some(SeatKind::Bot { level: Level::Easy }));
        assert_eq!(h.room.automated(3), Some(SeatKind::Bot { level: Level::Master }));
        // Jobs carry the seat's kind and the seat's own view.
        for job in &h.jobs {
            assert_eq!(Some(job.kind.clone()), h.room.automated(job.seat));
            assert_eq!(job.view, h.room.session.as_ref().unwrap().view(Some(job.seat)));
            assert_eq!(job.game, "zhengshangyou");
        }
        h.feed(Input::Disconnected(2));
        assert_eq!(h.room.automated(1), Some(SeatKind::Bot { level: Level::Normal }), "a bot covers for a dropped player");
        h.play_out(5000);
    }

    #[test]
    fn start_needs_every_human_seat_filled() {
        let mut h = Harness::new(1);
        h.hello(1, "房主", Some("host"));
        h.msg(1, ClientMsg::SetSeat { seat: 2, kind: SeatKind::Human });
        h.msg(1, ClientMsg::Start);
        assert_eq!(h.last_error(1), ("seatEmpty".into(), vec!["3".into()]));
        assert!(!h.room.started());
    }

    /// Run bot jobs until a human seat (0 or 1) is to act.
    fn until_human_turn(h: &mut Harness) -> Seat {
        for _ in 0..1000 {
            if let Some(&s) = h.to_act().iter().find(|&&s| s < 2) {
                return s;
            }
            assert!(h.run_job(), "nobody to act");
        }
        panic!("no human turn");
    }

    #[test]
    fn actions_queries_and_rule_errors() {
        let mut h = Harness::manual(3);
        table(&mut h, "texas-holdem", json!({"mode": "cash", "maxHands": 2}), 3);
        h.hello(3, "观众", None);
        h.msg(2, ClientMsg::Action { action: json!({"type": "fold"}) });
        assert_eq!(h.codes(2), ["rule"], "no match yet");
        h.msg(2, ClientMsg::Query { id: 1, query: json!({}) });
        assert_eq!(h.codes(2).last().unwrap(), "notStarted");
        h.msg(3, ClientMsg::Action { action: json!({"type": "fold"}) });
        assert_eq!(h.codes(3), ["notSeated"]);

        h.msg(1, ClientMsg::Start);
        let seat = until_human_turn(&mut h);
        let (actor, idle) = if seat == 0 { (1, 2) } else { (2, 1) };
        let seq = h.seq();
        let recorded = h.room.record.as_ref().unwrap().actions.len();
        h.msg(idle, ClientMsg::Action { action: json!({"type": "fold"}) });
        h.msg(actor, ClientMsg::Action { action: json!({"type": "nonsense"}) });
        h.msg(actor, ClientMsg::Action { action: json!("not even an object") });
        assert_eq!(h.codes(idle).last().unwrap(), "rule");
        assert_eq!(h.codes(actor).iter().filter(|c| *c == "rule").count(), 2 + usize::from(actor == 2));
        let (_, args) = h.last_error(actor);
        assert_eq!(args.len(), 1, "rule errors carry their message as the argument");
        assert_eq!(h.seq(), seq, "rejected actions change nothing");
        assert_eq!(h.room.record.as_ref().unwrap().actions.len(), recorded);

        let action = h.good_action(actor);
        h.msg(actor, ClientMsg::Action { action: action.clone() });
        assert_eq!(h.seq(), seq + 1);
        let rec = h.room.record.as_ref().unwrap();
        assert_eq!(rec.actions.len(), recorded + 1);
        assert_eq!(rec.actions.last(), Some(&ReplayStep { seat, action }));
        assert_eq!(h.last_update(3).unwrap().actor, Some(seat), "spectators see who acted");

        for c in [2, 3] {
            h.msg(c, ClientMsg::Query { id: 40 + c as u32, query: json!({"type": "whatever"}) });
            let got = h.inbox.iter().rev().find_map(|(to, m)| match m {
                ServerMsg::QueryResult { id, .. } if *to == c => Some(*id),
                _ => None,
            });
            assert_eq!(got, Some(40 + c as u32));
        }
    }

    #[test]
    fn climbing_queries_answer_from_the_askers_hand() {
        let mut h = Harness::manual(4);
        table(&mut h, "zhengshangyou", json!({"rounds": 1}), 3);
        h.msg(1, ClientMsg::Start);
        h.msg(2, ClientMsg::Query { id: 9, query: json!({"type": "arrange"}) });
        let result = h.inbox.iter().rev().find_map(|(to, m)| match m {
            ServerMsg::QueryResult { id: 9, result } if *to == 2 => Some(result.clone()),
            _ => None,
        });
        let mut arranged: Vec<String> = serde_json::from_value(result.unwrap().unwrap()).unwrap();
        let mut hand: Vec<String> = serde_json::from_value(json!(h.room.session.as_ref().unwrap().hands()[1])).unwrap();
        arranged.sort();
        hand.sort();
        assert_eq!(arranged, hand);
    }

    #[test]
    fn chat_is_truncated_and_ping_pongs() {
        let mut h = Harness::new(1);
        h.hello(1, "房主", Some("host"));
        h.hello(2, "客人", None);
        h.feed(Input::Connected(3)); // not greeted
        h.msg(2, ClientMsg::Chat { text: "牌".repeat(500) });
        let chats: Vec<(ClientId, String, usize)> = h
            .inbox
            .iter()
            .filter_map(|(to, m)| match m {
                ServerMsg::Chat { from, text, .. } => Some((*to, from.clone(), text.chars().count())),
                _ => None,
            })
            .collect();
        assert_eq!(chats, [(1, "客人".into(), 300), (2, "客人".into(), 300)], "only greeted clients get chat");
        h.msg(2, ClientMsg::Ping { t: 1.5 });
        let pongs: Vec<_> = h.inbox.iter().filter(|(_, m)| matches!(m, ServerMsg::Pong { .. })).collect();
        assert!(matches!(pongs[..], [(2, ServerMsg::Pong { t })] if *t == 1.5));
    }

    #[test]
    fn lobby_disconnect_frees_the_seat() {
        let mut h = Harness::new(1);
        table(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        let (token, _) = h.welcome(2);
        h.feed(Input::Disconnected(2));
        let room = h.last_room(1).unwrap();
        assert_eq!(room.seats[1].occupant, None);
        assert!(room.clients.iter().any(|c| c.id == 2 && !c.connected));
        h.feed(Input::Disconnected(2)); // twice is harmless
        h.hello(3, "客人", Some(&token));
        assert_eq!(h.welcome(3).0, token, "same identity");
        assert_eq!(h.room.seat_of(3), None, "the lobby seat was given up");
        assert!(!h.room.clients.contains_key(&2), "old connection replaced");
        assert_eq!(h.last_room(3).unwrap().clients.iter().map(|c| c.id).collect::<Vec<_>>(), [1, 3]);
    }

    #[test]
    fn mid_match_disconnect_hands_the_seat_to_a_bot_until_reconnect() {
        let mut h = Harness::manual(5);
        table(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        h.msg(1, ClientMsg::Start);
        let (token, _) = h.welcome(2);
        h.feed(Input::Disconnected(2));
        let s = &h.last_room(1).unwrap().seats[1];
        assert_eq!((s.occupant, s.connected), (Some(2), false), "seat held for a reconnect");
        // Play until seat 1 has to act: a bot job covers it.
        for _ in 0..500 {
            if h.jobs.iter().any(|j| j.seat == 1) {
                break;
            }
            assert!(h.step());
        }
        let job = h.jobs.iter().find(|j| j.seat == 1).expect("a bot plays for the dropped guest").clone();
        assert_eq!(job.kind, SeatKind::Bot { level: Level::Normal });
        // Nothing is sent to the disconnected client.
        let n = h.inbox.iter().filter(|(to, _)| *to == 2).count();
        h.run_job();
        assert_eq!(h.inbox.iter().filter(|(to, _)| *to == 2).count(), n);

        h.hello(3, "客人", Some(&token));
        assert_eq!(h.welcome(3).0, token);
        let s = &h.last_room(1).unwrap().seats[1];
        assert_eq!((s.occupant, s.connected), (Some(3), true));
        assert_eq!(h.last_update(3).unwrap().seat, Some(1), "resumed client gets its view");
        h.play_out(5000);
    }

    #[test]
    fn host_reconnects_with_the_host_token() {
        let mut h = Harness::manual(6);
        h.hello(1, "房主", Some("host"));
        configure(&mut h, "zhengshangyou", json!({"rounds": 1}), 3);
        h.feed(Input::Disconnected(1));
        assert_eq!(h.room.seats[0].occupant, None);
        h.hello(7, "房主", Some("host"));
        assert_eq!(h.welcome(7), ("host".into(), true));
        assert_eq!(h.room.info().host, 7);
        assert_eq!(h.room.seat_of(7), Some(0), "host is seated again");

        h.msg(7, ClientMsg::Start);
        h.feed(Input::Disconnected(7));
        h.hello(8, "房主", Some("host"));
        assert!(h.welcome(8).1);
        assert_eq!(h.room.info().host, 8);
        assert_eq!(h.room.seat_of(8), Some(0));
        h.msg(8, ClientMsg::Stop);
        assert!(!h.room.started());
        assert!(h.codes(8).is_empty());
    }

    #[test]
    fn stale_and_unexpected_bot_results_are_ignored() {
        let mut h = Harness::manual(7);
        h.hello(1, "房主", Some("host"));
        configure(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        h.msg(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } });
        h.msg(1, ClientMsg::Start);
        assert_eq!(h.jobs.len(), 1);
        let old = h.jobs[0].clone();
        let action = run_local_bot(&old, 1);
        let seq = h.seq();

        // Unknown job id.
        h.feed(Input::BotDone { job: 999, seat: old.seat, action: action.clone(), summary: None });
        // Seat out of range.
        h.feed(Input::BotDone { job: old.job, seat: 42, action: action.clone(), summary: None });
        assert_eq!(h.seq(), seq);

        // Reconfiguring the seat makes the job stale and issues a new one.
        h.msg(1, ClientMsg::SetSeat { seat: old.seat, kind: SeatKind::Bot { level: Level::Hard } });
        let new = h.jobs.last().unwrap().clone();
        assert_ne!(new.job, old.job);
        assert_eq!(new.kind, SeatKind::Bot { level: Level::Hard });
        h.feed(Input::BotDone { job: old.job, seat: old.seat, action: action.clone(), summary: None });
        assert_eq!(h.seq(), seq, "stale job ignored");
        h.feed(Input::BotDone { job: new.job, seat: new.seat, action: run_local_bot(&new, 1), summary: None });
        assert_eq!(h.seq(), seq + 1);
        h.feed(Input::BotDone { job: new.job, seat: new.seat, action: run_local_bot(&new, 1), summary: None });
        assert_eq!(h.seq(), seq + 1, "a job only counts once");

        // A job for a seat that is no longer to act.
        let idle = (0..4).find(|s| !h.to_act().contains(s)).unwrap();
        h.room.pending.insert(idle, 4242);
        h.feed(Input::BotDone { job: 4242, seat: idle, action: json!({"type": "pass"}), summary: None });
        assert_eq!(h.seq(), seq + 1);
        assert!(!h.room.pending.contains_key(&idle));

        // Restarting makes every outstanding job stale.
        let outstanding = h.jobs.last().unwrap().clone();
        h.msg(1, ClientMsg::Start);
        let seq = h.seq();
        h.feed(Input::BotDone { job: outstanding.job, seat: outstanding.seat, action: run_local_bot(&outstanding, 1), summary: None });
        assert_eq!(h.seq(), seq);
        h.jobs.retain(|j| j.job > outstanding.job);
        h.play_out(5000);
    }

    #[test]
    fn misbehaving_bot_falls_back_to_a_local_move() {
        let mut h = Harness::manual(8);
        h.hello(1, "房主", Some("host"));
        configure(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        h.msg(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } });
        h.msg(1, ClientMsg::Start);
        for bad in [json!({"type": "garbage"}), Value::Null, json!({"type": "play", "combo": "nope"})] {
            let job = h.jobs.remove(0);
            let seq = h.seq();
            h.feed(Input::BotDone { job: job.job, seat: job.seat, action: bad.clone(), summary: None });
            assert_eq!(h.seq(), seq + 1, "a local bot moved instead");
            let last = h.room.record.as_ref().unwrap().actions.last().unwrap();
            assert_eq!(last.seat, job.seat);
            assert_ne!(last.action, bad);
            assert_eq!(h.jobs.len(), 1, "play continues");
        }
        h.play_out(5000);
    }

    #[test]
    fn an_illegal_llm_move_warns_everyone() {
        let mut h = Harness::manual(10);
        h.hello(1, "房主", Some("host"));
        configure(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        h.msg(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Llm { profile: "p".into(), fallback: Level::Normal } });
        for seat in 1..4 {
            h.msg(1, ClientMsg::SetSeat { seat, kind: SeatKind::Llm { profile: "p".into(), fallback: Level::Normal } });
        }
        h.msg(1, ClientMsg::Start);
        let job = h.jobs.remove(0);
        h.feed(Input::BotDone { job: job.job, seat: job.seat, action: json!({"type": "garbage"}), summary: None });
        let notice = h.inbox.iter().rev().find_map(|(_, m)| match m {
            ServerMsg::Notice { code, args, .. } if code == "llmFallback" => Some((args[0].clone(), args.len())),
            _ => None,
        });
        assert_eq!(notice, Some(((job.seat + 1).to_string(), 2)), "the table is told about the fallback");
        h.play_out(5000);
    }

    #[test]
    fn llm_jobs_carry_the_match_session_and_recent_decisions() {
        let mut h = Harness::manual(11);
        h.hello(1, "房主", Some("host"));
        configure(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        for seat in 0..4 {
            h.msg(1, ClientMsg::SetSeat { seat, kind: SeatKind::Llm { profile: "p".into(), fallback: Level::Normal } });
        }
        h.msg(1, ClientMsg::Start);
        let job = h.jobs.remove(0);
        let action = run_local_bot(&job, 1);
        h.feed(Input::BotDone {
            job: job.job,
            seat: job.seat,
            action,
            summary: Some("出对子（压住下家）".into()),
        });
        assert_eq!(
            h.room.llm_memory.get(&job.seat).map(Vec::as_slice),
            Some(&["出对子（压住下家）".to_string()][..]),
            "a successful LLM decision becomes short memory"
        );
        assert!(job.session.contains(':'), "jobs carry a match-scoped session: {}", job.session);
        assert!(job.memory.is_empty(), "the first decision starts without memory");

        // A later job sees the seat's memory and the same match session prefix.
        let next_seat = h.room.session.as_ref().unwrap().to_act()[0];
        h.room.llm_memory.insert(next_seat, vec!["上一次：出对子（压住下家）".into()]);
        h.room.pending.clear();
        h.room.out.clear();
        h.room.schedule_bots();
        let next = h
            .room
            .out
            .iter()
            .find_map(|o| match o {
                Output::RunBot(j) if j.seat == next_seat => Some(j.clone()),
                _ => None,
            })
            .expect("the next seat gets a job");
        assert_eq!(next.memory, vec!["上一次：出对子（压住下家）".to_string()]);
        assert_eq!(
            next.session.split(':').next(),
            job.session.split(':').next(),
            "both jobs belong to the same match"
        );
        h.play_out(5000);
    }

    #[test]
    fn tribute_events_pause_the_next_bot_jobs() {
        let mut h = Harness::manual(9);
        h.hello(1, "房主", Some("host"));
        h.msg(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } });
        h.msg(1, ClientMsg::Start);
        let mut paused = 0;
        for _ in 0..20_000 {
            if paused >= 2 || h.outcome() {
                break;
            }
            let (inbox, jobs) = (h.inbox.len(), h.jobs.len());
            assert!(h.run_job(), "all-bot match stalled");
            let tribute = h.inbox[inbox..].iter().any(|(_, m)| match m {
                ServerMsg::Game(u) => u.events.iter().any(|e| matches!(e["type"].as_str(), Some("tributes" | "returns" | "antiTribute"))),
                _ => false,
            });
            let fresh = &h.jobs[jobs - 1..];
            let want = if tribute { TRIBUTE_ANIMATION_MS } else { 0 };
            for j in fresh {
                assert_eq!(j.pause_ms, want, "tribute event: {tribute}");
            }
            if tribute && !fresh.is_empty() {
                paused += 1;
            }
            assert_eq!(h.room.pause_ms, 0, "the pause only applies once");
        }
        assert!(paused >= 2, "saw tribute pauses");
    }

    #[test]
    fn replay_is_attached_only_once_the_match_is_over() {
        let mut h = Harness::new(10);
        h.hello(1, "房主", Some("host"));
        h.hello(2, "观众", None);
        configure(&mut h, "zhengshangyou", json!({"rounds": 1}), 3);
        h.msg(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } });
        h.msg(1, ClientMsg::Start);
        let updates: Vec<&GameUpdate> = h
            .inbox
            .iter()
            .filter_map(|(_, m)| match m {
                ServerMsg::Game(u) => Some(u),
                _ => None,
            })
            .collect();
        assert!(updates.len() > 10);
        for u in &updates {
            assert_eq!(u.replay.is_some(), u.outcome.is_some(), "seq {}", u.seq);
        }
        let last = updates.last().unwrap();
        let replay = last.replay.as_ref().unwrap();
        assert_eq!((replay.game.as_str(), replay.players), ("zhengshangyou", 3));
        assert_eq!(replay.actions.len() as u64, last.seq - 1, "every applied action is recorded");
        let mut r = replay::Replayer::new(replay.clone()).unwrap();
        r.seek(r.len()).unwrap();
        assert_eq!(r.frame(None)["view"], last.view);
        // Finished: no more bot jobs, further actions are rule errors.
        h.msg(2, ClientMsg::Action { action: json!({"type": "pass"}) });
        assert_eq!(h.codes(2), ["notSeated"]);
    }

    #[test]
    fn stop_returns_to_the_lobby_and_start_deals_a_fresh_match() {
        let mut h = Harness::manual(11);
        table(&mut h, "texas-holdem", json!({"mode": "cash", "maxHands": 2}), 3);
        h.msg(1, ClientMsg::Stop); // stopping in the lobby is harmless
        h.msg(1, ClientMsg::Start);
        let seed1 = h.room.record.as_ref().unwrap().seed.clone();
        h.feed(Input::Disconnected(2));
        h.msg(1, ClientMsg::Stop);
        let room = h.last_room(1).unwrap();
        assert!(!room.started);
        assert_eq!(room.seats[1].occupant, None, "dropped players lose their seat on stop");
        assert_eq!(room.seats[0].occupant, Some(1));
        assert!(h.room.pending.is_empty());
        // Outstanding jobs from the stopped match are ignored.
        let seq = h.seq();
        for j in std::mem::take(&mut h.jobs) {
            h.feed(Input::BotDone { job: j.job, seat: j.seat, action: run_local_bot(&j, 0), summary: None });
        }
        assert_eq!(h.seq(), seq);
        h.msg(1, ClientMsg::Start);
        assert_eq!(h.codes(1), ["seatEmpty"]);
        h.msg(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Bot { level: Level::Easy } });
        h.msg(1, ClientMsg::Start);
        assert!(h.room.started());
        assert_ne!(h.room.record.as_ref().unwrap().seed, seed1);
        assert_eq!(h.room.record.as_ref().unwrap().actions.len(), 0);
        // Start mid-match restarts from scratch.
        h.run_job();
        h.msg(1, ClientMsg::Start);
        assert_eq!(h.room.record.as_ref().unwrap().actions.len(), 0);
        h.jobs.retain(|j| h.room.pending.get(&j.seat) == Some(&j.job));
        h.play_out(20_000);
    }

    #[test]
    fn spectators_take_free_seats_mid_match_but_nobody_hops_seats() {
        let mut h = Harness::manual(12);
        table(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        h.hello(3, "观众", None);
        h.msg(1, ClientMsg::Start);
        assert_eq!(h.last_update(3).unwrap().seat, None);
        // The guest walks away: its seat is played by a bot.
        h.msg(2, ClientMsg::LeaveSeat);
        assert_eq!(h.room.automated(1), Some(SeatKind::Bot { level: Level::Normal }));
        // A spectator takes it over and gets that seat's view.
        h.msg(3, ClientMsg::TakeSeat { seat: 1 });
        assert!(h.codes(3).is_empty());
        assert_eq!(h.last_update(3).unwrap().seat, Some(1));
        // The guest can't come back to another seat (it saw seat 1's hand) …
        h.msg(1, ClientMsg::SetSeat { seat: 3, kind: SeatKind::Human });
        h.msg(2, ClientMsg::TakeSeat { seat: 3 });
        assert_eq!(h.codes(2), ["matchInProgress"]);
        // … nor can the spectator move on to peek at a second hand.
        h.msg(3, ClientMsg::TakeSeat { seat: 3 });
        h.msg(3, ClientMsg::LeaveSeat);
        h.msg(3, ClientMsg::TakeSeat { seat: 3 });
        assert_eq!(h.codes(3), ["matchInProgress", "matchInProgress"]);
        // A fresh spectator may, and the original seat can be re-taken.
        h.hello(4, "新人", None);
        h.msg(4, ClientMsg::TakeSeat { seat: 3 });
        h.msg(3, ClientMsg::TakeSeat { seat: 1 });
        assert!(h.codes(4).is_empty() && h.codes(3).len() == 2);
        // Reconnecting keeps the restriction with the identity.
        let (token, _) = h.welcome(4);
        h.feed(Input::Disconnected(4));
        h.hello(5, "新人", Some(&token));
        assert_eq!(h.room.seat_of(5), Some(3));
        h.msg(5, ClientMsg::LeaveSeat);
        h.msg(1, ClientMsg::SetSeat { seat: 2, kind: SeatKind::Human });
        h.msg(5, ClientMsg::TakeSeat { seat: 1 });
        h.msg(5, ClientMsg::TakeSeat { seat: 2 });
        assert_eq!(h.codes(5), ["seatTaken", "matchInProgress"]);
        h.msg(5, ClientMsg::TakeSeat { seat: 3 });
        h.play_out(5000);
        // After the match everyone is free to choose again.
        h.msg(1, ClientMsg::Stop);
        h.msg(5, ClientMsg::TakeSeat { seat: 2 });
        assert_eq!(h.room.seat_of(5), Some(2));
        assert_eq!(h.codes(5).len(), 2);
    }

    #[test]
    fn resuming_never_leaves_a_connection_in_two_seats() {
        // Found by the chaos test: a connection already seated that says hello
        // with another identity's token ended up holding both seats; the
        // second seat then waited forever for a move nobody could make.
        let mut h = Harness::manual(13);
        table(&mut h, "zhengshangyou", json!({"rounds": 1}), 4);
        h.msg(1, ClientMsg::SetSeat { seat: 2, kind: SeatKind::Human });
        h.hello(3, "第三", None);
        h.msg(3, ClientMsg::TakeSeat { seat: 2 });
        let (token, _) = h.welcome(2);
        h.msg(3, ClientMsg::Hello { name: "第三".into(), token: Some(token), version: PROTOCOL_VERSION, avatar: String::new() });
        let seats: Vec<_> = h.room.seats.iter().map(|s| s.occupant).collect();
        assert_eq!(seats, [Some(1), Some(3), None, None]);
        assert_eq!(h.room.seats[2].name, "");
        h.msg(1, ClientMsg::SetSeat { seat: 2, kind: SeatKind::Bot { level: Level::Normal } });
        h.msg(1, ClientMsg::Start);
        h.play_out(5000);
    }

    #[test]
    fn an_empty_token_resumes_nobody() {
        // Found while testing: `token: ""` (e.g. from an empty `?host=` link)
        // matched every connection that had not said hello yet, deleting it,
        // and the resulting identity with token "" could then be taken over
        // by the next client sending "".
        let mut h = Harness::new(16);
        h.hello(1, "房主", Some("host"));
        h.msg(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });
        h.feed(Input::Connected(2)); // connected, no hello yet
        h.hello(3, "甲", Some(""));
        assert!(h.room.clients.contains_key(&2), "the waiting connection was removed");
        let (token, _) = h.welcome(3);
        assert!(!token.is_empty(), "a fresh token is issued");
        h.msg(3, ClientMsg::TakeSeat { seat: 1 });
        h.hello(4, "乙", Some(""));
        assert_eq!(h.room.seat_of(3), Some(1), "seat taken over through an empty token");
        assert_eq!(h.room.seat_of(4), None);
        // The waiting connection can still join normally.
        h.msg(2, ClientMsg::Hello { name: "丙".into(), token: None, version: PROTOCOL_VERSION, avatar: String::new() });
        assert!(!h.welcome(2).1);
    }

    #[test]
    fn configure_never_evicts_a_player_or_reseats_a_spectating_host() {
        // Found while testing: a spectating host changing an option (which the
        // lobby sends as `configure`) kicked whoever sat in seat 0.
        let mut h = Harness::new(14);
        h.hello(1, "房主", Some("host"));
        h.hello(2, "客人", None);
        h.msg(1, ClientMsg::LeaveSeat);
        h.msg(2, ClientMsg::TakeSeat { seat: 0 });
        configure(&mut h, "guandan", json!({"startLevel": 5}), 4);
        assert_eq!(h.room.seats[0].occupant, Some(2));
        assert_eq!(h.room.seat_of(1), None, "spectating host stays a spectator");
        // A seated host whose seat is cut off by shrinking the table is re-seated.
        configure(&mut h, "texas-holdem", Value::Null, 6);
        h.msg(1, ClientMsg::SetSeat { seat: 5, kind: SeatKind::Human });
        h.msg(1, ClientMsg::TakeSeat { seat: 5 });
        configure(&mut h, "texas-holdem", Value::Null, 3);
        assert_eq!(h.room.seats[0].occupant, Some(2));
        assert_eq!(h.room.seat_of(1), Some(1));
        assert!(h.errors(1).is_empty(), "{:?}", h.errors(1));
    }

    #[test]
    fn local_bot_level_follows_the_seat_kind() {
        let mut h = Harness::manual(15);
        h.hello(1, "房主", Some("host"));
        configure(&mut h, "zhengshangyou", json!({"rounds": 1}), 3);
        h.msg(1, ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } });
        h.msg(1, ClientMsg::Start);
        let mut job = h.jobs[0].clone();
        for kind in [SeatKind::Human, SeatKind::Llm { profile: "x".into(), fallback: Level::Master }, SeatKind::Bot { level: Level::Easy }] {
            job.kind = kind;
            assert!(run_local_bot(&job, 1).is_object());
        }
        job.view = json!("garbage");
        assert_eq!(run_local_bot(&job, 1), Value::Null, "a bot that can't decide yields null");
        // A null action is then replaced by the room's own fallback.
        let seq = h.seq();
        h.feed(Input::BotDone { job: job.job, seat: job.seat, action: Value::Null, summary: None });
        assert_eq!(h.seq(), seq + 1);
    }

    // -- chaos ---------------------------------------------------------------

    fn fast_options(game: &str) -> Value {
        match game {
            "guandan" => json!({"startLevel": 14, "aFailLimit": 0}),
            "texas-holdem" => json!({"mode": "cash", "maxHands": 2}),
            _ => json!({"rounds": 1}),
        }
    }

    /// Every seat that must act has a bot job outstanding or a connected
    /// player — otherwise the match is stuck forever.
    fn assert_not_stuck(h: &Harness, outstanding: &[BotJob]) {
        let Some(session) = &h.room.session else { return };
        if session.outcome().is_some() {
            return;
        }
        for seat in session.to_act() {
            match h.room.pending.get(&seat) {
                Some(job) => assert!(outstanding.iter().any(|j| j.job == *job), "seat {seat} waits on a job nobody runs"),
                None => {
                    let s = &h.room.seats[seat as usize];
                    let present = s.kind == SeatKind::Human
                        && s.occupant.is_some_and(|o| h.room.clients.get(&o).is_some_and(|c| c.connected && c.greeted));
                    assert!(present, "seat {seat} ({s:?}) is to act but nobody will");
                }
            }
        }
    }

    fn chaos_run(game: &str, seed: u64, steps: usize) {
        use rand::seq::SliceRandom;
        let mut rng = rng_from_seed(seed);
        let mut h = Harness::manual(seed);
        let mut next_id: ClientId = 1;
        // (connection id, token, connected)
        let mut sims: Vec<(ClientId, String, bool)> = Vec::new();
        for i in 0..4 {
            let id = next_id;
            next_id += 1;
            h.hello(id, &format!("p{i}"), (i == 0).then_some("host"));
            sims.push((id, h.welcome(id).0, true));
        }
        let players = match game {
            "guandan" => 4,
            _ => rng.gen_range(2..=6),
        };
        h.msg(1, ClientMsg::Configure { game: game.into(), options: fast_options(game), players });
        let games = ["guandan", "texas-holdem", "zhengshangyou"];
        let kinds = || {
            [
                SeatKind::Human,
                SeatKind::Human,
                SeatKind::Bot { level: Level::Easy },
                SeatKind::Bot { level: Level::Master },
                SeatKind::Llm { profile: "p".into(), fallback: Level::Normal },
            ]
        };
        for _ in 0..steps {
            let k = rng.gen_range(0..sims.len());
            let (id, token, connected) = sims[k].clone();
            let host = h.room.host.filter(|o| h.room.clients.get(o).is_some_and(|c| c.connected)).unwrap_or(id);
            let roll = rng.gen_range(0..100);
            if !connected && roll >= 10 {
                continue;
            }
            match roll {
                // Reconnect (as a new connection), maybe with someone else's token or none.
                0..=9 if !connected => {
                    let nid = next_id;
                    next_id += 1;
                    let tok = match rng.gen_range(0..10) {
                        0 => None,
                        1 => Some(sims[rng.gen_range(0..sims.len())].1.clone()),
                        2 => Some("host".into()),
                        _ => Some(token),
                    };
                    h.hello(nid, "again", tok.as_deref());
                    sims[k] = (nid, h.welcome(nid).0, true);
                }
                0..=4 => {
                    h.feed(Input::Disconnected(id));
                    sims[k].2 = false;
                }
                5..=9 => {
                    let tok = if rng.gen_bool(0.5) { Some(sims[rng.gen_range(0..sims.len())].1.clone()) } else { None };
                    h.msg(id, ClientMsg::Hello { name: "re".into(), token: tok, version: PROTOCOL_VERSION, avatar: String::new() });
                    if h.inbox.iter().rev().any(|(to, m)| *to == id && matches!(m, ServerMsg::Welcome { .. })) {
                        sims[k].1 = h.welcome(id).0;
                    }
                }
                10..=34 => {
                    let seated = h.room.seat_of(id).is_some_and(|s| h.to_act().contains(&s));
                    let action = if seated && rng.gen_bool(0.8) && h.last_update(id).is_some_and(|u| u.seat.is_some()) {
                        h.good_action(id)
                    } else {
                        [json!({"type": "pass"}), json!({"type": "fold"}), json!({"type": "next"}), json!(42)].choose(&mut rng).unwrap().clone()
                    };
                    h.msg(id, ClientMsg::Action { action });
                }
                35..=49 if !h.jobs.is_empty() => {
                    let j = h.jobs.remove(rng.gen_range(0..h.jobs.len()));
                    let action = if rng.gen_bool(0.15) { json!({"type": "llm nonsense"}) } else { run_local_bot(&j, j.job) };
                    h.feed(Input::BotDone { job: j.job, seat: j.seat, action, summary: None });
                }
                50..=54 => h.msg(id, ClientMsg::TakeSeat { seat: rng.gen_range(0..7) }),
                55..=57 => h.msg(id, ClientMsg::LeaveSeat),
                58..=63 => {
                    let from = if rng.gen_bool(0.8) { host } else { id };
                    let kind = kinds().choose(&mut rng).unwrap().clone();
                    h.msg(from, ClientMsg::SetSeat { seat: rng.gen_range(0..7), kind });
                }
                64..=67 => {
                    let g = *games.choose(&mut rng).unwrap();
                    let options = match rng.gen_range(0..4) {
                        0 if g == h.room.game.meta().id => Value::Null,
                        1 => json!({"bigBlind": -1, "startLevel": 99, "decks": 9}),
                        _ => fast_options(g),
                    };
                    let from = if rng.gen_bool(0.8) { host } else { id };
                    h.msg(from, ClientMsg::Configure { game: g.into(), options, players: rng.gen_range(1..=10) });
                }
                68..=72 => h.msg(host, ClientMsg::Start),
                73..=74 => h.msg(host, ClientMsg::Stop),
                75..=79 => {
                    let query = [json!({"type": "hints"}), json!({"type": "counter"}), json!(null)].choose(&mut rng).unwrap().clone();
                    h.msg(id, ClientMsg::Query { id: 1, query });
                }
                80..=82 => h.msg(id, ClientMsg::Chat { text: "x".repeat(rng.gen_range(0..400)) }),
                83..=84 => h.msg(id, ClientMsg::Ping { t: 0.0 }),
                85..=87 => {
                    // A stranger that never says hello.
                    let nid = next_id;
                    next_id += 1;
                    h.feed(Input::Connected(nid));
                    h.msg(nid, ClientMsg::Action { action: json!({"type": "pass"}) });
                    h.msg(nid, ClientMsg::Start);
                }
                88..=89 => h.feed(Input::BotDone { job: rng.gen_range(0..next_id * 4), seat: rng.gen_range(0..10), action: json!(null), summary: None }),
                _ => {
                    while h.run_job() {}
                }
            }
            assert_not_stuck(&h, &h.jobs);
        }

        // Wind down: make sure the host is around, fill empty human seats with
        // bots, start if needed and play the match to the end.
        let host = match h.room.host.filter(|o| h.room.clients.get(o).is_some_and(|c| c.connected)) {
            Some(host) => host,
            None => {
                let nid = next_id;
                h.hello(nid, "房主", Some("host"));
                nid
            }
        };
        if !h.room.started() {
            for i in 0..h.room.seats.len() {
                if h.room.seats[i].kind == SeatKind::Human && h.room.seats[i].occupant.is_none() {
                    h.msg(host, ClientMsg::SetSeat { seat: i as Seat, kind: SeatKind::Bot { level: Level::Normal } });
                }
            }
            h.msg(host, ClientMsg::Start);
            assert!(h.room.started(), "{:?}", h.errors(host));
        }
        h.play_out(50_000);
        assert!(h.last_update(host).unwrap().replay.is_some());
        h.msg(host, ClientMsg::Stop);
        assert!(!h.room.started(), "stoppable");
    }

    /// Longer soak: `PC_CHAOS_SEEDS=500 cargo test -p pc-room chaos_soak -- --ignored`.
    #[test]
    #[ignore]
    fn chaos_soak() {
        let n: u64 = std::env::var("PC_CHAOS_SEEDS").ok().and_then(|s| s.parse().ok()).unwrap_or(100);
        for seed in 0..n {
            for game in ["guandan", "texas-holdem", "zhengshangyou"] {
                chaos_run(game, 10_000 + seed, 1000);
            }
        }
    }

    #[test]
    fn chaos_guandan() {
        for seed in 0..4 {
            chaos_run("guandan", seed, 400);
        }
    }

    #[test]
    fn chaos_holdem() {
        for seed in 0..8 {
            chaos_run("texas-holdem", 100 + seed, 400);
        }
    }

    #[test]
    fn chaos_zhengshangyou() {
        for seed in 0..8 {
            chaos_run("zhengshangyou", 200 + seed, 400);
        }
    }
}
