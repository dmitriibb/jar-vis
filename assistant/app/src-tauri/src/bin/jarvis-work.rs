//! `jarvis-work`: the `jarvis_work` MCP server over stdio. OpenCode starts it; the `jarvis` agent uses it to see,
//! start, read, message and stop the user's OpenCode work sessions. The logic lives in `jar_vis_lib::work`.
//!
//! stdout carries the MCP protocol only; nothing else may print there.

use jar_vis_lib::config::Config;
use jar_vis_lib::work::{ListFilter, StartArgs, Work, CALLER_META};
use rmcp::{
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{CallToolResult, ContentBlock, Implementation, RequestMetaObject, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router, ServerHandler, ServiceExt,
};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Clone)]
struct WorkTools {
    work: Arc<Work>,
    tool_router: ToolRouter<Self>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ModelsArgs {
    /// Part of a model name to filter by, such as "opus" or "luna". Omit to list all.
    query: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    /// Part of the folder path, such as a task folder or repository name.
    folder: Option<String>,
    /// Only sessions in this status: working, waiting for permission, idle, failed or stopped.
    status: Option<String>,
    /// Only the sessions you (this Jarvis chat) manage.
    mine: Option<bool>,
    /// How many to return, newest first; 1–50, default 20.
    limit: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    /// The session id, from list_sessions or start_session.
    id: String,
    /// How many of the latest messages to return; 1–40, default 8.
    messages: Option<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct StartSessionArgs {
    /// The folder to work in: a task folder or repository name under the projects folder (from list_folders), or an absolute path.
    folder: String,
    /// The first instruction, complete and self-contained, as a clear written task. Include file paths that earlier steps produced.
    prompt: String,
    /// The OpenCode agent; default "build". "plan" only reads and plans.
    agent: Option<String>,
    /// A model key ("provider/id") or name the user said, such as "Luna" or "Opus". Omit for OpenCode's default.
    model: Option<String>,
    /// A short title. Omit to let OpenCode name the session after its first reply.
    title: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SendArgs {
    /// The session id.
    id: String,
    /// The message, as a clear written instruction.
    text: String,
    /// true: reach a busy session before its next step. Default false: wait until its current work ends.
    now: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct AnswerArgs {
    /// The session id.
    id: String,
    /// The request id from the permission request message.
    request: String,
    /// "allow" (this one time) or "reject".
    decision: String,
    /// One short sentence: why, in terms of the user's goal.
    reason: String,
}

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct IdArgs {
    /// The session id.
    id: String,
}

fn caller(meta: &RequestMetaObject) -> Option<String> {
    meta.0.get(CALLER_META).and_then(|v| v.as_str()).map(str::to_string)
}

fn reply(result: anyhow::Result<serde_json::Value>) -> CallToolResult {
    match result {
        Ok(value) => CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string(&value).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}")),
        )]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("{e:#}"))]),
    }
}

#[tool_router]
impl WorkTools {
    fn new(work: Work) -> Self {
        WorkTools { work: Arc::new(work), tool_router: Self::tool_router() }
    }

    #[tool(description = "The folders under the user's projects folder: task folders (with the repositories cloned inside each) and single repositories. Use it to pick where a new session works.")]
    async fn list_folders(&self, Parameters(_): Parameters<NoArgs>) -> CallToolResult {
        reply(Ok(self.work.list_folders()))
    }

    #[tool(description = "Models that can run agents, with their keys and thinking levels. Use it to match a model the user names.")]
    async fn list_models(&self, Parameters(args): Parameters<ModelsArgs>) -> CallToolResult {
        reply(self.work.list_models(args.query.as_deref()).await)
    }

    #[tool(description = "The user's recent OpenCode work sessions in every folder (Jarvis chats are left out): id, title, folder, agent, model, status (working, waiting for permission, idle, failed, stopped), minutes since the last change, and who manages it (you, another Jarvis chat, or nobody).")]
    async fn list_sessions(&self, meta: RequestMetaObject, Parameters(args): Parameters<ListArgs>) -> CallToolResult {
        let filter = ListFilter { folder: args.folder, status: args.status, mine: args.mine.unwrap_or(false), managed: false, limit: args.limit };
        reply(self.work.list_sessions(caller(&meta).as_deref(), &filter).await)
    }

    #[tool(description = "Read a work session: its status, pending permissions and latest messages, oldest first. Each message says who wrote it: user (typed by the user, for example in OpenChamber), jarvis (sent by a Jarvis chat) or agent. Read before you report what a session did.")]
    async fn read_session(&self, meta: RequestMetaObject, Parameters(args): Parameters<ReadArgs>) -> CallToolResult {
        reply(self.work.read_session(caller(&meta).as_deref(), &args.id, args.messages).await)
    }

    #[tool(description = "Start a new OpenCode session in a folder with an agent and model, and give it its first instruction. You then manage it: when it finishes, a work update message arrives in this chat.")]
    async fn start_session(&self, meta: RequestMetaObject, Parameters(args): Parameters<StartSessionArgs>) -> CallToolResult {
        let start = StartArgs { folder: args.folder, prompt: args.prompt, agent: args.agent, model: args.model, title: args.title };
        reply(self.work.start_session(caller(&meta).as_deref(), &start).await)
    }

    #[tool(description = "Send a message to a work session; you then manage it. If it is busy, the message waits until its current work ends, unless now is true.")]
    async fn send_to_session(&self, meta: RequestMetaObject, Parameters(args): Parameters<SendArgs>) -> CallToolResult {
        reply(self.work.send(caller(&meta).as_deref(), &args.id, &args.text, args.now.unwrap_or(false)).await)
    }

    #[tool(description = "Stop the work a session is doing now. The session stays and can be given more work.")]
    async fn stop_session(&self, Parameters(args): Parameters<IdArgs>) -> CallToolResult {
        reply(self.work.stop(&args.id).await)
    }

    #[tool(description = "Start managing an existing session, for example one the user started in OpenChamber, so its finished work is reported to this chat.")]
    async fn watch_session(&self, meta: RequestMetaObject, Parameters(args): Parameters<IdArgs>) -> CallToolResult {
        reply(self.work.watch(caller(&meta).as_deref(), &args.id, true).await)
    }

    #[tool(description = "Answer a permission request in a session you manage, only when a \"Permission request:\" message from Jar-vis asks you to (the user turned that on in Settings → Work). allow = this one time; reject = no. Requests on the user's never-allow or always-ask lists are refused here.")]
    async fn answer_permission(&self, meta: RequestMetaObject, Parameters(args): Parameters<AnswerArgs>) -> CallToolResult {
        reply(self.work.answer_permission(caller(&meta).as_deref(), &args.id, &args.request, &args.decision, &args.reason).await)
    }

    #[tool(description = "Stop managing a session. It keeps running; its updates no longer come here.")]
    async fn unwatch_session(&self, meta: RequestMetaObject, Parameters(args): Parameters<IdArgs>) -> CallToolResult {
        reply(self.work.watch(caller(&meta).as_deref(), &args.id, false).await)
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for WorkTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::from_build_env())
            .with_instructions("The user's OpenCode work sessions. Jarvis runs work for the user: start sessions, send them instructions, read their replies and report. Answer a session's permission requests only when Jar-vis hands you one as a \"Permission request:\" message; otherwise the user answers them.")
    }
}

/// The app's settings, read without creating or changing the file.
fn read_config() -> Config {
    jar_vis_lib::config::read_saved().unwrap_or_default()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let tools = WorkTools::new(Work::new(&read_config()));
    let service = tools.serve(rmcp::transport::stdio()).await?;
    service.waiting().await?;
    Ok(())
}
