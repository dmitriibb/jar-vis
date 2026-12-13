//! The agent backend abstraction. opencode is the only implementation today;
//! Codex can be added later behind the same trait.

pub mod opencode;

use std::path::{Path, PathBuf};

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::broadcast;

/// Title prefix that marks a Jarvis chat in OpenCode and OpenChamber.
pub const CHAT_PREFIX: &str = "jarvis - ";

/// Session metadata that marks a Jarvis chat. OpenCode keeps it opaque.
pub fn chat_metadata() -> Value {
    json!({ "jarvis": { "role": "chat" } })
}

/// The title a Jarvis chat should have in OpenCode, or None when it already has it.
pub fn prefixed_title(title: &str) -> Option<String> {
    let title = title.trim();
    if title.is_empty() || title.to_lowercase().starts_with(CHAT_PREFIX) {
        return None;
    }
    Some(format!("{CHAT_PREFIX}{title}"))
}

/// The title shown inside Jar-vis, where every chat is a Jarvis chat.
pub fn display_title(title: &str) -> &str {
    let t = title.trim();
    // Compare without the prefix's trailing space, so a bare "jarvis -" is caught after trimming.
    let head = CHAT_PREFIX.trim_end();
    match t.get(..head.len()) {
        Some(h) if h.eq_ignore_ascii_case(head) && (t.len() == head.len() || t[head.len()..].starts_with(' ')) => {
            t[head.len()..].trim_start()
        }
        _ => t,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRef {
    pub id: String,
    pub directory: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSummary {
    pub id: String,
    pub title: Option<String>,
    pub directory: PathBuf,
    pub agent: Option<String>,
    /// The session's model, when one was chosen explicitly.
    pub model: Option<ModelRef>,
    /// Milliseconds since the Unix epoch.
    pub updated: i64,
    /// OpenCode's opaque session metadata; Jarvis keeps its marks under `jarvis`.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub metadata: Value,
}

/// A model, written `provider/id` in the config and the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub id: String,
    #[serde(rename = "providerID")]
    pub provider_id: String,
    /// The model's thinking level (opencode calls it a variant), such as `high`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
}

impl ModelRef {
    /// Parse `provider/id`. Model ids may themselves contain slashes.
    pub fn parse(key: &str) -> Option<ModelRef> {
        let (provider, id) = key.trim().split_once('/')?;
        if provider.is_empty() || id.is_empty() {
            return None;
        }
        Some(ModelRef { id: id.to_string(), provider_id: provider.to_string(), variant: None })
    }

    /// An empty variant, or opencode's "default", means the model's default.
    pub fn with_variant(mut self, variant: &str) -> Self {
        self.variant = Some(variant.trim().to_string()).filter(|v| !v.is_empty() && v != "default");
        self
    }

    pub fn key(&self) -> String {
        format!("{}/{}", self.provider_id, self.id)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    /// `provider/id`.
    pub key: String,
    pub name: String,
    pub provider: String,
    /// Thinking levels the model offers, in opencode's order. Often empty.
    pub variants: Vec<String>,
}

impl SessionSummary {
    pub fn as_ref(&self) -> SessionRef {
        SessionRef { id: self.id.clone(), directory: self.directory.clone() }
    }

    /// Created by Jar-vis for talking to Jarvis. Older chats carry no mark yet; see [`Self::needs_chat_mark`].
    pub fn is_jarvis_chat(&self) -> bool {
        self.metadata.pointer("/jarvis/role").and_then(Value::as_str) == Some("chat")
    }

    /// A chat from before the mark existed: the `jarvis` agent and no Jarvis metadata at all.
    pub fn needs_chat_mark(&self) -> bool {
        self.agent.as_deref() == Some("jarvis") && self.metadata.get("jarvis").is_none()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRef {
    pub id: String,
    pub name: String,
    pub directory: PathBuf,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendInfo {
    pub version: String,
    pub url: String,
}

/// One message of a session, for rebuilding the panel's history.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptItem {
    /// True for the user's side, false for the agent's.
    pub user: bool,
    pub text: String,
    /// Milliseconds since the Unix epoch.
    pub time: i64,
}

/// The latest turn of a session: who started it and what the agent answered.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnInfo {
    /// The Jarvis chat that sent the turn's message, when Jarvis sent it.
    pub from: Option<String>,
    /// The agent's last text in the turn.
    pub reply: Option<String>,
    /// The agent's error, when the turn failed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SessionOpts {
    /// Agent the new session starts with. None keeps the backend's default.
    pub agent: Option<String>,
    /// Model the new session starts with. None keeps the backend's default.
    pub model: Option<ModelRef>,
    /// Session metadata to store with it.
    pub metadata: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PermissionReply {
    Once,
    Always,
    Reject,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRequest {
    pub id: String,
    pub session: String,
    /// What the agent wants to do, e.g. `bash` or `edit`.
    pub kind: String,
    pub title: String,
    pub patterns: Vec<String>,
}

/// Backend events, normalized so the orchestrator does not depend on any one
/// backend's wire format.
#[derive(Debug, Clone, PartialEq)]
pub enum BackendEvent {
    Connected,
    Disconnected,
    SessionBusy { session: String },
    ToolRunning { session: String, tool: String, title: Option<String> },
    TextDelta { session: String, text: String },
    PermissionAsked(PermissionRequest),
    PermissionReplied { session: String, id: String },
    /// The turn finished. `interrupted` is true when it was aborted.
    SessionIdle { session: String, interrupted: bool },
    SessionError { session: String, message: String },
    /// OpenCode named or renamed a session.
    SessionRenamed { session: String, title: String },
}

#[async_trait]
pub trait AgentBackend: Send + Sync {
    /// Check that the backend is reachable. Starts it if configured to.
    async fn connect(&self) -> Result<BackendInfo>;
    /// The last successful `connect`, if the event stream is currently up.
    fn info(&self) -> Option<BackendInfo>;
    async fn list_projects(&self) -> Result<Vec<ProjectRef>>;
    /// Top-level sessions whose working directory is `dir`, newest first.
    async fn list_sessions(&self, dir: &Path) -> Result<Vec<SessionSummary>>;
    /// Top-level sessions anywhere in a project, newest first.
    async fn list_project_sessions(&self, project_id: &str) -> Result<Vec<SessionSummary>>;
    /// Recent top-level sessions of every folder, newest first.
    async fn list_all_sessions(&self) -> Result<Vec<SessionSummary>>;
    /// Change a session's title and/or replace its metadata.
    async fn update_session(&self, id: &str, title: Option<&str>, metadata: Option<&Value>) -> Result<()>;
    async fn create_session(&self, dir: &Path, opts: &SessionOpts) -> Result<SessionSummary>;
    /// None when the session no longer exists.
    async fn get_session(&self, id: &str) -> Result<Option<SessionSummary>>;
    async fn set_agent(&self, s: &SessionRef, agent: &str) -> Result<()>;
    /// Models that can drive an agent (text output, tool use), newest first.
    async fn list_models(&self, dir: &Path) -> Result<Vec<ModelInfo>>;
    /// The model used when a session has none chosen.
    async fn default_model(&self, dir: &Path) -> Result<Option<ModelRef>>;
    async fn set_model(&self, s: &SessionRef, model: &ModelRef) -> Result<()>;
    async fn send_prompt(&self, s: &SessionRef, text: &str) -> Result<()>;
    /// Send with message metadata the model does not see; `delivery` is `queue` or `steer`.
    async fn send_prompt_with(&self, s: &SessionRef, text: &str, metadata: Option<&Value>, delivery: Option<&str>) -> Result<()>;
    /// Who started the session's latest turn, and its answer.
    async fn turn_info(&self, id: &str) -> Result<TurnInfo>;
    async fn abort(&self, s: &SessionRef) -> Result<()>;
    async fn is_busy(&self, s: &SessionRef) -> Result<bool>;
    async fn last_assistant_text(&self, s: &SessionRef) -> Result<String>;
    /// The most recent user and agent messages with text, oldest first.
    async fn transcript(&self, s: &SessionRef) -> Result<Vec<TranscriptItem>>;
    async fn pending_permissions(&self, s: &SessionRef) -> Result<Vec<PermissionRequest>>;
    async fn reply_permission(&self, s: &SessionRef, req_id: &str, reply: PermissionReply) -> Result<()>;
    /// Names of the agents the backend has registered for a directory.
    async fn list_agents(&self, dir: &Path) -> Result<Vec<String>>;
    /// Make the backend re-read agent and skill files for a directory.
    async fn reload(&self, dir: &Path) -> Result<()>;
    /// A URL that opens the backend's own web UI, already authenticated.
    async fn web_url(&self) -> Result<String>;
    fn subscribe(&self) -> broadcast::Receiver<BackendEvent>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(agent: Option<&str>, metadata: Value) -> SessionSummary {
        SessionSummary {
            id: "ses_1".into(),
            title: None,
            directory: PathBuf::from("projects"),
            agent: agent.map(str::to_string),
            model: None,
            updated: 0,
            metadata,
        }
    }

    #[test]
    fn chat_titles_get_one_prefix_and_lose_it_in_jarvis() {
        assert_eq!(prefixed_title("investigating bug 123").as_deref(), Some("jarvis - investigating bug 123"));
        assert_eq!(prefixed_title("jarvis - investigating bug 123"), None);
        assert_eq!(prefixed_title("Jarvis - Bug"), None);
        assert_eq!(prefixed_title("  "), None);
        assert_eq!(display_title("jarvis - investigating bug 123"), "investigating bug 123");
        assert_eq!(display_title("JARVIS - x"), "x");
        assert_eq!(display_title("fix the flaky test"), "fix the flaky test");
        assert_eq!(display_title("jarvis"), "jarvis");
    }

    #[test]
    fn tells_jarvis_chats_and_unmarked_old_ones() {
        assert!(summary(Some("build"), chat_metadata()).is_jarvis_chat());
        assert!(!summary(Some("jarvis"), Value::Null).is_jarvis_chat());
        assert!(summary(Some("jarvis"), Value::Null).needs_chat_mark());
        assert!(summary(Some("jarvis"), json!({"other": 1})).needs_chat_mark());
        assert!(!summary(Some("jarvis"), json!({"jarvis": {"managedBy": "ses_2"}})).needs_chat_mark());
        assert!(!summary(Some("build"), Value::Null).needs_chat_mark());
        let s = summary(None, chat_metadata());
        assert_eq!(serde_json::to_value(&s).unwrap()["metadata"]["jarvis"]["role"], "chat");
        assert!(serde_json::to_value(summary(None, Value::Null)).unwrap().get("metadata").is_none());
    }
}
