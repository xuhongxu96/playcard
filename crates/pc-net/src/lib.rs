//! Native room host.
//!
//! [`start_host`] runs a [`pc_room::Room`] on a tokio task and exposes it on
//! the LAN:
//! - `GET /ws` — WebSocket speaking `pc-protocol` JSON
//! - `GET /api/info` — `{playcard, room}`, lets a served page know it can join
//! - `GET /*`  — the bundled web client, so a phone can join by just opening
//!   `http://<host-ip>:<port>` (QR code)
//! - mDNS service `_playcard._tcp.local.` for automatic discovery
//!
//! The local player connects in-process through [`HostHandle::local_client`]
//! with the same messages, no socket involved.

pub mod discovery;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use pc_core::Level;
use pc_llm::{LlmProfile, LlmTurn};
use pc_protocol::{ClientId, ClientMsg, SeatKind, ServerMsg};
use pc_room::{run_local_bot, BotJob, Input, Output, Room};
use rand::Rng as _;
use tokio::sync::{mpsc, oneshot};
use tower_http::services::{ServeDir, ServeFile};

pub use discovery::{discover, DiscoveredRoom, SERVICE_TYPE};

pub type Profiles = Arc<RwLock<HashMap<String, LlmProfile>>>;

/// Serves the web client from memory (e.g. assets embedded in a Tauri app):
/// path → (bytes, mime type).
pub type AssetProvider = Arc<dyn Fn(&str) -> Option<(Vec<u8>, String)> + Send + Sync>;

#[derive(Clone)]
pub struct HostConfig {
    pub room_name: String,
    /// 0 picks a free port.
    pub port: u16,
    pub host_token: String,
    /// Directory with the built web client (index.html …).
    pub web_root: Option<PathBuf>,
    /// Alternative to `web_root` for embedded assets.
    pub assets: Option<AssetProvider>,
    pub advertise: bool,
    /// Minimum "thinking" time for bots so play is followable.
    pub bot_delay: Duration,
    pub profiles: Profiles,
}

impl HostConfig {
    pub fn new(room_name: impl Into<String>) -> HostConfig {
        HostConfig {
            room_name: room_name.into(),
            port: 0,
            host_token: random_token(),
            web_root: None,
            assets: None,
            advertise: true,
            bot_delay: Duration::from_millis(700),
            profiles: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

pub fn random_token() -> String {
    format!("{:016x}", rand::thread_rng().gen::<u64>())
}

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("mdns: {0}")]
    Mdns(String),
}

enum Cmd {
    Register(ClientId, mpsc::UnboundedSender<ServerMsg>),
    Input(Input),
    /// Broadcast a non-fatal warning (e.g. an LLM seat fell back to local AI).
    Notice(ServerMsg),
    /// Stop the room: drop every connection and ignore pending bot results.
    Shutdown,
}

/// A client connection that lives in the same process as the host.
pub struct LocalClient {
    pub id: ClientId,
    pub rx: mpsc::UnboundedReceiver<ServerMsg>,
    tx: mpsc::UnboundedSender<Cmd>,
}

impl LocalClient {
    pub fn send(&self, msg: ClientMsg) {
        let _ = self.tx.send(Cmd::Input(Input::Message(self.id, msg)));
    }
    pub fn sender(&self) -> LocalSender {
        LocalSender { id: self.id, tx: self.tx.clone() }
    }
}

impl Drop for LocalClient {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Input(Input::Disconnected(self.id)));
    }
}

#[derive(Clone)]
pub struct LocalSender {
    id: ClientId,
    tx: mpsc::UnboundedSender<Cmd>,
}

impl LocalSender {
    pub fn send(&self, msg: ClientMsg) {
        let _ = self.tx.send(Cmd::Input(Input::Message(self.id, msg)));
    }
}

pub struct HostHandle {
    pub port: u16,
    pub token: String,
    pub addrs: Vec<IpAddr>,
    tx: mpsc::UnboundedSender<Cmd>,
    next_id: Arc<std::sync::atomic::AtomicU64>,
    shutdown: Option<oneshot::Sender<()>>,
    mdns: Option<discovery::Advertiser>,
}

impl HostHandle {
    /// `http://ip:port/` for each LAN address (for QR codes and display).
    pub fn urls(&self) -> Vec<String> {
        self.addrs.iter().map(|ip| format!("http://{ip}:{}/", self.port)).collect()
    }

    pub fn local_client(&self) -> LocalClient {
        let id = self.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = mpsc::unbounded_channel();
        let _ = self.tx.send(Cmd::Register(id, tx));
        let _ = self.tx.send(Cmd::Input(Input::Connected(id)));
        LocalClient { id, rx, tx: self.tx.clone() }
    }

    pub fn stop(mut self) {
        self.shutdown_now();
    }

    fn shutdown_now(&mut self) {
        // Stop the room itself too, not just the listener: otherwise bots
        // would keep playing (and messaging the local player) after leaving.
        let _ = self.tx.send(Cmd::Shutdown);
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(m) = self.mdns.take() {
            m.shutdown();
        }
    }
}

impl Drop for HostHandle {
    fn drop(&mut self) {
        self.shutdown_now();
    }
}

#[derive(Clone)]
struct AppState {
    tx: mpsc::UnboundedSender<Cmd>,
    next_id: Arc<std::sync::atomic::AtomicU64>,
}

pub fn lan_addrs() -> Vec<IpAddr> {
    let mut v: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .map(|i| i.ip())
        .filter(|ip| ip.is_ipv4())
        .collect();
    v.sort();
    v.dedup();
    v
}

pub async fn start_host(cfg: HostConfig) -> Result<HostHandle, HostError> {
    let (tx, rx) = mpsc::unbounded_channel::<Cmd>();
    let seed = rand::thread_rng().gen();
    let room = Room::new(cfg.room_name.clone(), cfg.host_token.clone(), seed);
    tokio::spawn(drive(room, rx, tx.clone(), cfg.clone()));

    let next_id = Arc::new(std::sync::atomic::AtomicU64::new(1));
    let state = AppState { tx: tx.clone(), next_id: next_id.clone() };
    let info = serde_json::json!({ "playcard": pc_protocol::PROTOCOL_VERSION, "room": cfg.room_name });
    let mut app = Router::new()
        .route("/ws", get(ws_handler))
        .route("/api/info", get(move || async move { axum::Json(info) }))
        .with_state(state);
    if let Some(root) = &cfg.web_root {
        let index = root.join("index.html");
        app = app.fallback_service(ServeDir::new(root).fallback(ServeFile::new(index)));
    } else if let Some(assets) = cfg.assets.clone() {
        app = app.fallback(move |uri: axum::http::Uri| {
            let assets = assets.clone();
            async move { serve_asset(&assets, uri.path()) }
        });
    }
    app = app.layer(tower_http::cors::CorsLayer::permissive());

    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], cfg.port))).await?;
    let port = listener.local_addr()?.port();
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stop_rx.await;
            })
            .await;
    });

    let addrs = lan_addrs();
    let mdns = if cfg.advertise {
        match discovery::advertise(&cfg.room_name, port, &addrs) {
            Ok(advertiser) => Some(advertiser),
            Err(e) => {
                eprintln!("mDNS advertise failed: {e}");
                None
            }
        }
    } else {
        None
    };
    Ok(HostHandle { port, token: cfg.host_token, addrs, tx, next_id, shutdown: Some(stop_tx), mdns })
}

fn serve_asset(assets: &AssetProvider, path: &str) -> axum::response::Response {
    use axum::http::{header, StatusCode};
    let path = path.trim_start_matches('/');
    let found = assets(path).or_else(|| assets("index.html"));
    match found {
        Some((bytes, mime)) => ([(header::CONTENT_TYPE, mime)], bytes).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(socket: WebSocket, state: AppState) {
    let id = state.next_id.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1_000_000;
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ServerMsg>();
    let _ = state.tx.send(Cmd::Register(id, out_tx.clone()));
    let _ = state.tx.send(Cmd::Input(Input::Connected(id)));
    let (mut sink, mut stream) = socket.split();
    let writer = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            let text = serde_json::to_string(&msg).expect("server messages serialize");
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(text) => match serde_json::from_str::<ClientMsg>(&text) {
                Ok(ClientMsg::LlmExplain { id: request_id, profile, game, view, seat, question, history, session }) => {
                    let tx = out_tx.clone();
                    tokio::spawn(async move {
                        let msg = match llm_explain(&profile, &game, &view, seat, &question, &history, session.as_deref()).await {
                            Ok(text) => ServerMsg::LlmExplain { id: request_id, text: Some(text), error: None },
                            Err(error) => ServerMsg::LlmExplain { id: request_id, text: None, error: Some(error) },
                        };
                        let _ = tx.send(msg);
                    });
                }
                Ok(ClientMsg::LlmListModels { id: request_id, profile }) => {
                    let tx = out_tx.clone();
                    tokio::spawn(async move {
                        let msg = match pc_llm::list_models(&profile).await {
                            Ok(models) => ServerMsg::LlmListModels { id: request_id, models, error: None },
                            Err(error) => {
                                ServerMsg::LlmListModels { id: request_id, models: vec![], error: Some(error.to_string()) }
                            }
                        };
                        let _ = tx.send(msg);
                    });
                }
                Ok(m) => {
                    let _ = state.tx.send(Cmd::Input(Input::Message(id, m)));
                }
                Err(e) => eprintln!("client {id}: bad message: {e}"),
            },
            Message::Close(_) => break,
            _ => {}
        }
    }
    let _ = state.tx.send(Cmd::Input(Input::Disconnected(id)));
    writer.abort();
}

/// The room task: feed inputs, deliver outputs, run bots.
async fn drive(
    mut room: Room,
    mut rx: mpsc::UnboundedReceiver<Cmd>,
    tx: mpsc::UnboundedSender<Cmd>,
    cfg: HostConfig,
) {
    let mut conns: HashMap<ClientId, mpsc::UnboundedSender<ServerMsg>> = HashMap::new();
    while let Some(cmd) = rx.recv().await {
        let input = match cmd {
            Cmd::Register(id, sender) => {
                conns.insert(id, sender);
                continue;
            }
            Cmd::Notice(msg) => {
                for sender in conns.values() {
                    let _ = sender.send(msg.clone());
                }
                continue;
            }
            Cmd::Input(i) => i,
            Cmd::Shutdown => return,
        };
        if let Input::Disconnected(id) = &input {
            conns.remove(id);
        }
        for out in room.handle(input) {
            match out {
                Output::Send(c, msg) => {
                    if let Some(s) = conns.get(&c) {
                        let _ = s.send(msg);
                    }
                }
                Output::RunBot(job) => {
                    tokio::spawn(run_bot(job, tx.clone(), cfg.bot_delay, cfg.profiles.clone()));
                }
            }
        }
    }
}

async fn run_bot(job: BotJob, tx: mpsc::UnboundedSender<Cmd>, delay: Duration, profiles: Profiles) {
    let started = tokio::time::Instant::now();
    let (action, summary) = match &job.kind {
        SeatKind::Llm { profile, fallback } => {
            let profile = profiles.read().unwrap().get(profile).cloned();
            match llm_action(&job, profile).await {
                Ok((action, summary)) => (action, Some(summary)),
                Err(LlmFallback::NotNeeded) => (local(job.clone(), *fallback).await, None),
                Err(LlmFallback::Failed(e)) => {
                    let notice = llm_fallback_notice(job.seat, &e);
                    let _ = tx.send(Cmd::Notice(notice));
                    (local(job.clone(), *fallback).await, None)
                }
            }
        }
        _ => {
            let level = match job.kind {
                SeatKind::Bot { level } => level,
                _ => Level::Normal,
            };
            (local(job.clone(), level).await, None)
        }
    };
    let delay = delay + Duration::from_millis(job.pause_ms as u64);
    let elapsed = started.elapsed();
    if elapsed < delay {
        tokio::time::sleep(delay - elapsed).await;
    }
    let _ = tx.send(Cmd::Input(Input::BotDone { job: job.job, seat: job.seat, action, summary }));
}

async fn local(mut job: BotJob, level: Level) -> serde_json::Value {
    job.kind = SeatKind::Bot { level };
    tokio::task::spawn_blocking(move || run_local_bot(&job, job.job ^ 0x9e37_79b9))
        .await
        .unwrap_or(serde_json::Value::Null)
}

async fn llm_action(job: &BotJob, profile: Option<LlmProfile>) -> Result<(serde_json::Value, String), LlmFallback> {
    let plugin = pc_games::plugin(&job.game).ok_or_else(|| LlmFallback::Failed("未知游戏".into()))?;
    let ctx = plugin
        .llm_context(&job.view, job.seat)
        .map_err(|e| LlmFallback::Failed(e.to_string()))?
        .ok_or(LlmFallback::NotNeeded)?;
    let profile = profile.ok_or_else(|| LlmFallback::Failed("找不到大模型配置".into()))?;
    let (action, choice) = pc_llm::decide_with_memory(&profile, &ctx, &job.memory, Some(&job.session))
        .await
        .map_err(|e| LlmFallback::Failed(e.to_string()))?;
    Ok((action, pc_llm::decision_summary(&ctx, &choice)))
}

/// Why an LLM seat did not produce a move.
#[derive(Debug)]
enum LlmFallback {
    /// There is nothing for a model to decide (e.g. clicking "next hand").
    /// A local bot handles it without alarming the table.
    NotNeeded,
    /// A real configuration, network or model failure worth a warning.
    Failed(String),
}

/// Tell the table that an LLM seat could not decide and a local bot took over.
fn llm_fallback_notice(seat: pc_core::Seat, reason: &str) -> ServerMsg {
    let reason: String = reason.chars().take(160).collect();
    ServerMsg::Notice {
        code: "llmFallback".into(),
        message: format!("座位 {} 的大模型调用失败，已改用本地 AI 出牌：{reason}", seat + 1),
        args: vec![(seat + 1).to_string(), reason],
    }
}

/// Run a coach request on behalf of a (typically web) client. The LAN host
/// makes the HTTP call, avoiding browser CORS restrictions.
async fn llm_explain(
    profile: &LlmProfile,
    game: &str,
    view: &serde_json::Value,
    seat: pc_core::Seat,
    question: &str,
    history: &[LlmTurn],
    session: Option<&str>,
) -> Result<String, String> {
    let plugin = pc_games::plugin(game).ok_or_else(|| "unknown game".to_string())?;
    let ctx = plugin
        .llm_context(view, seat)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "现在无需讲解".to_string())?;
    pc_llm::explain_with_history(profile, &ctx, question, history, session)
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_protocol::PROTOCOL_VERSION;
    use serde_json::json;
    use serde_json::Value;
    use tokio_tungstenite::tungstenite::Message as TMsg;

    #[tokio::test(flavor = "multi_thread")]
    async fn stopping_the_host_stops_the_room_and_its_bots() {
        let mut cfg = HostConfig::new("stop");
        cfg.advertise = false;
        cfg.bot_delay = Duration::from_millis(5);
        let host = start_host(cfg).await.unwrap();
        let mut local = host.local_client();
        local.send(ClientMsg::Hello { name: "h".into(), token: Some(host.token.clone()), version: PROTOCOL_VERSION, avatar: String::new() });
        local.send(ClientMsg::Configure { game: "texas-holdem".into(), options: Value::Null, players: 6 });
        local.send(ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Easy } });
        local.send(ClientMsg::Start);
        tokio::time::sleep(Duration::from_millis(100)).await;
        host.stop();
        // The room drops its connections: the local channel closes instead of
        // receiving bot moves forever.
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            while local.rx.recv().await.is_some() {}
        })
        .await;
        assert!(closed.is_ok(), "room kept running after stop");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn serves_embedded_web_client_with_spa_fallback() {
        let mut cfg = HostConfig::new("assets");
        cfg.advertise = false;
        cfg.assets = Some(Arc::new(|path: &str| match path {
            "index.html" => Some((b"<html>app</html>".to_vec(), "text/html".into())),
            "assets/app.js" => Some((b"console.log(1)".to_vec(), "text/javascript".into())),
            _ => None,
        }));
        let host = start_host(cfg).await.unwrap();
        let get = |path: &str| {
            let url = format!("http://127.0.0.1:{}{path}", host.port);
            async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let addr = url.trim_start_matches("http://").split('/').next().unwrap().to_string();
                let path = url.splitn(4, '/').nth(3).map(|p| format!("/{p}")).unwrap_or("/".into());
                let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
                sock.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
                let mut out = String::new();
                sock.read_to_string(&mut out).await.unwrap();
                out
            }
        };
        assert!(get("/assets/app.js").await.contains("console.log(1)"));
        assert!(get("/").await.contains("<html>app</html>"), "root serves index.html");
        assert!(get("/some/route").await.contains("<html>app</html>"), "unknown paths fall back to index.html");
        assert!(get("/api/info").await.contains("\"room\":\"assets\""));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn remote_client_joins_and_plays_against_bots() {
        let mut cfg = HostConfig::new("测试房间");
        cfg.advertise = false;
        cfg.bot_delay = Duration::ZERO;
        let host = start_host(cfg).await.unwrap();

        // Host configures a 4-seat 争上游 with one human seat for the guest.
        let mut local = host.local_client();
        local.send(ClientMsg::Hello { name: "房主".into(), token: Some(host.token.clone()), version: PROTOCOL_VERSION, avatar: String::new() });
        local.send(ClientMsg::Configure { game: "zhengshangyou".into(), options: json!({"rounds": 1}), players: 4 });
        local.send(ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } });
        local.send(ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });

        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}/ws", host.port)).await.unwrap();
        let send = |m: ClientMsg| TMsg::Text(serde_json::to_string(&m).unwrap().into());
        ws.send(send(ClientMsg::Hello { name: "客人".into(), token: None, version: PROTOCOL_VERSION, avatar: String::new() })).await.unwrap();
        ws.send(send(ClientMsg::TakeSeat { seat: 1 })).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        local.send(ClientMsg::Start);

        // The guest plays using the first hint whenever it is their turn.
        let mut finished = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        while tokio::time::Instant::now() < deadline {
            let Some(Ok(TMsg::Text(t))) = tokio::time::timeout(Duration::from_secs(10), ws.next()).await.ok().flatten() else {
                break;
            };
            let msg: ServerMsg = serde_json::from_str(&t).unwrap();
            if let ServerMsg::Game(u) = msg {
                if u.outcome.is_some() {
                    finished = true;
                    break;
                }
                if u.to_act.contains(&1) {
                    let action = pc_games::plugin("zhengshangyou")
                        .unwrap()
                        .bot_decide(&u.view, 1, Level::Easy, &mut pc_core::rng_from_seed(u.seq))
                        .unwrap();
                    ws.send(send(ClientMsg::Action { action })).await.unwrap();
                }
            }
        }
        assert!(finished, "match should finish");
        while local.rx.try_recv().is_ok() {}
    }

    fn quiet(name: &str) -> HostConfig {
        let mut cfg = HostConfig::new(name);
        cfg.advertise = false;
        cfg.bot_delay = Duration::ZERO;
        cfg
    }

    async fn http_get(port: u16, path: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        sock.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        sock.read_to_string(&mut out).await.unwrap();
        out
    }

    type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

    async fn ws_connect(port: u16) -> Ws {
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}/ws")).await.unwrap().0
    }

    async fn ws_send(ws: &mut Ws, m: &ClientMsg) {
        ws.send(TMsg::Text(serde_json::to_string(m).unwrap().into())).await.unwrap();
    }

    /// The next server message matching `pred` (other messages are skipped).
    async fn ws_until(ws: &mut Ws, mut pred: impl FnMut(&ServerMsg) -> bool) -> ServerMsg {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                match ws.next().await {
                    Some(Ok(TMsg::Text(t))) => {
                        let m: ServerMsg = serde_json::from_str(&t).unwrap();
                        if pred(&m) {
                            return m;
                        }
                    }
                    Some(Ok(_)) => {}
                    other => panic!("socket ended: {other:?}"),
                }
            }
        })
        .await
        .expect("timed out waiting for a server message")
    }

    async fn local_until(c: &mut LocalClient, mut pred: impl FnMut(&ServerMsg) -> bool) -> ServerMsg {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let m = c.rx.recv().await.expect("room closed");
                if pred(&m) {
                    return m;
                }
            }
        })
        .await
        .expect("timed out waiting for a server message")
    }

    fn hello(name: &str, token: Option<String>) -> ClientMsg {
        ClientMsg::Hello { name: name.into(), token, version: PROTOCOL_VERSION, avatar: String::new() }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn websocket_ignores_bad_messages_and_resumes_after_reconnect() {
        let host = start_host(quiet("ws")).await.unwrap();
        let mut local = host.local_client();
        local.send(hello("房主", Some(host.token.clone())));
        local_until(&mut local, |m| matches!(m, ServerMsg::Welcome { host: true, .. })).await;
        // Seat 1 is a human seat for the guest; the local client also has a sender handle.
        local.sender().send(ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });

        let mut ws = ws_connect(host.port).await;
        // Garbage, binary and ping frames are ignored; the connection stays usable.
        ws.send(TMsg::Text("not json".into())).await.unwrap();
        ws.send(TMsg::Text(r#"{"type":"noSuchMessage"}"#.into())).await.unwrap();
        ws.send(TMsg::Binary(vec![1, 2, 3].into())).await.unwrap();
        ws.send(TMsg::Ping(vec![9].into())).await.unwrap();
        ws_send(&mut ws, &hello("客人", None)).await;
        let ServerMsg::Welcome { token, host: false, client, .. } = ws_until(&mut ws, |m| matches!(m, ServerMsg::Welcome { .. })).await else {
            panic!()
        };
        assert!(client > 1_000_000, "socket clients get their own id range");
        ws_send(&mut ws, &ClientMsg::TakeSeat { seat: 1 }).await;
        ws_send(&mut ws, &ClientMsg::Ping { t: 3.0 }).await;
        assert!(matches!(ws_until(&mut ws, |m| matches!(m, ServerMsg::Pong { .. })).await, ServerMsg::Pong { t } if t == 3.0));

        // Closing the socket disconnects the client (the lobby seat is freed).
        ws.close(None).await.unwrap();
        local_until(&mut local, |m| match m {
            ServerMsg::Room { room } => room.clients.iter().any(|c| c.id == client && !c.connected) && room.seats[1].occupant.is_none(),
            _ => false,
        })
        .await;

        // A new socket with the token resumes the identity.
        let mut ws = ws_connect(host.port).await;
        ws_send(&mut ws, &hello("客人", Some(token.clone()))).await;
        let ServerMsg::Welcome { token: again, client: id2, .. } = ws_until(&mut ws, |m| matches!(m, ServerMsg::Welcome { .. })).await else {
            panic!()
        };
        assert_eq!(again, token);
        assert_ne!(id2, client);
        // Dropping the socket without a close frame also counts as a disconnect.
        drop(ws);
        local_until(&mut local, |m| match m {
            ServerMsg::Room { room } => room.clients.iter().any(|c| c.id == id2 && !c.connected),
            _ => false,
        })
        .await;
        // Dropping the local client disconnects it too; the room keeps going.
        drop(local);
        let mut other = host.local_client();
        other.send(hello("后来者", None));
        let ServerMsg::Room { room } = local_until(&mut other, |m| matches!(m, ServerMsg::Room { .. })).await else { panic!() };
        assert!(room.clients.iter().any(|c| c.name == "房主" && !c.connected));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn serves_a_web_root_directory_with_index_fallback() {
        let dir = std::env::temp_dir().join(format!("pc-net-web-{}", random_token()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<html>root index</html>").unwrap();
        std::fs::write(dir.join("assets/app.js"), "let x = 1;").unwrap();
        let mut cfg = quiet("web");
        cfg.web_root = Some(dir.clone());
        // web_root wins over embedded assets.
        cfg.assets = Some(Arc::new(|_: &str| Some((b"embedded".to_vec(), "text/plain".into()))));
        let host = start_host(cfg).await.unwrap();
        let js = http_get(host.port, "/assets/app.js").await;
        assert!(js.starts_with("HTTP/1.1 200") && js.contains("let x = 1;"), "{js}");
        assert!(http_get(host.port, "/").await.contains("root index"));
        assert!(http_get(host.port, "/join/room").await.contains("root index"), "SPA fallback");
        let info = http_get(host.port, "/api/info").await;
        let body: Value = serde_json::from_str(&info[info.find("\r\n\r\n").unwrap() + 4..]).unwrap();
        assert_eq!(body, json!({"playcard": PROTOCOL_VERSION, "room": "web"}));
        assert!(info.to_lowercase().contains("access-control-allow-origin: *"), "CORS is open for the web client");
        host.stop();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn embedded_assets_without_an_index_are_404_and_no_web_client_at_all() {
        let mut cfg = quiet("assets404");
        cfg.assets = Some(Arc::new(|path: &str| (path == "a.css").then(|| (b"body{}".to_vec(), "text/css".into()))));
        let host = start_host(cfg).await.unwrap();
        let css = http_get(host.port, "/a.css").await;
        assert!(css.contains("text/css") && css.contains("body{}"), "{css}");
        assert!(http_get(host.port, "/missing").await.starts_with("HTTP/1.1 404"));
        drop(host);

        let host = start_host(quiet("bare")).await.unwrap();
        assert!(http_get(host.port, "/").await.starts_with("HTTP/1.1 404"));
        assert!(http_get(host.port, "/api/info").await.contains("\"room\":\"bare\""));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn host_addresses_and_urls() {
        let addrs = lan_addrs();
        assert!(addrs.iter().all(|ip| ip.is_ipv4() && !ip.is_loopback()), "{addrs:?}");
        assert!(addrs.windows(2).all(|w| w[0] < w[1]), "sorted and unique");
        let host = start_host(quiet("urls")).await.unwrap();
        assert_ne!(host.port, 0);
        assert_eq!(host.addrs, addrs);
        assert_eq!(host.urls(), addrs.iter().map(|ip| format!("http://{ip}:{}/", host.port)).collect::<Vec<_>>());
        // A fixed port that is already taken is an error, not a panic.
        let mut cfg = quiet("clash");
        cfg.port = host.port;
        let e = start_host(cfg).await.err().expect("port in use");
        assert!(matches!(e, HostError::Io(_)) && e.to_string().starts_with("io: "), "{e}");
        assert_eq!(HostError::Mdns("x".into()).to_string(), "mdns: x");
        assert_eq!(random_token().len(), 16);
        assert_ne!(random_token(), random_token());
        let cfg = HostConfig::new("defaults");
        assert!(cfg.advertise && cfg.port == 0 && cfg.web_root.is_none() && cfg.assets.is_none());
        assert_eq!(cfg.host_token.len(), 16);
    }

    /// A bot job for seat 0 of a fresh 争上游 match whose seat 0 is `kind`.
    fn job_for(kind: SeatKind) -> BotJob {
        let mut room = Room::new("j", "h", 3);
        let mut jobs = Vec::new();
        for i in [
            Input::Connected(1),
            Input::Message(1, hello("h", Some("h".into()))),
            Input::Message(1, ClientMsg::Configure { game: "zhengshangyou".into(), options: json!({"rounds": 1}), players: 3 }),
            Input::Message(1, ClientMsg::SetSeat { seat: 0, kind: kind.clone() }),
            Input::Message(1, ClientMsg::SetSeat { seat: 1, kind: kind.clone() }),
            Input::Message(1, ClientMsg::SetSeat { seat: 2, kind }),
            Input::Message(1, ClientMsg::Start),
        ] {
            for o in room.handle(i) {
                if let Output::RunBot(j) = o {
                    jobs.push(j);
                }
            }
        }
        assert_eq!(jobs.len(), 1);
        jobs.remove(0)
    }

    fn is_legal(job: &BotJob, action: &Value) -> bool {
        let plugin = pc_games::plugin(&job.game).unwrap();
        // Legal iff it is one of the moves the game offers this seat.
        let ctx = plugin.llm_context(&job.view, job.seat).unwrap().unwrap();
        ctx.options.iter().any(|o| o.action == *action)
    }

    async fn bot_result(job: BotJob, delay: Duration, profiles: Profiles) -> Value {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let j = job.job;
        run_bot(job, tx, delay, profiles).await;
        loop {
            match rx.recv().await {
                Some(Cmd::Input(Input::BotDone { job, action, .. })) => {
                    assert_eq!(job, j);
                    return action;
                }
                Some(Cmd::Notice(_)) => continue,
                _ => panic!("expected a bot result"),
            }
        }
    }

    /// One-request-at-a-time fake HTTP server answering with `status` and `body`.
    async fn fake_llm(status: u16, body: String) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 65536];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        format!("http://{addr}/v1")
    }

    fn profiles_with(base: &str) -> Profiles {
        let profile = LlmProfile { base_url: base.into(), model: "m".into(), ..pc_llm::presets()[2].clone() };
        Arc::new(RwLock::new(HashMap::from([("fake".to_string(), profile)])))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn llm_seats_use_the_model_and_fall_back_to_the_local_bot() {
        let llm = SeatKind::Llm { profile: "fake".into(), fallback: Level::Easy };
        let job = job_for(llm.clone());
        let options = pc_games::plugin(&job.game).unwrap().llm_context(&job.view, job.seat).unwrap().unwrap().options;
        assert!(options.len() > 2);

        // The model's pick is played.
        let base = fake_llm(200, json!({"choices": [{"message": {"content": "{\"choice\": 2}"}}]}).to_string()).await;
        assert_eq!(bot_result(job.clone(), Duration::ZERO, profiles_with(&base)).await, options[2].action);

        // Provider error, unparseable answer, missing profile → a legal local move.
        let base = fake_llm(500, "{}".into()).await;
        assert!(is_legal(&job, &bot_result(job.clone(), Duration::ZERO, profiles_with(&base)).await));
        let base = fake_llm(200, json!({"choices": [{"message": {"content": "no idea"}}]}).to_string()).await;
        assert!(is_legal(&job, &bot_result(job.clone(), Duration::ZERO, profiles_with(&base)).await));
        let missing = Arc::new(RwLock::new(HashMap::new()));
        assert!(is_legal(&job, &bot_result(job.clone(), Duration::ZERO, missing.clone()).await));

        // Plain bots and dropped humans are played locally.
        let bot = job_for(SeatKind::Bot { level: Level::Hard });
        assert!(is_legal(&bot, &bot_result(bot.clone(), Duration::ZERO, missing.clone()).await));
        let human = BotJob { kind: SeatKind::Human, ..bot.clone() };
        assert!(is_legal(&human, &bot_result(human.clone(), Duration::ZERO, missing.clone()).await));

        // A job for an unknown game yields a null action instead of killing the room.
        let broken = BotJob { game: "no-such-game".into(), ..job.clone() };
        assert_eq!(bot_result(broken, Duration::ZERO, missing.clone()).await, Value::Null);

        // The bot delay and the job's pause are both waited out.
        let paused = BotJob { pause_ms: 60, ..bot.clone() };
        let t = std::time::Instant::now();
        bot_result(paused, Duration::from_millis(40), missing).await;
        assert!(t.elapsed() >= Duration::from_millis(100), "{:?}", t.elapsed());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_broken_llm_seat_tells_the_table_before_falling_back() {
        let job = job_for(SeatKind::Llm { profile: "fake".into(), fallback: Level::Easy });
        let base = fake_llm(503, "overloaded".into()).await;
        let (tx, mut rx) = mpsc::unbounded_channel();
        run_bot(job.clone(), tx, Duration::ZERO, profiles_with(&base)).await;
        match rx.recv().await {
            Some(Cmd::Notice(ServerMsg::Notice { code, message, args })) => {
                assert_eq!(code, "llmFallback");
                assert_eq!(args[0], (job.seat + 1).to_string());
                assert!(args[1].contains("503"), "the reason is included: {args:?}");
                assert!(message.contains("本地 AI"), "{message}");
            }
            _ => panic!("expected a fallback notice"),
        }
        assert!(matches!(rx.try_recv(), Ok(Cmd::Input(Input::BotDone { .. }))), "the local move still arrives");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_llm_decision_carries_a_summary_for_memory() {
        let base = fake_llm(200, json!({"choices": [{"message": {"content": "{\"choice\": 2, \"reason\": \"留大牌\"}"}}]}).to_string()).await;
        let job = job_for(SeatKind::Llm { profile: "fake".into(), fallback: Level::Easy });
        let profile = profiles_with(&base).read().unwrap().get("fake").cloned().unwrap();
        let (_, summary) = llm_action(&job, Some(profile)).await.unwrap();
        assert!(summary.contains("留大牌"), "{summary}");
        assert!(summary.contains("（"), "the summary includes the chosen option label: {summary}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_seat_with_nothing_to_decide_falls_back_silently() {
        let mut job = job_for(SeatKind::Llm { profile: "fake".into(), fallback: Level::Easy });
        // 争上游 has no model context for a seat whose turn it is not.
        job.view["turn"] = json!(99);
        let profile = pc_llm::presets()[2].clone();
        assert!(matches!(llm_action(&job, Some(profile.clone())).await, Err(LlmFallback::NotNeeded)));

        let (tx, mut rx) = mpsc::unbounded_channel();
        run_bot(job, tx, Duration::ZERO, profiles_with("http://127.0.0.1:1/v1")).await;
        assert!(matches!(rx.recv().await, Some(Cmd::Input(Input::BotDone { .. }))), "no warning for a ready phase");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn llm_seat_with_a_broken_provider_still_finishes_the_match() {
        let mut cfg = quiet("llm");
        cfg.profiles = profiles_with(&fake_llm(503, "overloaded".into()).await);
        let host = start_host(cfg).await.unwrap();
        let mut local = host.local_client();
        local.send(hello("房主", Some(host.token.clone())));
        local.send(ClientMsg::Configure { game: "zhengshangyou".into(), options: json!({"rounds": 1}), players: 3 });
        for seat in 0..3 {
            local.send(ClientMsg::SetSeat { seat, kind: SeatKind::Llm { profile: "fake".into(), fallback: Level::Normal } });
        }
        local.send(ClientMsg::Start);
        let done = tokio::time::timeout(Duration::from_secs(20), local_until(&mut local, |m| matches!(m, ServerMsg::Game(u) if u.outcome.is_some()))).await;
        assert!(done.is_ok(), "match with failing LLM seats never finished");
    }

    /// A web client cannot call most LLM APIs directly (CORS). It should be able
    /// to ask the host to run the request and return the result.
    #[tokio::test(flavor = "multi_thread")]
    async fn web_client_lists_models_through_the_host() {
        let base = fake_llm(200, json!({"data": [{"id": "m1"}]}).to_string()).await;
        let host = start_host(quiet("llm-models")).await.unwrap();
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}/ws", host.port)).await.unwrap();

        let mut profile = pc_llm::presets()
            .into_iter()
            .find(|p| p.kind == pc_llm::ProviderKind::OpenAiCompatible)
            .unwrap();
        profile.base_url = base;
        profile.model = "m1".into();
        let req = ClientMsg::LlmListModels { id: 7, profile };
        ws.send(TMsg::Text(serde_json::to_string(&req).unwrap().into())).await.unwrap();

        let mut result = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            let Some(Ok(TMsg::Text(text))) = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.ok().flatten() else {
                break;
            };
            if let ServerMsg::LlmListModels { id, models, error } = serde_json::from_str(&text).unwrap() {
                result = Some((id, models, error));
                break;
            }
        }
        assert_eq!(result, Some((7, vec!["m1".into()], None)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn web_client_asks_for_coaching_through_the_host() {
        let base = fake_llm(
            200,
            json!({"choices": [{"message": {"content": "Play the pair."}}]}).to_string(),
        )
        .await;
        let job = job_for(SeatKind::Bot { level: Level::Normal });
        let mut profile = pc_llm::presets()
            .into_iter()
            .find(|p| p.kind == pc_llm::ProviderKind::OpenAiCompatible)
            .unwrap();
        profile.base_url = base;
        profile.model = "m1".into();

        let host = start_host(quiet("llm-coach")).await.unwrap();
        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}/ws", host.port)).await.unwrap();
        let req = ClientMsg::LlmExplain {
            id: 8,
            profile,
            game: job.game,
            view: job.view,
            seat: job.seat,
            question: "What should I play?".into(),
            history: vec![],
            session: Some("coach-test".into()),
        };
        ws.send(TMsg::Text(serde_json::to_string(&req).unwrap().into())).await.unwrap();

        let mut result = None;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while tokio::time::Instant::now() < deadline {
            let Some(Ok(TMsg::Text(text))) = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.ok().flatten() else {
                break;
            };
            if let ServerMsg::LlmExplain { id, text, error } = serde_json::from_str(&text).unwrap() {
                result = Some((id, text, error));
                break;
            }
        }
        assert_eq!(result, Some((8, Some("Play the pair.".into()), None)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn dropping_the_handle_stops_the_server() {
        let host = start_host(quiet("drop")).await.unwrap();
        let port = host.port;
        assert!(http_get(port, "/api/info").await.contains("drop"));
        let local = host.local_client();
        let sender = local.sender();
        drop(host);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err(), "listener closed");
        // Sending into a stopped room is a silent no-op.
        sender.send(ClientMsg::Ping { t: 0.0 });
        local.send(ClientMsg::Ping { t: 0.0 });
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn advertised_room_is_discovered() {
        let mut cfg = HostConfig::new("发现我.test");
        cfg.bot_delay = Duration::ZERO;
        let host = start_host(cfg).await.unwrap();
        if host.mdns.is_none() || host.addrs.is_empty() {
            eprintln!("SKIP advertised_room_is_discovered: mDNS unavailable here (no daemon or no LAN address)");
            return;
        }
        let found = discover(Duration::from_secs(3)).await;
        let Some(room) = found.iter().find(|r| r.port == host.port) else {
            eprintln!("SKIP advertised_room_is_discovered: multicast did not loop back ({found:?})");
            return;
        };
        assert_eq!(room.name, "发现我.test", "the room property keeps the full name (dots included)");
        assert!(room.addrs.iter().any(IpAddr::is_ipv4), "at least one IPv4 address");
        assert!(room.addrs.iter().any(|a| host.addrs.contains(a)), "{room:?} vs {:?}", host.addrs);
    }
}
