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
use pc_llm::LlmProfile;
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
    mdns: Option<mdns_sd::ServiceDaemon>,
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
            let _ = m.shutdown();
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
    let mdns = if cfg.advertise { discovery::advertise(&cfg.room_name, port, &addrs).ok() } else { None };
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
    let _ = state.tx.send(Cmd::Register(id, out_tx));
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
    let action = match &job.kind {
        SeatKind::Llm { profile, fallback } => {
            let profile = profiles.read().unwrap().get(profile).cloned();
            match llm_action(&job, profile).await {
                Some(a) => a,
                None => local(job.clone(), *fallback).await,
            }
        }
        _ => {
            let level = match job.kind {
                SeatKind::Bot { level } => level,
                _ => Level::Normal,
            };
            local(job.clone(), level).await
        }
    };
    let delay = delay + Duration::from_millis(job.pause_ms as u64);
    let elapsed = started.elapsed();
    if elapsed < delay {
        tokio::time::sleep(delay - elapsed).await;
    }
    let _ = tx.send(Cmd::Input(Input::BotDone { job: job.job, seat: job.seat, action }));
}

async fn local(mut job: BotJob, level: Level) -> serde_json::Value {
    job.kind = SeatKind::Bot { level };
    tokio::task::spawn_blocking(move || run_local_bot(&job, job.job ^ 0x9e37_79b9))
        .await
        .unwrap_or(serde_json::Value::Null)
}

async fn llm_action(job: &BotJob, profile: Option<LlmProfile>) -> Option<serde_json::Value> {
    let profile = profile?;
    let plugin = pc_games::plugin(&job.game)?;
    let ctx = plugin.llm_context(&job.view, job.seat).ok()??;
    match pc_llm::decide(&profile, &ctx).await {
        Ok((action, _)) => Some(action),
        Err(e) => {
            eprintln!("llm seat {}: {e}; falling back to local bot", job.seat);
            None
        }
    }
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
        local.send(ClientMsg::Hello { name: "h".into(), token: Some(host.token.clone()), version: PROTOCOL_VERSION });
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
        local.send(ClientMsg::Hello { name: "房主".into(), token: Some(host.token.clone()), version: PROTOCOL_VERSION });
        local.send(ClientMsg::Configure { game: "zhengshangyou".into(), options: json!({"rounds": 1}), players: 4 });
        local.send(ClientMsg::SetSeat { seat: 0, kind: SeatKind::Bot { level: Level::Normal } });
        local.send(ClientMsg::SetSeat { seat: 1, kind: SeatKind::Human });

        let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}/ws", host.port)).await.unwrap();
        let send = |m: ClientMsg| TMsg::Text(serde_json::to_string(&m).unwrap().into());
        ws.send(send(ClientMsg::Hello { name: "客人".into(), token: None, version: PROTOCOL_VERSION })).await.unwrap();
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
}
