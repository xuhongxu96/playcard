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
    BotDone { job: u64, seat: Seat, action: Value },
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
    /// Pause for the next bot jobs (set by events that clients animate).
    pause_ms: u32,
    out: Vec<Output>,
}

/// How long clients take to animate a 进贡/还贡 exchange.
const TRIBUTE_ANIMATION_MS: u32 = 2200;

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
            pause_ms: 0,
            out: Vec::new(),
        };
        room.resize_seats(game.meta().default_players as usize);
        room
    }

    pub fn handle(&mut self, input: Input) -> Vec<Output> {
        match input {
            Input::Connected(c) => {
                self.clients.insert(c, Client { name: String::new(), token: String::new(), connected: true, greeted: false });
            }
            Input::Disconnected(c) => self.disconnect(c),
            Input::Message(c, msg) => {
                if let Err(e) = self.message(c, msg) {
                    self.send(c, ServerMsg::Error { code: e.code.into(), message: e.message, args: e.args });
                }
            }
            Input::BotDone { job, seat, action } => self.bot_done(job, seat, action),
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
                .map(|(&id, c)| ClientInfo { id, name: c.name.clone(), connected: c.connected })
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
        self.seats.truncate(n);
        while self.seats.len() < n {
            self.seats.push(bot_seat(Level::Normal));
        }
        if let Some(h) = self.host {
            if self.seat_of(h).is_none() {
                self.seats[0] = SeatInfo { kind: SeatKind::Human, occupant: Some(h), name: self.name_of(h), connected: true };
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
            ClientMsg::Hello { name, token: tok, version } => self.hello(c, name, tok, version)?,
            ClientMsg::TakeSeat { seat } => {
                let s = self.seats.get(seat as usize).ok_or(RoomError::new("noSuchSeat", "没有这个座位"))?;
                if s.kind != SeatKind::Human {
                    return Err(RoomError::new("notHumanSeat", "该座位不是玩家座位"));
                }
                if s.occupant.is_some_and(|o| o != c) {
                    return Err(RoomError::new("seatTaken", "座位已被占用"));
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
                if plugin.meta().id != self.game.meta().id {
                    self.options = plugin.default_options();
                }
                self.game = plugin;
                if !options.is_null() {
                    // Validate by creating (and discarding) a session.
                    let mut probe = rng_from_seed(0);
                    plugin.new_session(&options, players as usize, &mut probe).map_err(RoomError::rule)?;
                    self.options = options;
                }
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
                self.seq += 1;
                self.broadcast_room();
                self.broadcast_game(&[], None);
            }
            ClientMsg::Stop => {
                self.require_host(c)?;
                self.session = None;
                self.pending.clear();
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
            ClientMsg::Chat { text } => {
                let from = self.name_of(c);
                let text: String = text.chars().take(300).collect();
                let ids: Vec<ClientId> = self.clients.keys().copied().collect();
                for id in ids {
                    self.send(id, ServerMsg::Chat { from: from.clone(), text: text.clone() });
                }
            }
            ClientMsg::Ping { t } => self.send(c, ServerMsg::Pong { t }),
        }
        Ok(())
    }

    fn hello(&mut self, c: ClientId, name: String, tok: Option<String>, version: u32) -> Result<(), RoomError> {
        if version != PROTOCOL_VERSION {
            return Err(RoomError::with("versionMismatch", format!("协议版本不匹配（主机 {PROTOCOL_VERSION}，客户端 {version}）"), [PROTOCOL_VERSION.to_string(), version.to_string()]));
        }
        let name: String = name.trim().chars().take(24).collect();
        let name = if name.is_empty() { format!("玩家{c}") } else { name };
        // Resume: move an earlier identity with this token onto the new connection.
        let resumed = tok.as_ref().and_then(|t| {
            self.clients.iter().find(|(&id, cl)| id != c && &cl.token == t).map(|(&id, _)| id)
        });
        let is_host_token = tok.as_deref() == Some(self.host_token.as_str());
        let token = match (&resumed, &tok) {
            (Some(_), Some(t)) => t.clone(),
            _ if is_host_token => self.host_token.clone(),
            _ => token(&mut self.rng),
        };
        if let Some(old) = resumed {
            self.clients.remove(&old);
            for s in &mut self.seats {
                if s.occupant == Some(old) {
                    s.occupant = Some(c);
                    s.connected = true;
                }
            }
            if self.host == Some(old) {
                self.host = Some(c);
            }
        }
        if is_host_token {
            self.host = Some(c);
        }
        let client = self.clients.entry(c).or_insert(Client {
            name: String::new(),
            token: String::new(),
            connected: true,
            greeted: false,
        });
        client.name = name.clone();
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
            }));
        }
        if had_pause {
            self.pause_ms = 0;
        }
    }

    fn bot_done(&mut self, job: u64, seat: Seat, action: Value) {
        if self.pending.get(&seat) != Some(&job) {
            return; // stale (seat reconfigured or match restarted)
        }
        self.pending.remove(&seat);
        if !self.session.as_ref().is_some_and(|s| s.to_act().contains(&seat)) {
            return;
        }
        if self.apply(seat, &action).is_err() {
            // Misbehaving bot (e.g. a language model): fall back to a local one.
            let Some(view) = self.session.as_ref().map(|s| s.view(Some(seat))) else { return };
            if let Ok(a) = self.game.bot_decide(&view, seat, Level::Normal, &mut self.rng) {
                let _ = self.apply(seat, &a);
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

    /// Drive the room synchronously: deliver outputs, run bots inline.
    struct Harness {
        room: Room,
        inbox: Vec<(ClientId, ServerMsg)>,
    }

    impl Harness {
        fn feed(&mut self, input: Input) {
            let mut queue = vec![input];
            while let Some(i) = queue.pop() {
                for o in self.room.handle(i) {
                    match o {
                        Output::Send(c, m) => self.inbox.push((c, m)),
                        Output::RunBot(job) => {
                            let action = run_local_bot(&job, job.job);
                            queue.push(Input::BotDone { job: job.job, seat: job.seat, action });
                        }
                    }
                }
            }
        }
        fn hello(&mut self, c: ClientId, name: &str, token: Option<&str>) {
            self.feed(Input::Connected(c));
            self.feed(Input::Message(
                c,
                ClientMsg::Hello { name: name.into(), token: token.map(Into::into), version: PROTOCOL_VERSION },
            ));
        }
        fn last_update(&self, c: ClientId) -> Option<&GameUpdate> {
            self.inbox.iter().rev().find_map(|(to, m)| match m {
                ServerMsg::Game(u) if *to == c => Some(u),
                _ => None,
            })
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
    }

    #[test]
    fn all_bot_match_runs_to_completion() {
        let mut h = Harness { room: Room::new("t", "host", 1), inbox: vec![] };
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
        let mut h = Harness { room: Room::new("t", "host", 2), inbox: vec![] };
        h.hello(1, "房主", Some("host"));
        h.hello(2, "客人", None);
        h.feed(Input::Message(1, ClientMsg::Configure { game: "texas-holdem".into(), options: Value::Null, players: 3 }));
        h.feed(Input::Message(1, ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human }));
        h.feed(Input::Message(2, ClientMsg::TakeSeat { seat: 1 }));
        h.feed(Input::Message(1, ClientMsg::Start));
        assert!(h.errors(1).is_empty(), "{:?}", h.errors(1));

        // Guest's token from Welcome.
        let token = h
            .inbox
            .iter()
            .find_map(|(to, m)| match m {
                ServerMsg::Welcome { token, .. } if *to == 2 => Some(token.clone()),
                _ => None,
            })
            .unwrap();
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
}
