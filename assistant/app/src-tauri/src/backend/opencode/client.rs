//! Thin REST client for the opencode v2 HTTP API (`/api/...`).
//!
//! Verified against opencode 2.0.26 (`GET /openapi.json`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{anyhow, Result};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde_json::{json, Value};

use super::events::permission_request;
use super::server::Conn;
use crate::backend::{
    ModelInfo, ModelRef, PermissionReply, PermissionRequest, ProjectRef, SessionSummary, TranscriptItem,
};

const TIMEOUT: Duration = Duration::from_secs(20);

/// A non-2xx answer from opencode.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "opencode: {} ({})", self.message, self.status.as_u16())
    }
}

impl std::error::Error for ApiError {}

pub fn is_not_found(err: &anyhow::Error) -> bool {
    err.downcast_ref::<ApiError>().is_some_and(|e| e.status == StatusCode::NOT_FOUND)
}

#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

#[derive(Deserialize)]
struct SessionInfo {
    id: String,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    model: Option<ModelRef>,
    location: Location,
    time: SessionTime,
    #[serde(default)]
    metadata: Value,
}

#[derive(Deserialize)]
struct Location {
    directory: PathBuf,
}

#[derive(Deserialize)]
struct SessionTime {
    #[serde(default)]
    updated: f64,
}

impl From<SessionInfo> for SessionSummary {
    fn from(s: SessionInfo) -> Self {
        SessionSummary {
            id: s.id,
            title: s.title.filter(|t| !t.trim().is_empty()),
            directory: s.location.directory,
            agent: s.agent,
            // opencode reports a cleared variant as "default".
            model: s.model.map(|m| {
                let variant = m.variant.clone().unwrap_or_default();
                m.with_variant(&variant)
            }),
            updated: s.time.updated as i64,
            metadata: s.metadata,
        }
    }
}

#[derive(Deserialize)]
struct Project {
    id: String,
    canonical: PathBuf,
    #[serde(default)]
    name: Option<String>,
}

pub struct Client<'a> {
    pub http: &'a reqwest::Client,
    pub conn: &'a Conn,
}

impl Client<'_> {
    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let mut req = self.http.request(method, format!("{}{}", self.conn.url, path)).timeout(TIMEOUT);
        if let Some(pw) = &self.conn.password {
            req = req.basic_auth(&self.conn.username, Some(pw));
        }
        req
    }

    /// Requests without a session are scoped with `location[directory]`.
    fn at(req: RequestBuilder, dir: &Path) -> RequestBuilder {
        req.query(&[("location[directory]", dir.to_string_lossy().as_ref())])
    }

    async fn send(req: RequestBuilder) -> Result<Response> {
        let res = req.send().await.map_err(|e| anyhow!("opencode is not reachable: {e}"))?;
        let status = res.status();
        if status.is_success() {
            return Ok(res);
        }
        let body = res.text().await.unwrap_or_default();
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_string))
            .unwrap_or_else(|| body.chars().take(200).collect());
        Err(ApiError { status, message }.into())
    }

    pub async fn list_projects(&self) -> Result<Vec<ProjectRef>> {
        let projects: Vec<Project> = Self::send(self.request(Method::GET, "/api/project")).await?.json().await?;
        Ok(projects
            .into_iter()
            .map(|p| {
                let name = p.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| {
                    p.canonical
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.canonical.to_string_lossy().into_owned())
                });
                ProjectRef { id: p.id, name, directory: p.canonical }
            })
            .collect())
    }

    /// Top-level sessions, newest first. `filter` is `("directory", path)` or `("project", id)`.
    pub async fn list_sessions(&self, filter: (&str, &str)) -> Result<Vec<SessionSummary>> {
        let req = self
            .request(Method::GET, "/api/session")
            .query(&[filter, ("order", "desc"), ("limit", "100"), ("parentID", "null")]);
        let res: Data<Vec<SessionInfo>> = Self::send(req).await?.json().await?;
        Ok(res.data.into_iter().map(Into::into).collect())
    }

    /// Recent top-level sessions of every folder, newest first.
    pub async fn list_all_sessions(&self) -> Result<Vec<SessionSummary>> {
        let req = self.request(Method::GET, "/api/session").query(&[("order", "desc"), ("limit", "200"), ("parentID", "null")]);
        let res: Data<Vec<SessionInfo>> = Self::send(req).await?.json().await?;
        Ok(res.data.into_iter().map(Into::into).collect())
    }

    pub async fn update_session(&self, id: &str, title: Option<&str>, metadata: Option<&Value>) -> Result<()> {
        let mut body = json!({});
        if let Some(title) = title {
            body["title"] = json!(title);
        }
        if let Some(metadata) = metadata {
            body["metadata"] = metadata.clone();
        }
        Self::send(self.request(Method::PATCH, &format!("/api/session/{id}")).json(&body)).await?;
        Ok(())
    }

    pub async fn create_session(
        &self,
        dir: &Path,
        agent: Option<&str>,
        model: Option<&ModelRef>,
        metadata: Option<&Value>,
    ) -> Result<SessionSummary> {
        let mut body = json!({ "location": { "directory": dir } });
        if let Some(metadata) = metadata {
            body["metadata"] = metadata.clone();
        }
        if let Some(agent) = agent {
            body["agent"] = json!(agent);
        }
        if let Some(model) = model {
            body["model"] = json!(model);
        }
        let res: Data<SessionInfo> =
            Self::send(self.request(Method::POST, "/api/session").json(&body)).await?.json().await?;
        Ok(res.data.into())
    }

    pub async fn get_session(&self, id: &str) -> Result<Option<SessionSummary>> {
        match Self::send(self.request(Method::GET, &format!("/api/session/{id}"))).await {
            Ok(res) => {
                let res: Data<SessionInfo> = res.json().await?;
                Ok(Some(res.data.into()))
            }
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn delete_session(&self, id: &str) -> Result<()> {
        Self::send(self.request(Method::DELETE, &format!("/api/session/{id}"))).await?;
        Ok(())
    }

    pub async fn set_agent(&self, id: &str, agent: &str) -> Result<()> {
        Self::send(self.request(Method::POST, &format!("/api/session/{id}/agent")).json(&json!({ "agent": agent })))
            .await?;
        Ok(())
    }

    pub async fn set_model(&self, id: &str, model: &ModelRef) -> Result<()> {
        Self::send(self.request(Method::POST, &format!("/api/session/{id}/model")).json(&json!({ "model": model })))
            .await?;
        Ok(())
    }

    pub async fn list_models(&self, dir: &Path) -> Result<Vec<ModelInfo>> {
        let res: Data<Vec<Value>> =
            Self::send(Self::at(self.request(Method::GET, "/api/model"), dir)).await?.json().await?;
        Ok(res.data.iter().filter_map(agent_model).collect())
    }

    pub async fn default_model(&self, dir: &Path) -> Result<Option<ModelRef>> {
        let res: Data<Option<ModelRef>> =
            Self::send(Self::at(self.request(Method::GET, "/api/model/default"), dir)).await?.json().await?;
        Ok(res.data)
    }

    /// Admit one prompt and schedule the agent loop. Returns as soon as it is accepted.
    pub async fn prompt(&self, id: &str, text: &str) -> Result<()> {
        Self::send(self.request(Method::POST, &format!("/api/session/{id}/prompt")).json(&json!({ "text": text })))
            .await?;
        Ok(())
    }

    /// Send a message with metadata the model does not see. `delivery` is `queue` (after the current work) or
    /// `steer` (before the agent's next model call); OpenCode's default is `steer`.
    pub async fn prompt_with(&self, id: &str, text: &str, metadata: Option<&Value>, delivery: Option<&str>) -> Result<()> {
        let mut body = json!({ "text": text });
        if let Some(metadata) = metadata {
            body["metadata"] = metadata.clone();
        }
        if let Some(delivery) = delivery {
            body["delivery"] = json!(delivery);
        }
        Self::send(self.request(Method::POST, &format!("/api/session/{id}/prompt")).json(&body)).await?;
        Ok(())
    }

    /// Recent top-level sessions of every folder as OpenCode returns them, newest first.
    pub async fn sessions_raw(&self, limit: usize) -> Result<Vec<Value>> {
        let limit = limit.to_string();
        let req = self.request(Method::GET, "/api/session").query(&[("order", "desc"), ("limit", limit.as_str()), ("parentID", "null")]);
        let res: Data<Vec<Value>> = Self::send(req).await?.json().await?;
        Ok(res.data)
    }

    /// One session as OpenCode returns it; None when it does not exist.
    pub async fn session_raw(&self, id: &str) -> Result<Option<Value>> {
        match Self::send(self.request(Method::GET, &format!("/api/session/{id}"))).await {
            Ok(res) => Ok(Some(res.json::<Data<Value>>().await?.data)),
            Err(e) if is_not_found(&e) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// A session's messages as OpenCode returns them, newest first.
    pub async fn messages(&self, id: &str, limit: usize) -> Result<Vec<Value>> {
        let limit = limit.to_string();
        let req = self
            .request(Method::GET, &format!("/api/session/{id}/message"))
            .query(&[("order", "desc"), ("limit", limit.as_str())]);
        let res: Data<Vec<Value>> = Self::send(req).await?.json().await?;
        Ok(res.data)
    }

    pub async fn interrupt(&self, id: &str) -> Result<()> {
        Self::send(self.request(Method::POST, &format!("/api/session/{id}/interrupt"))).await?;
        Ok(())
    }

    /// Sessions absent from `/api/session/active` are idle.
    pub async fn is_active(&self, id: &str) -> Result<bool> {
        let res: Data<Value> = Self::send(self.request(Method::GET, "/api/session/active")).await?.json().await?;
        Ok(res.data.get(id).is_some())
    }

    /// IDs of the sessions that are running a turn now.
    pub async fn active_session_ids(&self) -> Result<Vec<String>> {
        let res: Data<Value> = Self::send(self.request(Method::GET, "/api/session/active")).await?.json().await?;
        Ok(res.data.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default())
    }

    /// The text of the newest assistant message of the latest turn.
    pub async fn last_assistant_text(&self, id: &str) -> Result<String> {
        let req = self
            .request(Method::GET, &format!("/api/session/{id}/message"))
            .query(&[("order", "desc"), ("limit", "30")]);
        let res: Data<Vec<Value>> = Self::send(req).await?.json().await?;
        last_assistant_text(&res.data)
    }

    pub async fn transcript(&self, id: &str) -> Result<Vec<TranscriptItem>> {
        let req = self
            .request(Method::GET, &format!("/api/session/{id}/message"))
            .query(&[("order", "desc"), ("limit", "120")]);
        let res: Data<Vec<Value>> = Self::send(req).await?.json().await?;
        Ok(transcript_items(&res.data))
    }

    pub async fn pending_permissions(&self, id: &str) -> Result<Vec<PermissionRequest>> {
        let res: Data<Vec<Value>> =
            Self::send(self.request(Method::GET, &format!("/api/session/{id}/permission"))).await?.json().await?;
        Ok(res.data.iter().filter_map(permission_request).collect())
    }

    pub async fn reply_permission(&self, id: &str, req_id: &str, reply: PermissionReply) -> Result<()> {
        let decision = match reply {
            PermissionReply::Once => "once",
            PermissionReply::Always => "always",
            PermissionReply::Reject => "reject",
        };
        let path = format!("/api/session/{id}/permission/{req_id}/reply");
        Self::send(self.request(Method::POST, &path).json(&json!({ "decision": decision }))).await?;
        Ok(())
    }

    /// Name and status ("connected", "failed", …) of each MCP server for `dir`.
    pub async fn list_mcp(&self, dir: &Path) -> Result<Vec<(String, String)>> {
        let res: Data<Vec<Value>> =
            Self::send(Self::at(self.request(Method::GET, "/api/mcp"), dir)).await?.json().await?;
        Ok(res
            .data
            .iter()
            .filter_map(|m| {
                let name = m.get("name")?.as_str()?.to_string();
                let status = m.pointer("/status/status").and_then(Value::as_str).unwrap_or("unknown").to_string();
                Some((name, status))
            })
            .collect())
    }

    pub async fn list_agents(&self, dir: &Path) -> Result<Vec<String>> {
        // opencode always has built-in agents. While it is still building the
        // instance for a directory the list is empty, so wait for it to fill.
        let mut agents = Vec::new();
        for attempt in 0..20 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            let res: Data<Vec<Value>> =
                Self::send(Self::at(self.request(Method::GET, "/api/agent"), dir)).await?.json().await?;
            agents = primary_agents(&res.data);
            if !agents.is_empty() {
                break;
            }
        }
        Ok(agents)
    }

    /// The folders OpenCode has loaded right now.
    pub async fn loaded_locations(&self) -> Result<Vec<PathBuf>> {
        let res: Value = Self::send(self.request(Method::GET, "/api/debug/location")).await?.json().await?;
        let list = res.get("data").unwrap_or(&res).as_array().cloned().unwrap_or_default();
        Ok(list.iter().filter_map(|l| l.get("directory").and_then(Value::as_str)).map(PathBuf::from).collect())
    }

    /// Start an MCP server again in one folder, after it stopped or failed.
    pub async fn connect_mcp(&self, dir: &Path, name: &str) -> Result<()> {
        Self::send(Self::at(self.request(Method::POST, &format!("/api/experimental/mcp/{name}/connect")), dir)).await?;
        Ok(())
    }

    /// Drop the cached instance for one directory so its config is re-read.
    pub async fn evict_location(&self, dir: &Path) -> Result<()> {
        Self::send(Self::at(self.request(Method::DELETE, "/api/debug/location"), dir)).await?;
        Ok(())
    }

    /// A single-use link that signs a browser into the web UI.
    pub async fn pair_url(&self) -> Result<String> {
        let res: Value = Self::send(self.request(Method::POST, "/api/pair")).await?.json().await?;
        let code = res.get("code").and_then(Value::as_str).ok_or_else(|| anyhow!("no pairing code returned"))?;
        Ok(format!("{}/auth/connect/{code}", self.conn.url))
    }
}

fn assistant_text(message: &Value) -> String {
    message
        .get("content")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n")
        })
        .unwrap_or_default()
}

/// `messages` is newest first; the result is oldest first.
pub fn transcript_items(messages: &[Value]) -> Vec<TranscriptItem> {
    let mut items: Vec<TranscriptItem> = messages
        .iter()
        .filter_map(|message| {
            let time = message.get("time").and_then(|t| t.get("created")).and_then(Value::as_f64).unwrap_or(0.0) as i64;
            let (user, text) = match message.get("type").and_then(Value::as_str)? {
                "user" => (true, message.get("text").and_then(Value::as_str).unwrap_or_default().trim().to_string()),
                "assistant" => (false, assistant_text(message)),
                _ => return None,
            };
            (!text.is_empty()).then_some(TranscriptItem { user, text, time })
        })
        .collect();
    items.reverse();
    items
}

/// Keep the models an agent can run on: enabled, not deprecated, text out, tool use.
pub fn agent_model(model: &Value) -> Option<ModelInfo> {
    let flag = |v: &Value, key: &str| v.get(key).and_then(Value::as_bool).unwrap_or(false);
    let caps = model.get("capabilities")?;
    let text_out = caps.get("output")?.as_array()?.iter().any(|o| o.as_str() == Some("text"));
    let deprecated = model.get("status").and_then(Value::as_str) == Some("deprecated");
    if !flag(model, "enabled") || !flag(caps, "tools") || !text_out || deprecated {
        return None;
    }
    let id = model.get("id")?.as_str()?;
    let provider = model.get("providerID")?.as_str()?;
    Some(ModelInfo {
        key: format!("{provider}/{id}"),
        name: model.get("name").and_then(Value::as_str).unwrap_or(id).to_string(),
        provider: provider.to_string(),
        variants: model
            .get("variants")
            .and_then(Value::as_array)
            .map(|v| v.iter().filter_map(|x| x.get("id")?.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
    })
}

/// `messages` is newest first. Walk back to the latest user message and return
/// the newest assistant text found on the way.
pub fn last_assistant_text(messages: &[Value]) -> Result<String> {
    let mut error: Option<String> = None;
    for message in messages {
        match message.get("type").and_then(Value::as_str) {
            Some("user") => break,
            Some("assistant") => {
                let text = assistant_text(message);
                if !text.is_empty() {
                    return Ok(text);
                }
                if error.is_none() {
                    error = message
                        .get("error")
                        .and_then(|e| e.get("message"))
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
            }
            _ => {}
        }
    }
    match error {
        Some(e) => Err(anyhow!("the agent failed: {e}")),
        None => Err(anyhow!("the agent finished without a text answer")),
    }
}

/// `messages` is newest first. The latest turn: the newest user message, the agent's newest text after it, and
/// the agent's error if it failed.
pub fn turn_info(messages: &[Value]) -> crate::backend::TurnInfo {
    let mut info = crate::backend::TurnInfo::default();
    for message in messages {
        match message.get("type").and_then(Value::as_str) {
            Some("user") => {
                info.from = message.pointer("/metadata/jarvis/from").and_then(Value::as_str).map(str::to_string);
                break;
            }
            Some("assistant") => {
                let text = assistant_text(message);
                if info.reply.is_none() && !text.is_empty() {
                    info.reply = Some(text);
                }
                if info.error.is_none() {
                    info.error = message.pointer("/error/message").and_then(Value::as_str).map(str::to_string);
                }
            }
            _ => {}
        }
    }
    info
}

/// Only visible agents that can lead a session belong in the selector.
fn primary_agents(agents: &[Value]) -> Vec<String> {
    agents.iter().filter(|a| {
        matches!(a.get("mode").and_then(Value::as_str).unwrap_or("primary"), "primary" | "all")
            && a.get("hidden").and_then(Value::as_bool) != Some(true)
            && a.get("disabled").and_then(Value::as_bool) != Some(true)
    }).filter_map(|a| a.get("id").and_then(Value::as_str)).map(str::to_string).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_only_visible_primary_capable_agents() {
        let agents = serde_json::json!([
            {"id":"build","mode":"primary"}, {"id":"custom","mode":"all"},
            {"id":"default"}, {"id":"explore","mode":"subagent"},
            {"id":"title","mode":"primary","hidden":true},
            {"id":"off","mode":"primary","disabled":true}
        ]);
        assert_eq!(super::primary_agents(agents.as_array().unwrap()), vec!["build", "custom", "default"]);
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn transcript_is_oldest_first_and_text_only() {
        let messages = vec![
            json!({"type":"idle","outcome":"succeeded","time":{"created":5}}),
            json!({"type":"assistant","time":{"created":4},"content":[{"type":"text","text":"Four."}]}),
            json!({"type":"assistant","time":{"created":3},"content":[{"type":"tool","name":"bash"}]}),
            json!({"type":"user","time":{"created":2},"text":"what is two plus two"}),
            json!({"type":"agent-switched","time":{"created":1},"agent":"jarvis"}),
        ];
        assert_eq!(
            transcript_items(&messages),
            vec![
                TranscriptItem { user: true, text: "what is two plus two".into(), time: 2 },
                TranscriptItem { user: false, text: "Four.".into(), time: 4 },
            ]
        );
    }

    #[test]
    fn filters_agent_models() {
        let model = |id: &str, enabled: bool, tools: bool, out: &[&str], status: &str| {
            json!({"id": id, "providerID": "openai", "name": id.to_uppercase(), "enabled": enabled, "status": status,
                   "capabilities": {"tools": tools, "input": ["text"], "output": out}})
        };
        let kept = agent_model(&model("gpt-x", true, true, &["text"], "active")).unwrap();
        assert_eq!((kept.key.as_str(), kept.name.as_str(), kept.provider.as_str()), ("openai/gpt-x", "GPT-X", "openai"));
        assert!(agent_model(&model("embed", true, false, &["text"], "active")).is_none());
        assert!(agent_model(&model("image", true, true, &["image"], "active")).is_none());
        assert!(agent_model(&model("off", false, true, &["text"], "active")).is_none());
        assert!(agent_model(&model("old", true, true, &["text"], "deprecated")).is_none());
        assert!(kept.variants.is_empty());
        let mut thinking = model("gpt-y", true, true, &["text"], "active");
        thinking["variants"] = json!([{"id": "low", "settings": {}}, {"id": "high", "settings": {}}]);
        assert_eq!(agent_model(&thinking).unwrap().variants, ["low", "high"]);
    }

    #[test]
    fn model_ref_keys() {
        let m = ModelRef::parse("openrouter/anthropic/claude").unwrap();
        assert_eq!((m.provider_id.as_str(), m.id.as_str()), ("openrouter", "anthropic/claude"));
        assert_eq!(m.key(), "openrouter/anthropic/claude");
        assert_eq!(ModelRef::parse("nope"), None);
        assert_eq!(ModelRef::parse("/x"), None);
        assert_eq!(serde_json::to_value(&m).unwrap(), json!({"id": "anthropic/claude", "providerID": "openrouter"}));
        let read: ModelRef = serde_json::from_value(json!({"id": "a", "providerID": "p", "variant": "high"})).unwrap();
        assert_eq!((read.key().as_str(), read.variant.as_deref()), ("p/a", Some("high")));
        let high = m.clone().with_variant("high");
        assert_eq!(serde_json::to_value(&high).unwrap()["variant"], "high");
        assert_eq!(m.clone().with_variant(" ").variant, None);
        assert_eq!(m.with_variant("default").variant, None);
    }

    #[test]
    fn picks_newest_assistant_text() {
        let messages = vec![
            json!({"type":"idle","outcome":"succeeded"}),
            json!({"type":"assistant","content":[{"type":"reasoning","text":"hm"},{"type":"text","text":"Done.\n---\nDetails"}]}),
            json!({"type":"assistant","content":[{"type":"text","text":"Let me check."},{"type":"tool","name":"bash"}]}),
            json!({"type":"user","text":"run the tests"}),
            json!({"type":"assistant","content":[{"type":"text","text":"old answer"}]}),
        ];
        assert_eq!(last_assistant_text(&messages).unwrap(), "Done.\n---\nDetails");
    }

    #[test]
    fn skips_tool_only_messages() {
        let messages = vec![
            json!({"type":"assistant","content":[{"type":"tool","name":"bash"}]}),
            json!({"type":"assistant","content":[{"type":"text","text":"Running it now."}]}),
            json!({"type":"user","text":"go"}),
        ];
        assert_eq!(last_assistant_text(&messages).unwrap(), "Running it now.");
    }

    #[test]
    fn turn_info_finds_who_sent_the_latest_turn() {
        let messages = vec![
            json!({"type":"idle","outcome":"succeeded"}),
            json!({"type":"assistant","content":[{"type":"text","text":"Saved docs.md."}]}),
            json!({"type":"assistant","content":[{"type":"tool","name":"write"}]}),
            json!({"type":"user","text":"save it","metadata":{"jarvis":{"from":"ses_chat"}}}),
            json!({"type":"assistant","content":[{"type":"text","text":"older"}]}),
            json!({"type":"user","text":"typed by the user"}),
        ];
        let info = turn_info(&messages);
        assert_eq!(info.from.as_deref(), Some("ses_chat"));
        assert_eq!(info.reply.as_deref(), Some("Saved docs.md."));
        assert_eq!(info.error, None);
        let mine = turn_info(&messages[4..]);
        assert_eq!((mine.from, mine.reply.as_deref()), (None, Some("older")));
        let failed = turn_info(&[json!({"type":"assistant","content":[],"error":{"message":"rate limited"}}), json!({"type":"user","text":"x"})]);
        assert_eq!(failed.error.as_deref(), Some("rate limited"));
    }

    #[test]
    fn never_returns_a_previous_turn() {
        let messages = vec![
            json!({"type":"idle","outcome":"failed"}),
            json!({"type":"user","text":"second"}),
            json!({"type":"assistant","content":[{"type":"text","text":"first answer"}]}),
        ];
        assert!(last_assistant_text(&messages).is_err());
    }

    #[test]
    fn reports_assistant_error() {
        let messages = vec![
            json!({"type":"assistant","content":[],"error":{"type":"provider","message":"rate limited"}}),
            json!({"type":"user","text":"hi"}),
        ];
        let err = last_assistant_text(&messages).unwrap_err().to_string();
        assert!(err.contains("rate limited"), "{err}");
    }
}
