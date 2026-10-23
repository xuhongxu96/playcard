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

    /// A one-shot fake OpenAI-compatible server returning `body`.
    async fn fake_server(body: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16384];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });
        format!("http://{addr}/v1")
    }

    #[tokio::test]
    async fn openai_compatible_roundtrip() {
        let base = fake_server(r#"{"choices":[{"message":{"content":"{\"choice\": 1, \"reason\": \"留大牌\"}"}}]}"#).await;
        let profile = LlmProfile { base_url: base, model: "test".into(), ..presets()[1].clone() };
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
}
