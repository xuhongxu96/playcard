//! Tauri shell: a thin bridge between the web UI and the Rust crates.
//!
//! - LAN hosting: `host_start` / `host_send` / `host_stop` run a `pc-net`
//!   host in this process; server messages for the local player are emitted
//!   as `host-msg` events. Guests get the embedded web client over HTTP.
//! - Discovery: `discover_rooms` browses mDNS.
//! - Language models: requests go out from Rust (no browser CORS limits);
//!   API keys are kept in the OS keychain on desktop.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use pc_llm::{LlmProfile, LlmTurn};
use pc_net::{discover, start_host, DiscoveredRoom, HostConfig, HostHandle, LocalSender, Profiles};
use pc_protocol::ClientMsg;
use pc_room::BotJob;
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, State};

struct Hosting {
    handle: HostHandle,
    local: LocalSender,
}

struct AppState {
    host: Mutex<Option<Hosting>>,
    profiles: Profiles,
}

#[derive(Serialize)]
struct HostInfo {
    port: u16,
    token: String,
    urls: Vec<String>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
async fn host_start(app: AppHandle, state: State<'_, AppState>, name: String) -> Result<HostInfo, String> {
    if let Some(old) = state.host.lock().unwrap().take() {
        old.handle.stop();
    }
    let mut cfg = HostConfig::new(name);
    cfg.port = 7878;
    cfg.profiles = state.profiles.clone();
    let resolver = app.asset_resolver();
    cfg.assets = Some(Arc::new(move |path: &str| {
        resolver.get(path.to_string()).map(|a| (a.bytes().to_vec(), a.mime_type().to_string()))
    }));
    // Fall back to any free port if 7878 is taken.
    let handle = match start_host(cfg.clone()).await {
        Ok(h) => h,
        Err(_) => {
            cfg.port = 0;
            start_host(cfg).await.map_err(err)?
        }
    };
    let mut local = handle.local_client();
    let sender = local.sender();
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(msg) = local.rx.recv().await {
            let _ = app2.emit("host-msg", msg);
        }
    });
    let info = HostInfo { port: handle.port, token: handle.token.clone(), urls: handle.urls() };
    *state.host.lock().unwrap() = Some(Hosting { handle, local: sender });
    Ok(info)
}

#[tauri::command]
fn host_send(state: State<'_, AppState>, msg: ClientMsg) -> Result<(), String> {
    let guard = state.host.lock().unwrap();
    let hosting = guard.as_ref().ok_or("not hosting")?;
    hosting.local.send(msg);
    Ok(())
}

#[tauri::command]
fn host_stop(state: State<'_, AppState>) {
    if let Some(h) = state.host.lock().unwrap().take() {
        h.handle.stop();
    }
}

#[tauri::command]
async fn discover_rooms() -> Vec<DiscoveredRoom> {
    discover(Duration::from_secs(3)).await
}

#[tauri::command]
async fn llm_decide(profile: LlmProfile, job: BotJob) -> Result<Value, String> {
    let plugin = pc_games::plugin(&job.game).ok_or("unknown game")?;
    let Some(ctx) = plugin.llm_context(&job.view, job.seat).map_err(err)? else {
        // A "ready for the next hand" phase has no model decision to make.
        let action = pc_room::run_local_bot(&job, job.job.wrapping_mul(0x9e37_79b9));
        return Ok(serde_json::json!({"action": action, "summary": null}));
    };
    let (action, choice) = pc_llm::decide_with_memory(&profile, &ctx, &job.memory, Some(&job.session))
        .await
        .map_err(err)?;
    let summary = pc_llm::decision_summary(&ctx, &choice);
    Ok(serde_json::json!({"action": action, "summary": summary}))
}

#[tauri::command]
async fn llm_explain(
    profile: LlmProfile,
    game: String,
    view: Value,
    seat: u8,
    question: String,
    history: Vec<LlmTurn>,
    session: Option<String>,
) -> Result<String, String> {
    let plugin = pc_games::plugin(&game).ok_or("unknown game")?;
    let ctx = plugin.llm_context(&view, seat).map_err(err)?.ok_or("现在无需决策")?;
    pc_llm::explain_with_history(&profile, &ctx, &question, &history, session.as_deref())
        .await
        .map_err(err)
}

#[tauri::command]
async fn llm_list_models(profile: LlmProfile) -> Result<Vec<String>, String> {
    pc_llm::list_models(&profile).await.map_err(err)
}

// -- profile storage ---------------------------------------------------------

const KEYRING_SERVICE: &str = "app.playcard.cards";

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn store_key(id: &str, key: &str) {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, id) {
        let _ = if key.is_empty() { entry.delete_credential() } else { entry.set_password(key) };
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn load_key(id: &str) -> String {
    keyring::Entry::new(KEYRING_SERVICE, id).and_then(|e| e.get_password()).unwrap_or_default()
}

// Mobile: keys stay in the app's private data directory (sandboxed per app).
#[cfg(any(target_os = "android", target_os = "ios"))]
fn store_key(_id: &str, _key: &str) {}
#[cfg(any(target_os = "android", target_os = "ios"))]
fn load_key(_id: &str) -> String {
    String::new()
}

const MOBILE: bool = cfg!(any(target_os = "android", target_os = "ios"));

fn profiles_path(app: &AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("llm-profiles.json"))
}

#[tauri::command]
fn llm_set_profiles(app: AppHandle, state: State<'_, AppState>, profiles: Vec<LlmProfile>) -> Result<(), String> {
    let mut on_disk = profiles.clone();
    for p in &mut on_disk {
        if !MOBILE {
            store_key(&p.id, &p.api_key);
            p.api_key.clear();
        }
    }
    if let Some(path) = profiles_path(&app) {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(err)?;
        }
        std::fs::write(&path, serde_json::to_vec_pretty(&on_disk).unwrap()).map_err(err)?;
    }
    *state.profiles.write().unwrap() = profiles.into_iter().map(|p| (p.id.clone(), p)).collect();
    Ok(())
}

fn read_profiles(app: &AppHandle) -> Vec<LlmProfile> {
    let Some(path) = profiles_path(app) else { return vec![] };
    let Ok(bytes) = std::fs::read(path) else { return vec![] };
    let mut list: Vec<LlmProfile> = serde_json::from_slice(&bytes).unwrap_or_default();
    for p in &mut list {
        if !MOBILE {
            p.api_key = load_key(&p.id);
        }
    }
    list
}

#[tauri::command]
fn llm_get_profiles(state: State<'_, AppState>) -> Vec<LlmProfile> {
    state.profiles.read().unwrap().values().cloned().collect()
}

/// iOS sizes a Tauri webview from the window's safe area, then adds it at the
/// top-left of the window. That leaves a dead strip above the home indicator
/// and lets WKWebView add its own safe-area content inset. Make the webview fill
/// the whole window and handle safe areas in CSS instead (`env(safe-area-inset-*)`).
#[cfg(target_os = "ios")]
fn fix_ios_webview(app: &tauri::AppHandle) {
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSRect;
    use objc2_ui_kit::{UIScrollView, UIScrollViewContentInsetAdjustmentBehavior};

    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.with_webview(|platform| {
        let webview = platform.inner() as *mut AnyObject;
        if webview.is_null() {
            return;
        }
        unsafe {
            let parent: *mut AnyObject = objc2::msg_send![webview, superview];
            if !parent.is_null() {
                let bounds: NSRect = objc2::msg_send![parent, bounds];
                let _: () = objc2::msg_send![webview, setFrame: bounds];
            }
            let scroll: *mut UIScrollView = objc2::msg_send![webview, scrollView];
            if !scroll.is_null() {
                (*scroll).setContentInsetAdjustmentBehavior(UIScrollViewContentInsetAdjustmentBehavior::Never);
            }
        }
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_multicast::init())
        .setup(|app| {
            #[cfg(target_os = "ios")]
            {
                // The first layout pass may still use the safe-area frame; reapply
                // once the window has been attached and sized.
                fix_ios_webview(app.handle());
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    let h = handle.clone();
                    let _ = handle.run_on_main_thread(move || fix_ios_webview(&h));
                });
            }
            let profiles: HashMap<String, LlmProfile> =
                read_profiles(app.handle()).into_iter().map(|p| (p.id.clone(), p)).collect();
            app.manage(AppState { host: Mutex::new(None), profiles: Arc::new(RwLock::new(profiles)) });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            host_start,
            host_send,
            host_stop,
            discover_rooms,
            llm_decide,
            llm_explain,
            llm_list_models,
            llm_set_profiles,
            llm_get_profiles,
        ])
        .run(tauri::generate_context!())
        .expect("error while running PlayCard");
}
