//! Jarvis manages OpenCode work sessions: the logic behind the `jarvis_work` MCP tools.
//!
//! The `jarvis-work` binary serves these tools over stdio; OpenCode starts it and passes the calling session in
//! each call's `_meta`. Links live in OpenCode's own metadata, so OpenChamber, the app and this server all see the
//! same state:
//! - a managed work session carries `{"jarvis": {"managedBy": <Jarvis chat id>}}`;
//! - each message Jarvis sends carries `{"jarvis": {"from": <Jarvis chat id>}}`.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};

use crate::backend::opencode::client::Client;
use crate::backend::opencode::server::{self, Conn};

use crate::backend::{display_title, ModelInfo, ModelRef};
use crate::chats::with_jarvis;
use crate::backend::{PermissionReply, PermissionRequest};
use crate::config::{Config, OpencodeCfg, WorkCfg};

/// The MCP server's name in OpenCode; its tools are called `jarvis_work_<tool>`.
pub const MCP_NAME: &str = "jarvis_work";
/// The binary OpenCode starts for the work tools.
pub const BIN_NAME: &str = "jarvis-work";
/// The `_meta` key that carries the calling session in OpenCode's MCP calls.
pub const CALLER_META: &str = "ai.opencode/sessionID";

const MAX_MESSAGE_CHARS: usize = 3000;
const MAX_FOLDERS: usize = 300;

// ---- pure helpers -------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    /// The folder itself is a git repository.
    pub repository: bool,
    /// Git repositories directly inside it (a task folder).
    pub repositories: Vec<String>,
}

fn is_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

fn visible_dirs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            !name.starts_with('.') && name != "node_modules"
        })
        .collect();
    dirs.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    dirs
}

/// The folders under the projects folder: repositories and task folders holding repositories.
pub fn scan_folders(projects: &Path, skip: &[PathBuf]) -> Vec<Folder> {
    visible_dirs(projects)
        .into_iter()
        .filter(|d| !skip.iter().any(|s| same_path(s, d)))
        .take(MAX_FOLDERS)
        .map(|d| {
            let repository = is_repo(&d);
            let repositories = if repository {
                Vec::new()
            } else {
                visible_dirs(&d)
                    .into_iter()
                    .filter(|r| is_repo(r))
                    .filter_map(|r| r.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect()
            };
            let name = d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Folder { name, path: d, repository, repositories }
        })
        .collect()
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    norm(a) == norm(b)
}

/// A folder named by the agent: an absolute path, or a path under the projects folder. It must exist.
pub fn resolve_folder(projects: &Path, name: &str) -> Result<PathBuf> {
    let name = name.trim();
    if name.is_empty() {
        bail!("name a folder: a task folder or repository under the projects folder, or an absolute path");
    }
    // A top-level folder, by name in any case; its real name keeps the paths OpenCode shows consistent.
    if !name.contains(['/', '\\']) {
        if let Some(d) = visible_dirs(projects)
            .into_iter()
            .find(|d| d.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)))
        {
            return Ok(d);
        }
    }
    let given = PathBuf::from(name);
    let path = if given.is_absolute() { given } else { projects.join(name) };
    if path.is_dir() {
        return Ok(path);
    }
    bail!("no folder \"{name}\" under {}; call list_folders to see them", projects.display())
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The model the agent asked for: an exact `provider/id`, or a name such as "Luna" or "opus 5". When several
/// match, the shortest id wins ("luna" picks `gpt-6-luna` over `gpt-6-luna-fast`), then `preferred_provider`.
pub fn match_model<'a>(models: &'a [ModelInfo], query: &str, preferred_provider: Option<&str>) -> Result<&'a ModelInfo> {
    let q = query.trim();
    if let Some(m) = models.iter().find(|m| m.key.eq_ignore_ascii_case(q)) {
        return Ok(m);
    }
    let sq = squash(q);
    if sq.is_empty() {
        bail!("name a model");
    }
    let id_of = |m: &ModelInfo| squash(m.key.split_once('/').map(|(_, id)| id).unwrap_or_default());
    let exact: Vec<&ModelInfo> = models.iter().filter(|m| squash(&m.name) == sq || id_of(m) == sq).collect();
    let mut found: Vec<&ModelInfo> = if exact.is_empty() {
        models.iter().filter(|m| squash(&m.name).contains(&sq) || squash(&m.key).contains(&sq)).collect()
    } else {
        exact
    };
    if let Some(shortest) = found.iter().map(|m| id_of(m).len()).min() {
        found.retain(|m| id_of(m).len() == shortest);
    }
    if found.len() > 1 {
        if let Some(p) = preferred_provider {
            let same: Vec<&ModelInfo> = found.iter().copied().filter(|m| m.provider == p).collect();
            if !same.is_empty() {
                found = same;
            }
        }
    }
    match found.as_slice() {
        [one] => Ok(one),
        [] => bail!("no model matches \"{q}\"; call list_models to see them"),
        many => {
            let names: Vec<String> = many.iter().take(12).map(|m| format!("{} ({})", m.key, m.name)).collect();
            bail!("\"{q}\" matches several models; pass one key exactly: {}", names.join(", "))
        }
    }
}

/// Working, waiting for permission, failed, stopped or idle.
pub fn status_of(session: &Value, running: bool, waiting: bool) -> &'static str {
    if waiting {
        return "waiting for permission";
    }
    if running {
        return "working";
    }
    match session.get("outcome").and_then(Value::as_str) {
        Some("failed") => "failed",
        Some("interrupted") => "stopped",
        _ => "idle",
    }
}

fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    format!("{}… [cut, {} characters in all]", head.trim_end(), text.chars().count())
}

/// A short label for a tool call, from its most telling argument.
fn tool_label(part: &Value) -> String {
    let name = part.get("name").and_then(Value::as_str).unwrap_or("tool");
    let input = part.pointer("/state/input");
    const KEYS: &[&str] = &["command", "description", "filePath", "file_path", "path", "pattern", "query", "url"];
    let arg = KEYS
        .iter()
        .find_map(|k| input.and_then(|i| i.get(*k)).and_then(Value::as_str))
        .map(|a| cut(a.lines().next().unwrap_or(a), 120));
    let status = part.pointer("/state/status").and_then(Value::as_str).unwrap_or_default();
    let failed = if status == "error" || status == "failed" { " (failed)" } else { "" };
    match arg {
        Some(a) => format!("{name}: {a}{failed}"),
        None => format!("{name}{failed}"),
    }
}

/// The last `limit` messages with text or tools, oldest first. `messages` is newest first, as OpenCode lists them.
/// Each entry says who wrote it: `user` (typed by the user), `jarvis` (sent by a Jarvis chat) or `agent`.
pub fn format_messages(messages: &[Value], limit: usize) -> Vec<Value> {
    let mut out = Vec::new();
    for m in messages {
        if out.len() >= limit {
            break;
        }
        let time = m.pointer("/time/created").and_then(Value::as_f64).unwrap_or(0.0) as i64;
        match m.get("type").and_then(Value::as_str) {
            Some("user") => {
                let text = m.get("text").and_then(Value::as_str).unwrap_or_default();
                if text.trim().is_empty() {
                    continue;
                }
                let from = m.pointer("/metadata/jarvis/from").and_then(Value::as_str);
                let who = if m.pointer("/metadata/jarvis/workUpdate").is_some() {
                    "work update"
                } else if from.is_some() {
                    "jarvis"
                } else {
                    "user"
                };
                out.push(json!({ "from": who, "time": time, "text": cut(text, MAX_MESSAGE_CHARS) }));
            }
            Some("assistant") => {
                let parts = m.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
                let text: Vec<&str> = parts
                    .iter()
                    .filter(|p| p.get("type").and_then(Value::as_str) == Some("text"))
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .collect();
                let tools: Vec<String> = parts
                    .iter()
                    .filter(|p| p.get("type").and_then(Value::as_str) == Some("tool"))
                    .map(tool_label)
                    .collect();
                let error = m.pointer("/error/message").and_then(Value::as_str);
                if text.is_empty() && tools.is_empty() && error.is_none() {
                    continue;
                }
                let mut entry = json!({ "from": "agent", "time": time });
                if !text.is_empty() {
                    entry["text"] = json!(cut(&text.join("\n\n"), MAX_MESSAGE_CHARS));
                }
                if !tools.is_empty() {
                    entry["tools"] = json!(tools);
                }
                if let Some(error) = error {
                    entry["error"] = json!(error);
                }
                out.push(entry);
            }
            _ => {}
        }
    }
    out.reverse();
    out
}

fn minutes_ago(ms: f64, now_ms: i64) -> i64 {
    ((now_ms as f64 - ms) / 60_000.0).round().max(0.0) as i64
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A Jarvis chat, including one from before the chat mark (the `jarvis` agent and no Jarvis metadata).
fn is_chat(session: &Value) -> bool {
    session.pointer("/metadata/jarvis/role").and_then(Value::as_str) == Some("chat")
        || (session.get("agent").and_then(Value::as_str) == Some("jarvis") && session.pointer("/metadata/jarvis").is_none())
}

fn managed_by(session: &Value) -> Option<&str> {
    session.pointer("/metadata/jarvis/managedBy").and_then(Value::as_str)
}

fn model_key(session: &Value) -> Option<String> {
    let m = session.get("model")?;
    Some(format!("{}/{}", m.get("providerID")?.as_str()?, m.get("id")?.as_str()?))
}

/// Starts every work update, so Jarvis and the panel can tell it from the user's words.
pub const UPDATE_PREFIX: &str = "Work update:";
const MAX_UPDATE_REPLY_CHARS: usize = 4000;

/// The message Jar-vis sends a Jarvis chat when a session it manages finished or failed. Its first line is what
/// the panel shows.
pub fn update_text(id: &str, title: &str, folder: &str, turn: &crate::backend::TurnInfo, error: Option<&str>) -> String {
    let what = match error {
        Some(_) => "failed",
        None => "finished",
    };
    let mut text = format!("{UPDATE_PREFIX} \"{title}\" in {folder} {what}.\n\nSession id: {id}.");
    if let Some(error) = error {
        text.push_str(&format!("\nError: {}", cut(error, 500)));
    }
    match turn.reply.as_deref().map(str::trim).filter(|r| !r.is_empty()) {
        Some(reply) => text.push_str(&format!("\nIts last reply:\n\n{}", cut(reply, MAX_UPDATE_REPLY_CHARS))),
        None => text.push_str("\nIt gave no text reply."),
    }
    text.push_str(
        "\n\nTell the user in one or two sentences what happened. If your plan has a next step that waited for this, \
         do it now. If the excerpt is not enough, read the session first.",
    );
    text
}

/// Starts every permission request Jar-vis hands to Jarvis.
pub const PERMISSION_PREFIX: &str = "Permission request:";

/// The panel's line for a work update or a permission request: its first line.
pub fn update_headline(text: &str) -> Option<&str> {
    let text = text.trim_start();
    (text.starts_with(UPDATE_PREFIX) || text.starts_with(PERMISSION_PREFIX)).then(|| text.lines().next().unwrap_or(text).trim())
}

// ---- permission requests ---------------------------------------------------------

/// What the user's lists say about a permission request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// On the never-allow list: rejected at once, nobody asked.
    NeverAllow(String),
    /// On the always-ask list: it goes to the user.
    AlwaysAsk(String),
    /// On neither list: Jarvis may decide, when the user lets it.
    Free,
}

/// `*` is any text, `?` one character; case is ignored.
pub fn glob(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some(('?', rest)) => !t.is_empty() && go(rest, &t[1..]),
            Some((c, rest)) => t.first().is_some_and(|x| x == c) && go(rest, &t[1..]),
        }
    }
    let p: Vec<char> = pattern.trim().to_lowercase().chars().collect();
    let t: Vec<char> = text.trim().to_lowercase().chars().collect();
    !p.is_empty() && go(&p, &t)
}

/// Check a request against the lists. A pattern matches its kind (`bash`), any of its targets (the command or
/// file), or `kind: target`. Never-allow wins over always-ask.
pub fn permission_rule(req: &PermissionRequest, cfg: &WorkCfg) -> Rule {
    let mut subjects = vec![req.kind.clone()];
    for target in &req.patterns {
        subjects.push(target.clone());
        subjects.push(format!("{}: {target}", req.kind));
    }
    let hit = |list: &[String]| list.iter().find(|p| subjects.iter().any(|s| glob(p, s))).cloned();
    if let Some(p) = hit(&cfg.never_allow) {
        return Rule::NeverAllow(p);
    }
    if let Some(p) = hit(&cfg.always_ask) {
        return Rule::AlwaysAsk(p);
    }
    Rule::Free
}

/// The message that hands a permission request to the managing Jarvis chat.
pub fn permission_text(id: &str, title: &str, folder: &str, req: &PermissionRequest) -> String {
    let targets = if req.patterns.is_empty() { "none listed".to_string() } else { req.patterns.join(" | ") };
    format!(
        "{PERMISSION_PREFIX} \"{title}\" in {folder} asks: {}.\n\nSession id: {id}. Request id: {}. Kind: {}. \
         Targets: {}.\n\nThe user lets you decide. Allow it once if it is needed for the goal they gave and is safe; \
         reject it otherwise. Read the session first if you are unsure what it is doing. Answer with \
         answer_permission, then say your decision and the reason in one short sentence.",
        req.title,
        req.id,
        req.kind,
        cut(&targets, 600),
    )
}

/// A decision Jarvis made, kept so the app can show it with its reason.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Decision {
    pub request: String,
    pub session: String,
    /// `allow` or `reject`.
    pub decision: String,
    pub reason: String,
    pub time: i64,
}

pub fn decisions_path() -> PathBuf {
    crate::config::config_dir().join("work-decisions.jsonl")
}

/// Append a decision; the file keeps the newest 200.
pub fn record_decision(path: &Path, d: &Decision) {
    let mut lines: Vec<String> = std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_string).collect();
    if let Ok(line) = serde_json::to_string(d) {
        lines.push(line);
    }
    let start = lines.len().saturating_sub(200);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, lines[start..].join("\n") + "\n");
}

pub fn find_decision(path: &Path, request: &str) -> Option<Decision> {
    std::fs::read_to_string(path)
        .ok()?
        .lines()
        .rev()
        .filter_map(|l| serde_json::from_str::<Decision>(l).ok())
        .find(|d| d.request == request)
}

// ---- the tools ----------------------------------------------------------------

/// Arguments of `list_sessions`.
#[derive(Debug, Default, Clone)]
pub struct ListFilter {
    /// Part of the folder path, such as a task folder or repository name.
    pub folder: Option<String>,
    /// One of the statuses of [`status_of`].
    pub status: Option<String>,
    /// Only sessions this Jarvis chat manages.
    pub mine: bool,
    /// Only sessions some Jarvis chat manages.
    pub managed: bool,
    pub limit: Option<usize>,
}

/// Arguments of `start_session`.
#[derive(Debug, Default, Clone)]
pub struct StartArgs {
    pub folder: String,
    pub prompt: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub title: Option<String>,
}

pub struct Work {
    http: reqwest::Client,
    opencode: OpencodeCfg,
    projects: PathBuf,
    data: Option<PathBuf>,
    /// The provider of Jarvis's own model, preferred when a model name is ambiguous.
    provider: Option<String>,
    rules: WorkCfg,
}

impl Work {
    pub fn new(config: &Config) -> Self {
        let mut opencode = config.opencode.clone();
        // The tools run inside OpenCode, so the service is up; never start a second one.
        opencode.autostart = false;
        Work {
            http: reqwest::Client::new(),
            opencode,
            projects: config.workspace_dir(),
            data: config.has_data_dir().then(|| config.data_dir()),
            provider: ModelRef::parse(&config.opencode.model).map(|m| m.provider_id),
            rules: config.work.clone(),
        }
    }

    /// Found again on every call: cheap, and right after the service restarts.
    async fn conn(&self) -> Result<Conn> {
        Ok(server::discover(&self.http, &self.opencode).await.context("OpenCode is not reachable")?.conn)
    }

    fn client<'a>(&'a self, conn: &'a Conn) -> Client<'a> {
        Client { http: &self.http, conn }
    }

    pub fn list_folders(&self) -> Value {
        let skip: Vec<PathBuf> = self.data.iter().cloned().collect();
        let folders = scan_folders(&self.projects, &skip);
        json!({ "projectsFolder": self.projects, "folders": folders })
    }

    pub async fn list_models(&self, query: Option<&str>) -> Result<Value> {
        let conn = self.conn().await?;
        let models = self.client(&conn).list_models(&self.projects).await?;
        let q = query.map(squash).filter(|q| !q.is_empty());
        let list: Vec<Value> = models
            .iter()
            .filter(|m| q.as_ref().map_or(true, |q| squash(&m.name).contains(q) || squash(&m.key).contains(q)))
            .take(80)
            .map(|m| json!({ "key": m.key, "name": m.name, "thinkingLevels": m.variants }))
            .collect();
        Ok(json!({ "models": list }))
    }

    async fn running_and_waiting(&self, c: &Client<'_>) -> Result<(Vec<String>, Vec<String>)> {
        let running = c.active_session_ids().await?;
        let mut waiting = Vec::new();
        for id in &running {
            if !c.pending_permissions(id).await.unwrap_or_default().is_empty() {
                waiting.push(id.clone());
            }
        }
        Ok((running, waiting))
    }

    pub async fn list_sessions(&self, caller: Option<&str>, filter: &ListFilter) -> Result<Value> {
        let conn = self.conn().await?;
        let c = self.client(&conn);
        let sessions = c.sessions_raw(200).await?;
        let (running, waiting) = self.running_and_waiting(&c).await?;
        let chat_titles: std::collections::HashMap<&str, &str> = sessions
            .iter()
            .filter(|s| is_chat(s))
            .filter_map(|s| Some((s.get("id")?.as_str()?, display_title(s.get("title")?.as_str()?))))
            .collect();
        let now = now_ms();
        let folder = filter.folder.as_deref().map(|f| f.to_lowercase().replace('\\', "/"));
        let limit = filter.limit.unwrap_or(20).clamp(1, 50);
        let mut out = Vec::new();
        for s in sessions.iter().filter(|s| !is_chat(s)) {
            let id = s.get("id").and_then(Value::as_str).unwrap_or_default();
            let dir = s.pointer("/location/directory").and_then(Value::as_str).unwrap_or_default();
            if folder.as_ref().is_some_and(|f| !dir.to_lowercase().replace('\\', "/").contains(f.as_str())) {
                continue;
            }
            let status = status_of(s, running.iter().any(|r| r == id), waiting.iter().any(|w| w == id));
            if filter.status.as_deref().is_some_and(|want| !status.eq_ignore_ascii_case(want.trim())) {
                continue;
            }
            let manager = managed_by(s);
            if filter.mine && (caller.is_none() || manager != caller) {
                continue;
            }
            if filter.managed && manager.is_none() {
                continue;
            }
            let managed = match manager {
                None => Value::Null,
                Some(m) if Some(m) == caller => json!("you"),
                Some(m) => json!(format!("another Jarvis chat: {}", chat_titles.get(m).copied().unwrap_or("untitled"))),
            };
            out.push(json!({
                "id": id,
                "title": s.get("title").and_then(Value::as_str).unwrap_or_default(),
                "folder": dir,
                "agent": s.get("agent"),
                "model": model_key(s),
                "status": status,
                "updatedMinutesAgo": minutes_ago(s.pointer("/time/updated").and_then(Value::as_f64).unwrap_or(0.0), now),
                "managedBy": managed,
                "managerId": manager,
                "managerTitle": manager.map(|m| chat_titles.get(m).copied().unwrap_or("untitled")),
                "updated": s.pointer("/time/updated").and_then(Value::as_f64).unwrap_or(0.0) as i64,
                "created": s.pointer("/time/created").and_then(Value::as_f64).unwrap_or(0.0) as i64,
            }));
            if out.len() >= limit {
                break;
            }
        }
        Ok(json!({ "sessions": out }))
    }

    async fn session(&self, c: &Client<'_>, id: &str) -> Result<Value> {
        let id = id.trim();
        c.session_raw(id).await?.ok_or_else(|| anyhow!("no session {id}; call list_sessions to see them"))
    }

    pub async fn read_session(&self, caller: Option<&str>, id: &str, messages: Option<usize>) -> Result<Value> {
        let conn = self.conn().await?;
        let c = self.client(&conn);
        let session = self.session(&c, id).await?;
        let id = session.get("id").and_then(Value::as_str).unwrap_or(id).to_string();
        let limit = messages.unwrap_or(8).clamp(1, 40);
        // Tool-only and bookkeeping messages are skipped, so fetch more than asked.
        let raw = c.messages(&id, limit * 4 + 10).await?;
        let running = c.is_active(&id).await?;
        let permissions = c.pending_permissions(&id).await.unwrap_or_default();
        let waiting = !permissions.is_empty();
        let manager = managed_by(&session);
        Ok(json!({
            "id": id,
            "title": session.get("title").and_then(Value::as_str).unwrap_or_default(),
            "folder": session.pointer("/location/directory"),
            "agent": session.get("agent"),
            "model": model_key(&session),
            "status": status_of(&session, running, waiting),
            "managedByYou": manager.is_some() && manager == caller,
            "pendingPermissions": permissions.iter().map(|p| json!({ "id": p.id, "title": p.title })).collect::<Vec<_>>(),
            "managerId": manager,
            "messages": format_messages(&raw, limit),
        }))
    }

    pub async fn start_session(&self, caller: Option<&str>, args: &StartArgs) -> Result<Value> {
        let prompt = args.prompt.trim();
        if prompt.is_empty() {
            bail!("give the session its first instruction in prompt");
        }
        let dir = resolve_folder(&self.projects, &args.folder)?;
        let agent = args.agent.as_deref().map(str::trim).filter(|a| !a.is_empty()).unwrap_or("build").to_string();
        let model_query = args.model.clone().filter(|m| !m.trim().is_empty());
        let title = args.title.clone().filter(|t| !t.trim().is_empty());
        let conn = self.conn().await?;
        let c = self.client(&conn);
        let agents = c.list_agents(&dir).await?;
        if !agents.iter().any(|a| a == &agent) {
            bail!("no agent \"{agent}\" in that folder; available: {}", agents.join(", "));
        }
        let model = match &model_query {
            Some(q) => {
                let models = c.list_models(&dir).await?;
                let m = match_model(&models, q, self.provider.as_deref())?;
                Some(ModelRef::parse(&m.key).ok_or_else(|| anyhow!("bad model key {}", m.key))?)
            }
            None => None,
        };
        let metadata = caller.map(|c| json!({ "jarvis": { "managedBy": c } }));
        let created = c.create_session(&dir, Some(&agent), model.as_ref(), metadata.as_ref()).await?;
        if let Some(title) = &title {
            c.update_session(&created.id, Some(title.trim()), None).await?;
        }
        let from = caller.map(|c| json!({ "jarvis": { "from": c } }));
        c.prompt_with(&created.id, prompt, from.as_ref(), None).await?;
        Ok(json!({
            "id": created.id,
            "folder": dir,
            "agent": agent,
            "model": model.map(|m| m.key()),
            "title": title,
            "started": true,
            "note": if caller.is_some() {
                "You manage this session; a work update arrives when it finishes."
            } else {
                "Started, but not linked: the calling session is unknown."
            },
        }))
    }

    pub async fn send(&self, caller: Option<&str>, id: &str, text: &str, now: bool) -> Result<Value> {
        let text = text.trim().to_string();
        if text.is_empty() {
            bail!("the message is empty");
        }
        let conn = self.conn().await?;
        let c = self.client(&conn);
        let session = self.session(&c, id).await?;
        let id = session.get("id").and_then(Value::as_str).unwrap_or(id).to_string();
        if is_chat(&session) || caller == Some(id.as_str()) {
            bail!("{id} is a Jarvis chat, not a work session");
        }
        if let Some(me) = caller.filter(|me| managed_by(&session) != Some(*me)) {
            let metadata = with_jarvis(session.get("metadata").unwrap_or(&Value::Null), &json!({ "managedBy": me }));
            c.update_session(&id, None, Some(&metadata)).await?;
        }
        let busy = c.is_active(&id).await?;
        let from = caller.map(|c| json!({ "jarvis": { "from": c } }));
        let delivery = if now { "steer" } else { "queue" };
        c.prompt_with(&id, &text, from.as_ref(), Some(delivery)).await?;
        let note = match (busy, now) {
            (false, _) => "The session started working on it.",
            (true, false) => "The session is busy; the message waits until its current work ends.",
            (true, true) => "The session is busy; the message reaches it before its next step.",
        };
        Ok(json!({ "id": id, "sent": true, "note": note }))
    }

    pub async fn stop(&self, id: &str) -> Result<Value> {
        let conn = self.conn().await?;
        let c = self.client(&conn);
        let session = self.session(&c, id).await?;
        let id = session.get("id").and_then(Value::as_str).unwrap_or(id);
        let was_running = c.is_active(id).await?;
        if was_running {
            c.interrupt(id).await?;
        }
        Ok(json!({ "id": id, "stopped": was_running, "note": if was_running { "Stopped." } else { "It was not working." } }))
    }

    /// Jarvis answers a permission request in a session it manages, when the user lets it (Settings → Work).
    /// The lists are checked here again: the model never gets past them.
    pub async fn answer_permission(&self, caller: Option<&str>, id: &str, request: &str, decision: &str, reason: &str) -> Result<Value> {
        // The setting may have changed since this process started: read it again.
        let rules = crate::config::read_saved().map(|c| c.work).unwrap_or_else(|| self.rules.clone());
        if !rules.jarvis_decides() {
            bail!("the user answers permission requests themselves (Settings → Work); tell them the session is waiting");
        }
        let Some(me) = caller else { bail!("the calling session is unknown") };
        let reason = reason.trim();
        if reason.is_empty() {
            bail!("give a short reason");
        }
        let reply = match decision.trim().to_lowercase().as_str() {
            "allow" | "once" => PermissionReply::Once,
            "reject" | "deny" => PermissionReply::Reject,
            other => bail!("decision must be allow or reject, not \"{other}\""),
        };
        let conn = self.conn().await?;
        let c = self.client(&conn);
        let session = self.session(&c, id).await?;
        let id = session.get("id").and_then(Value::as_str).unwrap_or(id).to_string();
        if managed_by(&session) != Some(me) {
            bail!("you do not manage {id}, so its permissions are not yours to answer");
        }
        let pending = c.pending_permissions(&id).await?;
        let Some(req) = pending.iter().find(|p| p.id == request.trim()) else {
            bail!("{id} has no pending request {request}; it may have been answered already");
        };
        match permission_rule(req, &rules) {
            Rule::NeverAllow(p) => bail!("this request matches the never-allow rule \"{p}\"; Jar-vis rejects it, not you"),
            Rule::AlwaysAsk(p) => bail!("this request matches the always-ask rule \"{p}\"; only the user answers it"),
            Rule::Free => {}
        }
        c.reply_permission(&id, &req.id, reply).await?;
        let word = if reply == PermissionReply::Once { "allow" } else { "reject" };
        record_decision(
            &decisions_path(),
            &Decision { request: req.id.clone(), session: id.clone(), decision: word.into(), reason: reason.into(), time: now_ms() },
        );
        Ok(json!({ "id": id, "request": req.id, "decision": word }))
    }

    /// Start (`on`) or stop managing a session.
    pub async fn watch(&self, caller: Option<&str>, id: &str, on: bool) -> Result<Value> {
        let Some(me) = caller else {
            bail!("the calling session is unknown, so it cannot manage sessions");
        };
        let conn = self.conn().await?;
        let c = self.client(&conn);
        let session = self.session(&c, id).await?;
        let id = session.get("id").and_then(Value::as_str).unwrap_or(id);
        if is_chat(&session) || id == me {
            bail!("{id} is a Jarvis chat, not a work session");
        }
        let patch = if on { json!({ "managedBy": me }) } else { json!({ "managedBy": null }) };
        let metadata = with_jarvis(session.get("metadata").unwrap_or(&Value::Null), &patch);
        c.update_session(id, None, Some(&metadata)).await?;
        Ok(json!({ "id": id, "managedByYou": on }))
    }
}

/// The `jarvis-work` binary next to the running executable (the app or `jarvis-setup`), preferring the installed
/// copy, so OpenCode never holds a build output open while it is being rebuilt.
pub fn server_binary() -> Option<PathBuf> {
    let exe = format!("{BIN_NAME}{}", std::env::consts::EXE_SUFFIX);
    let installed = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Jar-vis").join(&exe))
    } else if cfg!(target_os = "macos") {
        Some(PathBuf::from("/Applications/Jar-vis.app/Contents/MacOS").join(&exe))
    } else {
        None
    };
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(&exe)));
    installed.into_iter().chain(beside).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(key: &str, name: &str) -> ModelInfo {
        ModelInfo { key: key.into(), name: name.into(), provider: key.split('/').next().unwrap().into(), variants: vec![] }
    }

    #[test]
    fn finds_repositories_and_task_folders() {
        let root = std::env::temp_dir().join(format!("jarvis-work-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["order-service/.git", "bug-123/billing-service/.git", "bug-123/order-service/.git", "bug-123/notes", ".hidden", "empty", "data"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        let folders = scan_folders(&root, &[root.join("data")]);
        let names: Vec<_> = folders.iter().map(|f| (f.name.as_str(), f.repository, f.repositories.clone())).collect();
        assert_eq!(
            names,
            vec![
                ("bug-123", false, vec!["billing-service".to_string(), "order-service".to_string()]),
                ("empty", false, vec![]),
                ("order-service", true, vec![]),
            ]
        );
        assert_eq!(resolve_folder(&root, "BUG-123").unwrap(), root.join("bug-123"));
        assert_eq!(resolve_folder(&root, "bug-123/billing-service").unwrap(), root.join("bug-123/billing-service"));
        assert!(resolve_folder(&root, "missing").is_err());
        assert!(resolve_folder(&root, " ").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn matches_models_by_key_or_name() {
        let models = vec![
            model("openai/gpt-6-luna", "GPT-6 Luna"),
            model("openai/gpt-6-luna-fast", "GPT-6 Luna Fast"),
            model("openai/gpt-5.6-luna", "GPT-5.6 Luna"),
            model("anthropic/claude-opus-5-5", "Claude Opus 5.5"),
            model("openrouter/anthropic/claude-opus-5-5", "Claude Opus 5.5"),
            model("anthropic/claude-sonnet-5-5", "Claude Sonnet 5.5"),
            model("github-copilot/claude-opus-5-5", "Claude Opus 5.5"),
        ];
        assert_eq!(match_model(&models, "luna", None).unwrap().key, "openai/gpt-6-luna");
        assert_eq!(match_model(&models, "Luna fast", None).unwrap().key, "openai/gpt-6-luna-fast");
        assert_eq!(match_model(&models, "Sonnet", None).unwrap().key, "anthropic/claude-sonnet-5-5");
        assert_eq!(match_model(&models, "anthropic/claude-opus-5-5", None).unwrap().key, "anthropic/claude-opus-5-5");
        let err = match_model(&models, "opus", None).unwrap_err().to_string();
        assert!(err.contains("several") && err.contains("github-copilot/claude-opus-5-5"), "{err}");
        assert!(!err.contains("openrouter"), "a longer id is not a tie: {err}");
        assert_eq!(match_model(&models, "opus", Some("anthropic")).unwrap().key, "anthropic/claude-opus-5-5");
        assert!(match_model(&models, "gemini", None).is_err());
        assert!(match_model(&models, "  ", None).is_err());
    }

    #[test]
    fn work_update_text() {
        let turn = crate::backend::TurnInfo { from: Some("ses_chat".into()), reply: Some("Saved docs.md.".into()), error: None };
        let ok = update_text("ses_w", "read the docs", "bug-123", &turn, None);
        assert_eq!(update_headline(&ok), Some("Work update: \"read the docs\" in bug-123 finished."));
        assert!(ok.contains("Session id: ses_w.") && ok.contains("Saved docs.md.") && ok.contains("next step"));
        let failed = update_text("ses_w", "fix", "bug-123", &crate::backend::TurnInfo::default(), Some("rate limited"));
        assert!(failed.contains("fix\" in bug-123 failed.") && failed.contains("Error: rate limited") && failed.contains("no text reply"));
        assert_eq!(update_headline("what is two plus two"), None);
    }

    #[test]
    fn globs() {
        assert!(glob("git push*", "git push origin fix/retry"));
        assert!(glob("GIT PUSH*", "git push"));
        assert!(glob("rm -rf *", "rm -rf build"));
        assert!(!glob("rm -rf *", "rm -r build"));
        assert!(glob("*.env", "C:/projects/bug-123/.env"));
        assert!(glob("git push *--force*", "git push origin main --force-with-lease"));
        assert!(glob("ba?h", "bash"));
        assert!(!glob("", "anything"));
        assert!(!glob("git push", "git push origin"), "no star means the whole text");
    }

    #[test]
    fn permission_rules() {
        let cfg = WorkCfg::default();
        let req = |kind: &str, target: &str| PermissionRequest {
            id: "per_1".into(),
            session: "ses_w".into(),
            kind: kind.into(),
            title: format!("{kind}: {target}"),
            patterns: vec![target.into()],
        };
        assert_eq!(permission_rule(&req("bash", "git push --force origin main"), &cfg), Rule::NeverAllow("git push --force*".into()));
        assert_eq!(permission_rule(&req("bash", "rm -rf node_modules"), &cfg), Rule::NeverAllow("rm -rf *".into()));
        assert_eq!(permission_rule(&req("external_directory", "D:/other/*"), &cfg), Rule::AlwaysAsk("external_directory".into()));
        assert_eq!(permission_rule(&req("bash", "git push origin fix/retry"), &cfg), Rule::Free);
        assert_eq!(permission_rule(&req("edit", "C:/projects/bug-123/news.md"), &cfg), Rule::Free);
        let mut mine = cfg.clone();
        mine.always_ask.push("bash: git push*".into());
        mine.never_allow.push("*.env".into());
        assert_eq!(permission_rule(&req("bash", "git push origin fix/retry"), &mine), Rule::AlwaysAsk("bash: git push*".into()));
        assert_eq!(permission_rule(&req("edit", "C:/x/.env"), &mine), Rule::NeverAllow("*.env".into()));
        // Never-allow wins when both match.
        mine.always_ask.push("rm *".into());
        assert_eq!(permission_rule(&req("bash", "rm -rf build"), &mine), Rule::NeverAllow("rm -rf *".into()));
    }

    #[test]
    fn permission_text_and_decision_log() {
        let req = PermissionRequest {
            id: "per_7".into(),
            session: "ses_w".into(),
            kind: "bash".into(),
            title: "bash: git push origin fix/retry".into(),
            patterns: vec!["git push origin fix/retry".into()],
        };
        let text = permission_text("ses_w", "fix the flaky test", "bug-123", &req);
        assert_eq!(update_headline(&text), Some("Permission request: \"fix the flaky test\" in bug-123 asks: bash: git push origin fix/retry."));
        assert!(text.contains("Request id: per_7.") && text.contains("answer_permission"));

        let path = std::env::temp_dir().join(format!("jarvis-decisions-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(find_decision(&path, "per_7"), None);
        let d = |req: &str, decision: &str| Decision { request: req.into(), session: "ses_w".into(), decision: decision.into(), reason: "needed".into(), time: 1 };
        record_decision(&path, &d("per_7", "reject"));
        record_decision(&path, &d("per_8", "allow"));
        record_decision(&path, &d("per_7", "allow"));
        assert_eq!(find_decision(&path, "per_7").unwrap().decision, "allow", "the newest wins");
        assert_eq!(find_decision(&path, "per_8").unwrap().decision, "allow");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn statuses() {
        assert_eq!(status_of(&json!({}), true, true), "waiting for permission");
        assert_eq!(status_of(&json!({"outcome": "failed"}), true, false), "working");
        assert_eq!(status_of(&json!({"outcome": "failed"}), false, false), "failed");
        assert_eq!(status_of(&json!({"outcome": "interrupted"}), false, false), "stopped");
        assert_eq!(status_of(&json!({"outcome": "succeeded"}), false, false), "idle");
        assert_eq!(status_of(&json!({}), false, false), "idle");
    }

    #[test]
    fn formats_messages_oldest_first_with_authors_and_tools() {
        let long = "x".repeat(MAX_MESSAGE_CHARS + 10);
        let messages = vec![
            json!({"type":"idle","outcome":"succeeded","time":{"created":6}}),
            json!({"type":"assistant","time":{"created":5},"content":[{"type":"text","text":"Saved docs.md."}]}),
            json!({"type":"assistant","time":{"created":4},"content":[{"type":"reasoning","text":"hm"},
                {"type":"tool","name":"write","state":{"status":"completed","input":{"filePath":"docs.md"}}},
                {"type":"tool","name":"bash","state":{"status":"error","input":{"command":"npm test\nmore"}}}]}),
            json!({"type":"user","time":{"created":3},"text":"save it","metadata":{"jarvis":{"from":"ses_chat"}}}),
            json!({"type":"user","time":{"created":2},"text":long}),
            json!({"type":"assistant","time":{"created":1},"content":[],"error":{"message":"rate limited"}}),
        ];
        let out = format_messages(&messages, 10);
        assert_eq!(out.len(), 5);
        assert_eq!(out[0], json!({"from":"agent","time":1,"error":"rate limited"}));
        assert_eq!(out[1]["from"], "user");
        assert!(out[1]["text"].as_str().unwrap().contains("[cut,"));
        assert_eq!(out[2], json!({"from":"jarvis","time":3,"text":"save it"}));
        assert_eq!(out[3]["tools"], json!(["write: docs.md", "bash: npm test (failed)"]));
        assert_eq!(out[4]["text"], "Saved docs.md.");
        let last_two = format_messages(&messages, 2);
        assert_eq!(last_two.len(), 2);
        assert_eq!(last_two[1]["text"], "Saved docs.md.");
    }
}
