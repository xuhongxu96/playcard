//! Language-model players.
//!
//! Two provider kinds cover everything:
//! - [`ProviderKind::Anthropic`]: Claude via the Messages API (raw HTTP; there is
//!   no official Rust SDK).
//! - [`ProviderKind::OpenAiCompatible`]: any `/chat/completions` endpoint —
//!   OpenAI, DeepSeek, OpenCode Go, or a custom base URL.
//!
//! The model gets the rules primer, a description of the situation and a
//! numbered list of legal options, and answers with a JSON object naming one.
//! Callers fall back to a local bot on any error.

use pc_core::LlmContext;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use ts_rs::TS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum ProviderKind {
    Anthropic,
    OpenAiCompatible,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct LlmProfile {
    pub id: String,
    pub name: String,
    pub kind: ProviderKind,
    /// For OpenAI-compatible providers this includes the version prefix
    /// (e.g. `https://api.openai.com/v1`); requests go to `{base}/chat/completions`.
    pub base_url: String,
    pub model: String,
    #[serde(default)]
    pub api_key: String,
    /// Claude only: `low` keeps per-move latency down.
    #[serde(default)]
    pub effort: Option<String>,
    /// Claude only: required for API keys not scoped to a workspace.
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

fn default_timeout() -> u64 {
    45
}

/// Built-in presets (without keys). Model names for OpenAI-compatible
/// providers change often; the UI can refresh them with [`list_models`].
pub fn presets() -> Vec<LlmProfile> {
    let p = |id: &str, name: &str, kind, base: &str, model: &str, effort: Option<&str>| LlmProfile {
        id: id.into(),
        name: name.into(),
        kind,
        base_url: base.into(),
        model: model.into(),
        api_key: String::new(),
        effort: effort.map(Into::into),
        workspace_id: None,
        timeout_secs: default_timeout(),
    };
    vec![
        p("claude", "Claude", ProviderKind::Anthropic, "https://api.anthropic.com", "claude-opus-5-5", Some("low")),
        p("deepseek", "DeepSeek", ProviderKind::OpenAiCompatible, "https://api.deepseek.com", "deepseek-flash", None),
        p("openai", "OpenAI", ProviderKind::OpenAiCompatible, "https://api.openai.com/v1", "", None),
        p("opencode-go", "OpenCode Go", ProviderKind::OpenAiCompatible, "https://opencode.ai/zen/go/v1", "", None),
        p("custom", "自定义 (OpenAI 兼容)", ProviderKind::OpenAiCompatible, "http://localhost:11434/v1", "", None),
    ]
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("network: {0}")]
    Network(String),
    #[error("HTTP {status}: {body}")]
    Http { status: u16, body: String },
    #[error("model declined the request")]
    Refusal,
    #[error("could not parse a choice from: {0}")]
    Unparseable(String),
    #[error("profile is missing {0}")]
    Config(&'static str),
}

impl From<reqwest::Error> for LlmError {
    fn from(e: reqwest::Error) -> Self {
        LlmError::Network(e.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub index: usize,
    pub reason: String,
}

const SYSTEM: &str = "你是一名冷静、精于计算的顶级牌手，在线上牌局中为自己的座位做决定。\
仔细阅读规则与局面，权衡记牌、对手剩余牌数与队友配合，然后从给定的编号选项中选择最好的一个。\
只输出一个 JSON 对象，例如 {\"choice\": 3, \"reason\": \"一句中文理由\"}，不要输出其他内容。";

pub fn prompt(ctx: &LlmContext) -> String {
    let mut s = format!("规则：\n{}\n\n局面：\n{}\n\n可选动作：\n", ctx.rules, ctx.situation);
    for (i, o) in ctx.options.iter().enumerate() {
        s.push_str(&format!("{i}. {}\n", o.label));
    }
    s.push_str("\n请选择一个编号。");
    s
}

fn client(profile: &LlmProfile) -> Result<reqwest::Client, LlmError> {
    let builder = reqwest::Client::builder();
    #[cfg(not(target_arch = "wasm32"))]
    let builder = builder.timeout(std::time::Duration::from_secs(profile.timeout_secs.max(5)));
    let _ = profile;
    Ok(builder.build()?)
}

async fn check(resp: reqwest::Response) -> Result<Value, LlmError> {
    let status = resp.status();
    if !status.is_success() {
        let body: String = resp.text().await.unwrap_or_default().chars().take(500).collect();
        return Err(LlmError::Http { status: status.as_u16(), body });
    }
    Ok(resp.json().await?)
}

/// One completion: system + user prompt → text.
pub async fn complete(profile: &LlmProfile, system: &str, user: &str, max_tokens: u32) -> Result<String, LlmError> {
    if profile.api_key.is_empty() && profile.kind == ProviderKind::Anthropic {
        return Err(LlmError::Config("api key"));
    }
    if profile.model.is_empty() {
        return Err(LlmError::Config("model"));
    }
    let http = client(profile)?;
    let base = profile.base_url.trim_end_matches('/');
    match profile.kind {
        ProviderKind::Anthropic => {
            let mut body = json!({
                "model": profile.model,
                "max_tokens": max_tokens,
                "system": system,
                "messages": [{"role": "user", "content": user}],
                // Re-run declined requests on Anthropic's recommended fallback model.
                "fallbacks": "default",
            });
            if let Some(effort) = &profile.effort {
                body["output_config"] = json!({ "effort": effort });
            }
            let mut req = http.post(format!("{base}/v1/messages"));
            if let Some(ws) = profile.workspace_id.as_deref().filter(|w| !w.is_empty()) {
                req = req.header("anthropic-workspace-id", ws);
            }
            let resp = req
                .header("x-api-key", &profile.api_key)
                .header("anthropic-version", "2026-10-21")
                .header("anthropic-beta", "server-side-fallback-2026-07-01")
                // Needed when called straight from a browser (web build).
                .header("anthropic-dangerous-direct-browser-access", "true")
                .json(&body)
                .send()
                .await?;
            let v = check(resp).await?;
            if v["stop_reason"] == "refusal" {
                return Err(LlmError::Refusal);
            }
            let text: String = v["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|b| b["type"] == "text")
                .filter_map(|b| b["text"].as_str())
                .collect();
            Ok(text)
        }
        ProviderKind::OpenAiCompatible => {
            let body = json!({
                "model": profile.model,
                "max_tokens": max_tokens,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user},
                ],
            });
            let mut req = http.post(format!("{base}/chat/completions")).json(&body);
            if !profile.api_key.is_empty() {
                req = req.bearer_auth(&profile.api_key);
            }
            let v = check(req.send().await?).await?;
            Ok(v["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_string())
        }
    }
}

/// Extract `{"choice": n, "reason": ".."}` from free-form model output.
pub fn parse_choice(text: &str, options: usize) -> Result<Choice, LlmError> {
    let bad = || LlmError::Unparseable(text.chars().take(200).collect());
    // Try each `{...}` span (models sometimes wrap JSON in prose or code fences).
    let mut start = None;
    let mut depth = 0;
    for (i, ch) in text.char_indices() {
        match ch {
            '{' => {
                if depth == 0 {
                    start = Some(i);
                }
                depth += 1;
            }
            '}' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    if let Some(s) = start {
                        if let Ok(v) = serde_json::from_str::<Value>(&text[s..=i]) {
                            let idx = v["choice"].as_u64().or_else(|| v["choice"].as_str().and_then(|s| s.trim().parse().ok()));
                            if let Some(idx) = idx.map(|n| n as usize).filter(|&n| n < options) {
                                let reason = v["reason"].as_str().unwrap_or_default().to_string();
                                return Ok(Choice { index: idx, reason });
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Last resort: the first standalone number in range.
    text.split(|c: char| !c.is_ascii_digit())
        .filter_map(|t| t.parse::<usize>().ok())
        .find(|&n| n < options)
        .map(|index| Choice { index, reason: String::new() })
        .ok_or_else(bad)
}

/// Ask the model to pick one of `ctx.options`. Returns the chosen action.
pub async fn decide(profile: &LlmProfile, ctx: &LlmContext) -> Result<(Value, Choice), LlmError> {
    if ctx.options.len() == 1 {
        return Ok((ctx.options[0].action.clone(), Choice { index: 0, reason: "唯一选择".into() }));
    }
    let text = complete(profile, SYSTEM, &prompt(ctx), 4096).await?;
    let choice = parse_choice(&text, ctx.options.len())?;
    Ok((ctx.options[choice.index].action.clone(), choice))
}

/// Free-form coaching: explain the situation / review a hand.
pub async fn explain(profile: &LlmProfile, ctx: &LlmContext, question: &str) -> Result<String, LlmError> {
    let system = "你是一名耐心的牌类教练。用简洁的中文回答，给出具体建议与理由，不超过200字。";
    let user = format!("{}\n\n玩家的问题：{question}", prompt(ctx));
    complete(profile, system, &user, 4096).await
}

/// Model ids offered by an OpenAI-compatible provider (`GET {base}/models`).
pub async fn list_models(profile: &LlmProfile) -> Result<Vec<String>, LlmError> {
    let http = client(profile)?;
    let base = profile.base_url.trim_end_matches('/');
    let v = match profile.kind {
        ProviderKind::OpenAiCompatible => {
            let mut req = http.get(format!("{base}/models"));
            if !profile.api_key.is_empty() {
                req = req.bearer_auth(&profile.api_key);
            }
            check(req.send().await?).await?
        }
        ProviderKind::Anthropic => {
            let mut req = http.get(format!("{base}/v1/models"));
            if let Some(ws) = profile.workspace_id.as_deref().filter(|w| !w.is_empty()) {
                req = req.header("anthropic-workspace-id", ws);
            }
            let req = req
                .header("x-api-key", &profile.api_key)
                .header("anthropic-version", "2026-10-21")
                .header("anthropic-dangerous-direct-browser-access", "true");
            check(req.send().await?).await?
        }
    };
    Ok(v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["id"].as_str().map(String::from))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::LlmOption;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn parses_choices_robustly() {
        assert_eq!(parse_choice(r#"{"choice": 2, "reason": "x"}"#, 5).unwrap().index, 2);
        assert_eq!(parse_choice("```json\n{\"choice\":\"1\"}\n```", 5).unwrap().index, 1);
        assert_eq!(parse_choice("I pick option 3.", 5).unwrap().index, 3);
        assert!(parse_choice(r#"{"choice": 9}"#, 5).is_err());
    }

    /// A fake HTTP server answering every request with `status` and `body`;
    /// it records each raw request (headers and body) for inspection.
    struct Fake {
        root: String,
        requests: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    impl Fake {
        fn request(&self, i: usize) -> String {
            self.requests.lock().unwrap()[i].clone()
        }
        fn count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    async fn fake(status: u16, body: impl Into<String>) -> Fake {
        let body: String = body.into();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                // Read headers, then as much body as content-length says.
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break None;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break Some(p + 4);
                    }
                };
                let Some(head_end) = head_end else { continue };
                let head = String::from_utf8_lossy(&buf[..head_end]).to_lowercase();
                let len: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while buf.len() < head_end + len {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                log.lock().unwrap().push(String::from_utf8_lossy(&buf).into_owned());
                let resp = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        Fake { root: format!("http://{addr}"), requests }
    }

    /// The JSON body of a recorded request.
    fn body_of(req: &str) -> Value {
        serde_json::from_str(&req[req.find("\r\n\r\n").unwrap() + 4..]).unwrap()
    }

    fn ctx(n: usize) -> LlmContext {
        LlmContext {
            rules: "规则R".into(),
            situation: "局面S".into(),
            options: (0..n).map(|i| LlmOption { label: format!("opt{i}"), action: json!({"i": i}) }).collect(),
        }
    }

    fn claude(root: &str) -> LlmProfile {
        LlmProfile { base_url: format!("{root}/"), api_key: "sk-test".into(), ..presets()[0].clone() }
    }

    fn openai(root: &str) -> LlmProfile {
        LlmProfile { base_url: format!("{root}/v1"), model: "m".into(), ..presets()[2].clone() }
    }

    #[tokio::test]
    async fn openai_compatible_roundtrip() {
        let server = fake(200, r#"{"choices":[{"message":{"content":"{\"choice\": 1, \"reason\": \"留大牌\"}"}}]}"#).await;
        let profile = LlmProfile { base_url: format!("{}/v1", server.root), model: "test".into(), ..presets()[1].clone() };
        let ctx = LlmContext {
            rules: "r".into(),
            situation: "s".into(),
            options: vec![
                LlmOption { label: "pass".into(), action: json!({"type": "pass"}) },
                LlmOption { label: "play".into(), action: json!({"type": "play"}) },
            ],
        };
        let (action, choice) = decide(&profile, &ctx).await.unwrap();
        assert_eq!(action, json!({"type": "play"}));
        assert_eq!(choice.reason, "留大牌");
    }

    #[tokio::test]
    async fn openai_compatible_request_shape() {
        let server = fake(200, r#"{"choices":[{"message":{"content":"2"}}]}"#).await;
        // Without a key: no Authorization header (local servers such as Ollama).
        let (action, choice) = decide(&openai(&server.root), &ctx(3)).await.unwrap();
        assert_eq!((action, choice.index, choice.reason.as_str()), (json!({"i": 2}), 2, ""));
        let req = server.request(0);
        assert!(req.starts_with("POST /v1/chat/completions "), "{req}");
        assert!(!req.to_lowercase().contains("authorization:"));
        let body = body_of(&req);
        assert_eq!(body["model"], "m");
        assert_eq!(body["max_tokens"], 4096);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][0]["content"], SYSTEM);
        assert_eq!(body["messages"][1]["content"], prompt(&ctx(3)));
        // With a key: bearer auth.
        let profile = LlmProfile { api_key: "k1".into(), ..openai(&server.root) };
        decide(&profile, &ctx(3)).await.unwrap();
        assert!(server.request(1).to_lowercase().contains("authorization: bearer k1"));
        // A reply without content parses as nothing.
        let empty = fake(200, r#"{"choices":[]}"#).await;
        assert!(matches!(decide(&openai(&empty.root), &ctx(3)).await, Err(LlmError::Unparseable(t)) if t.is_empty()));
    }

    #[tokio::test]
    async fn anthropic_text_blocks_are_joined_and_thinking_ignored() {
        let reply = json!({
            "stop_reason": "end_turn",
            "content": [
                {"type": "thinking", "thinking": "{\"choice\": 0}"},
                {"type": "text", "text": "{\"choice\": 1, "},
                {"type": "text", "text": "\"reason\": \"稳\"}"},
            ],
        });
        let server = fake(200, reply.to_string()).await;
        let (action, choice) = decide(&claude(&server.root), &ctx(3)).await.unwrap();
        assert_eq!(action, json!({"i": 1}));
        assert_eq!(choice.reason, "稳");
        let req = server.request(0);
        let lower = req.to_lowercase();
        assert!(req.starts_with("POST /v1/messages "), "trailing slash in base is trimmed: {req}");
        assert!(lower.contains("x-api-key: sk-test"));
        assert!(lower.contains("anthropic-version: 2026-10-21"));
        assert!(lower.contains("anthropic-dangerous-direct-browser-access: true"));
        assert!(!lower.contains("anthropic-workspace-id"), "no workspace header unless configured");
        let body = body_of(&req);
        assert_eq!(body["model"], presets()[0].model);
        assert_eq!(body["system"], SYSTEM);
        assert_eq!(body["output_config"], json!({"effort": "low"}));
        assert_eq!(body["messages"], json!([{"role": "user", "content": prompt(&ctx(3))}]));

        // Workspace header when set (an empty one counts as unset); no effort → no output_config.
        let profile = LlmProfile { workspace_id: Some("ws-1".into()), effort: None, ..claude(&server.root) };
        complete(&profile, "s", "u", 10).await.unwrap();
        let req = server.request(1);
        assert!(req.to_lowercase().contains("anthropic-workspace-id: ws-1"));
        assert!(body_of(&req).get("output_config").is_none());
        let profile = LlmProfile { workspace_id: Some(String::new()), ..claude(&server.root) };
        complete(&profile, "s", "u", 10).await.unwrap();
        assert!(!server.request(2).to_lowercase().contains("anthropic-workspace-id"));
    }

    #[tokio::test]
    async fn anthropic_refusal_and_errors() {
        let server = fake(200, json!({"stop_reason": "refusal", "content": []}).to_string()).await;
        assert!(matches!(decide(&claude(&server.root), &ctx(2)).await, Err(LlmError::Refusal)));

        let long = "e".repeat(2000);
        let server = fake(529, long).await;
        match complete(&claude(&server.root), "s", "u", 1).await {
            Err(LlmError::Http { status: 529, body }) => assert_eq!(body.len(), 500, "error bodies are truncated"),
            other => panic!("{other:?}"),
        }
        let server = fake(401, "{\"error\":\"bad key\"}").await;
        let e = list_models(&claude(&server.root)).await.unwrap_err();
        assert_eq!(e.to_string(), "HTTP 401: {\"error\":\"bad key\"}");

        // A success status whose body is not JSON.
        let server = fake(200, "not json").await;
        assert!(matches!(complete(&claude(&server.root), "s", "u", 1).await, Err(LlmError::Network(_))));

        // No text at all → nothing to parse.
        let server = fake(200, json!({"content": [{"type": "thinking", "thinking": "hmm"}]}).to_string()).await;
        assert!(matches!(decide(&claude(&server.root), &ctx(2)).await, Err(LlmError::Unparseable(_))));
        let server = fake(200, json!({"content": [{"type": "text", "text": "I cannot decide."}]}).to_string()).await;
        let e = decide(&claude(&server.root), &ctx(2)).await.unwrap_err();
        assert_eq!(e.to_string(), "could not parse a choice from: I cannot decide.");

        // Nothing listening.
        let dead = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let root = format!("http://{}", dead.local_addr().unwrap());
        drop(dead);
        let e = complete(&claude(&root), "s", "u", 1).await.unwrap_err();
        assert!(matches!(e, LlmError::Network(_)) && e.to_string().starts_with("network: "), "{e}");
    }

    #[tokio::test]
    async fn missing_configuration_is_reported_before_any_request() {
        let server = fake(200, "{}").await;
        let no_key = LlmProfile { api_key: String::new(), ..claude(&server.root) };
        let e = complete(&no_key, "s", "u", 1).await.unwrap_err();
        assert!(matches!(e, LlmError::Config("api key")));
        assert_eq!(e.to_string(), "profile is missing api key");
        let no_model = LlmProfile { model: String::new(), ..openai(&server.root) };
        assert!(matches!(complete(&no_model, "s", "u", 1).await, Err(LlmError::Config("model"))));
        let no_model = LlmProfile { model: String::new(), ..claude(&server.root) };
        assert!(matches!(decide(&no_model, &ctx(2)).await, Err(LlmError::Config("model"))));
        assert_eq!(server.count(), 0);
    }

    #[tokio::test]
    async fn a_single_option_needs_no_model() {
        // The profile points nowhere: the call must not even be attempted.
        let profile = LlmProfile { base_url: "http://127.0.0.1:1".into(), api_key: String::new(), ..presets()[0].clone() };
        let (action, choice) = decide(&profile, &ctx(1)).await.unwrap();
        assert_eq!((action, choice.index, choice.reason.as_str()), (json!({"i": 0}), 0, "唯一选择"));
    }

    #[tokio::test]
    async fn explain_sends_the_question_with_the_situation() {
        let server = fake(200, json!({"content": [{"type": "text", "text": "先出对子。"}]}).to_string()).await;
        let text = explain(&claude(&server.root), &ctx(2), "该出什么？").await.unwrap();
        assert_eq!(text, "先出对子。");
        let body = body_of(&server.request(0));
        let user = body["messages"][0]["content"].as_str().unwrap();
        assert!(user.starts_with(&prompt(&ctx(2))) && user.ends_with("玩家的问题：该出什么？"), "{user}");
        assert!(body["system"].as_str().unwrap().contains("教练"));
    }

    #[tokio::test]
    async fn list_models_for_both_kinds() {
        let models = json!({"data": [{"id": "a"}, {"name": "no id"}, {"id": "b"}]}).to_string();
        let server = fake(200, models).await;
        assert_eq!(list_models(&openai(&server.root)).await.unwrap(), ["a", "b"]);
        let req = server.request(0);
        assert!(req.starts_with("GET /v1/models "), "{req}");
        assert!(!req.to_lowercase().contains("authorization:"));
        let keyed = LlmProfile { api_key: "k2".into(), ..openai(&server.root) };
        list_models(&keyed).await.unwrap();
        assert!(server.request(1).to_lowercase().contains("authorization: bearer k2"));

        let profile = LlmProfile { workspace_id: Some("ws".into()), ..claude(&server.root) };
        assert_eq!(list_models(&profile).await.unwrap(), ["a", "b"]);
        let req = server.request(2).to_lowercase();
        assert!(req.starts_with("get /v1/models "), "{req}");
        assert!(req.contains("x-api-key: sk-test") && req.contains("anthropic-workspace-id: ws") && req.contains("anthropic-version"));
        list_models(&claude(&server.root)).await.unwrap();
        assert!(!server.request(3).to_lowercase().contains("anthropic-workspace-id"));

        let server = fake(200, "{}").await;
        assert!(list_models(&openai(&server.root)).await.unwrap().is_empty());
    }

    #[test]
    fn presets_are_sane() {
        let ps = presets();
        let mut ids: Vec<&str> = ps.iter().map(|p| p.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), ps.len(), "unique ids");
        for p in &ps {
            assert!(p.api_key.is_empty(), "{}: presets ship without keys", p.id);
            assert!(p.base_url.starts_with("http"), "{}", p.id);
            assert!(!p.name.is_empty());
            assert_eq!(p.timeout_secs, 45);
            assert_eq!(p.workspace_id, None);
            assert_eq!(p.effort.is_some(), p.kind == ProviderKind::Anthropic, "{}: effort is Claude-only", p.id);
        }
        assert_eq!(ps[0].kind, ProviderKind::Anthropic);
        assert!(ps[1..].iter().all(|p| p.kind == ProviderKind::OpenAiCompatible));
        assert!(ps.iter().filter(|p| p.kind == ProviderKind::OpenAiCompatible).all(|p| !p.base_url.ends_with('/')));
        // Profiles saved by older versions omit the optional fields.
        let p: LlmProfile = serde_json::from_value(json!({
            "id": "x", "name": "X", "kind": "openAiCompatible", "baseUrl": "http://h/v1", "model": "m"
        }))
        .unwrap();
        assert_eq!((p.api_key.as_str(), p.effort, p.workspace_id, p.timeout_secs), ("", None, None, 45));
        assert_eq!(serde_json::to_value(ProviderKind::Anthropic).unwrap(), "anthropic");
    }

    #[test]
    fn prompt_numbers_every_option() {
        let p = prompt(&ctx(3));
        assert!(p.starts_with("规则：\n规则R\n\n局面：\n局面S\n\n可选动作：\n"));
        assert!(p.contains("0. opt0\n1. opt1\n2. opt2\n"));
        assert!(p.ends_with("请选择一个编号。"));
    }

    #[test]
    fn parse_choice_edge_cases() {
        // Prose around JSON, nested objects, a first object that is out of range.
        let c = parse_choice(r#"我想想 {"x": {"y": 1}} 然后 {"choice": 7} 最后 {"choice": 2, "reason": "r"}"#, 3).unwrap();
        assert_eq!((c.index, c.reason.as_str()), (2, "r"));
        // Broken JSON falls back to the first in-range number.
        let c = parse_choice(r#"{"choice": 1,, } so 1"#, 3).unwrap();
        assert_eq!(c.index, 1);
        assert_eq!(parse_choice("} stray brace, pick 0", 2).unwrap().index, 0);
        assert_eq!(parse_choice(r#"{"choice": " 2 "}"#, 3).unwrap().index, 2);
        assert_eq!(parse_choice(r#"{"choice": -1} 9 then 1"#, 3).unwrap().index, 1);
        assert!(matches!(parse_choice("no digits here", 3), Err(LlmError::Unparseable(_))));
        assert!(parse_choice("", 3).is_err());
        assert!(parse_choice("0", 0).is_err(), "no options → nothing is valid");
        let long = "x".repeat(1000);
        let Err(LlmError::Unparseable(t)) = parse_choice(&long, 2) else { panic!() };
        assert_eq!(t.len(), 200, "error text is truncated");
        let e = LlmError::Refusal;
        assert_eq!(e.to_string(), "model declined the request");
    }
}
