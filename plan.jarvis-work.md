# Jarvis manages OpenCode work sessions

Date: 2026-12-13. Status: S0–S4 done and installed on Windows (2026-12-13: install and smoke test all OK, `jarvis_work connected`, the 7 older Jarvis chats marked and prefixed). Open: S0's live OpenChamber check after an OpenChamber restart; S5, the voice checks by the user; S6 docs.

## 1. Goal

Today: user → OpenChamber → OpenCode agents.
With this feature: user → Jarvis → OpenCode agents. OpenChamber stays, and the user can switch between the two
on the same session at any time.

Jarvis works like the user's assistant: the user is the boss and gives work, Jarvis runs it without asking for
confirmation. It can:

- see the user's OpenCode sessions and what each one is doing;
- start a session in a task folder (usually a folder with a few repositories cloned inside) with a chosen agent and
  model, and give it an instruction;
- read a session's replies;
- send further instructions to a session, or stop it;
- run multi-step work across several sessions, moving to the next step when a session finishes;
- tell the user when a session finishes (with a short summary of its reply), fails or waits for a permission.

Example of multi-step work, as the user would say it:

> We need to check how this feature works. Create a new session with model Luna and make it read the
> documentation. When it is done, make it save what it found into an md file. Then start another session with
> Opus, give it that file and make it fix the issue.

Shorter examples: "What's running right now?", "What did the billing session say?", "Tell it to update the
changelog too.", "Stop the order-service session."

## 2. Terms

| Term | Meaning |
|---|---|
| Jarvis chat | An OpenCode session created by Jar-vis for talking to Jarvis (the `jarvis` agent). Its OpenCode title starts with `jarvis - `. |
| Work session | Any other top-level OpenCode session, usually in a task folder with the `build` or `plan` agent. |
| Managed session | A work session linked to a Jarvis chat: Jarvis started it, sent it a message, or was told to watch it. |
| Task folder | A folder under the projects folder holding one or more repositories, for example `<projects>/bug-123/` with `order-service/` and `billing-service/` inside. |

A Jarvis chat can manage many work sessions. A work session is managed by at most one Jarvis chat at a time.

## 3. What was found (2026-12-13, this Windows machine)

- Jar-vis talks to the OpenCode service (`opencode serve --service`, found through `service.json`). Its backend
  already lists, creates and reads sessions, sends prompts, aborts, answers permissions and reads the event stream
  (`backend::AgentBackend`). Today this is only used for the Jarvis chat itself.
- OpenChamber 2.10 ran its own OpenCode server, separate from the service. Both use the same OpenCode data, but
  live progress does not cross between them, and two servers driving one session could conflict.
- **OpenChamber can use the same service instead**: its setting `useGlobalOpenCodeService` in
  `~/.config/openchamber/settings.json` makes it connect to the running `opencode serve --service`, the one Jar-vis
  uses. If the service is older than the OpenCode CLI, OpenChamber restarts it with the CLI's version. Turned on
  during S0 (the old file is kept as `settings.json.before-jarvis-work.bak`); it takes effect when OpenChamber
  restarts. Still to check: live updates both ways.
- The panel window is 390×440, too small for a work overview, so the overview gets its own window.

S0 results on OpenCode 2.5.1 (checked with a scratch session and a scratch MCP server, both deleted afterwards):

- **MCP tool calls carry the calling session**: `params._meta["ai.opencode/sessionID"]`. So the `jarvis_work`
  server knows which Jarvis chat called it.
- **Sessions carry metadata** (`metadata`, opaque to OpenCode), set on create or with `PATCH /api/session/{id}`, and
  announced by `session.metadata.updated`. Links are stored there; no file of our own is needed.
- **Messages carry metadata too**: `metadata` on `POST /api/session/{id}/prompt` is stored on the message, and the
  model does not see it. Messages Jarvis sends are marked with it, so the app can tell Jarvis's turns from the user's.
- **Busy sessions queue**: a prompt goes to the session's inbox. `delivery: "queue"` waits until the agent finishes;
  `"steer"` (the default) reaches the agent before its next model call, even mid-work.
- **One list for all folders**: `GET /api/session` without `directory` returns top-level sessions of every folder
  (child sessions are left out). `Session.Info` has `outcome` (succeeded, failed, interrupted), `time.busy`,
  `time.idle` and `time.viewed`; `GET /api/session/active` lists running ones.
- **Titles**: a session created without a title gets one from OpenCode after its first reply (about 4 s,
  `session.renamed`). `PATCH {title}` renames it.
- **The event stream (`/api/event`) has no folder filter**, so one subscription sees every session.
  `session.tool.success` carries the tool output.
- OpenCode 2.5 calls MCP tools through its `execute` code tool (`tools.<server>.<tool>()`), so tool events show
  `execute`, not the MCP tool's name. Watching events for tool names would not have worked; `_meta` makes it
  unnecessary.
- Not used: `parentID` creates a child session that wakes its parent with its last reply. Children run in the
  parent's folder and show as sub-agents, not as normal sessions in OpenChamber.

## 4. One server, two front ends

With OpenChamber on the shared service there is one OpenCode server, so:

- Every session shows live in both OpenChamber and Jar-vis: streaming text, tools, permissions, finished state.
- OpenCode runs one turn at a time per session, so nothing conflicts at the server level. If both sides send at
  once, the second message goes to the session's inbox.
- A permission answered in OpenChamber disappears from Jar-vis, and the other way round.
- Who writes does not change who manages a session. The user can continue a managed session in OpenChamber and give
  it back to Jarvis later ("Jarvis, continue with the billing session"). Jarvis reads the whole transcript, including
  the user's own messages, before acting on it.
- Jarvis reports finished turns that it started. Turns the user started in OpenChamber update the Work window
  quietly, because the user was there. If a step of Jarvis's plan was waiting on that session, the user tells Jarvis
  to continue.
- Jarvis chats are meant for Jar-vis. They show in OpenChamber with the `jarvis - ` prefix so they are easy to tell
  apart and leave alone.

## 5. Design

### 5.1 Jarvis chats and the session list

- A Jarvis chat's OpenCode title is `jarvis - <topic>`, for example `jarvis - investigating bug 123`.
- The panel's session list shows only Jarvis chats, without the prefix: `investigating bug 123`. Regular work
  sessions are not listed there; they live in the Work window.
- A Jarvis chat is marked with session metadata `{"jarvis": {"role": "chat"}}`; that mark, not the title, decides
  what the panel lists.
- OpenCode names a session after its first reply. When `session.renamed` arrives for a Jarvis chat without the
  prefix, the app renames it to `jarvis - <title>`. Existing chats with the `jarvis` agent get the mark and the
  prefix once, during setup.
- Renaming a Jarvis chat in OpenChamber keeps it in the panel list (the metadata mark stays); the app shows the
  title without a leading `jarvis - `.

### 5.2 Tools for the `jarvis` agent: a `jarvis_work` MCP server

A small stdio MCP server, a new binary `jarvis-work` shipped with the app (like `jarvis-setup`). OpenCode starts it.
It finds the service through `service.json` and reuses the app's `backend::opencode` client. It works whenever
OpenCode runs, `jarvis-setup check` can test it, and it needs no port or token. Only the `jarvis` agent gets these
tools, and they run without asking.

| Tool | What it does |
|---|---|
| `list_folders` | Task folders under the projects folder, with the repositories inside each. |
| `list_models` | Models that can run agents, so "Luna" or "Opus" can be matched to a real model. |
| `list_sessions` | Recent top-level work sessions in all folders: id, title, folder, agent, model, status (working, waiting for permission, idle, failed), last update, and which Jarvis chat manages it. Filter by folder or status. |
| `read_session` | The last messages of a session (the user's and the agent's), its status, the tool it is running and pending permissions. Long replies are cut to a limit, with a way to read further back. |
| `start_session` | Create a session in a task folder with an agent (default `build`), a model and a title, and send the first message. |
| `send_to_session` | Send a message. When the session is busy it waits in the inbox until the current work ends; with `now: true` it reaches the agent mid-work (OpenCode's steer). |
| | A model name that matches several models picks the shortest id ("luna" → `gpt-6-luna`, not `gpt-6-luna-fast`), then the provider of Jarvis's own model; a remaining tie is an error listing the keys. |
| `stop_session` | Abort the current turn. |
| `watch_session` / `unwatch_session` | Start or stop managing an existing session, for example one the user started in OpenChamber. |

**Answering permissions** (added 2026-12-14 at the user's request; the first design left it out). Settings → Work
chooses who answers permission requests that come up in turns Jarvis started in sessions it manages:

- `me` (default): the user, through the bell, the Work window or OpenChamber.
- `jarvis`: Jar-vis checks the request against two lists the model cannot override, then:
  - **never allow** (defaults: force pushes, `rm -rf`, recursive `Remove-Item`): Jar-vis rejects it at once, adds a
    notification and says so;
  - **always ask** (default: `external_directory`, anything outside the session's folder): it goes to the user;
  - anything else: Jar-vis sends the managing chat a "Permission request: …" message, and Jarvis answers with the
    tool `answer_permission` (allow once or reject, with a reason). The tool reads the settings again and refuses
    requests on either list and sessions the chat does not manage. Each decision goes to
    `work-decisions.jsonl` in the settings folder, and the app turns it into a "permission answered" notification
    with the reason.

Patterns: `*` is any text, case is ignored; a pattern matches the request's kind (`bash`, `edit`), any target
(the command or file) or `kind: target`. Never allow wins over always ask.

### 5.3 Links: which Jarvis chat manages what

Everything lives in OpenCode's own session and message metadata, so OpenChamber, the app and the MCP server all see
the same state, and nothing new goes into the data folder:

- The MCP server reads the calling Jarvis chat C from `_meta["ai.opencode/sessionID"]`.
- `start_session`, `send_to_session` and `watch_session` set the work session's metadata to
  `{"jarvis": {"managedBy": C}}`; `unwatch_session` removes it. Other metadata keys are kept.
- Each message Jarvis sends carries `{"jarvis": {"from": C}}`. A turn whose last user message has this mark is a
  Jarvis turn; the app reports only those (section 4).

### 5.4 Work updates: summaries and multi-step work

When a turn that Jarvis started in a managed session finishes or fails, the app sends the managing Jarvis chat an
automatic message, marked as a work update:

> Work update: "read the docs" in bug-123 finished. Its last reply: … (cut to a limit). Tell the user in one or two
> sentences what it found. If your plan has a next step that waited for this, do it now.

- Jarvis answers that message like any other: it speaks a short summary ("The docs session finished: retries are
  configured per client, not globally.") and, if a plan step was waiting, starts it at once.
- This is how multi-step work runs. The plan lives in the Jarvis chat's conversation; Jarvis states it as a short
  numbered list when it starts, so the user sees it in the panel.
- The update is sent with `delivery: "queue"`, so if the Jarvis chat is busy (the user is talking to it), OpenCode
  holds it until the chat is idle.
- It carries the message metadata `{"jarvis": {"workUpdate": true}}`. In the panel it shows as a small
  "⚙ work update" line, not as the user's words.
- Each summary is one model call by Jarvis, so it uses some tokens and a few seconds per finished turn. The user
  chose this.
- Jarvis may also decide the next step itself when it serves the goal the user gave. Example: a session finished a
  feature; Jarvis judges it good enough, tells that session to commit and push so it deploys to the dev server, then
  starts another session that waits for the deployment and runs the tests. The work sessions' own OpenCode
  permissions still apply, so anything they must ask about comes to the user.

### 5.5 Notifications

- A bell in the panel header with the number of unread notifications. The pet shows the same number when the panel
  is hidden.
- A notification is added when a managed session finishes (with Jarvis's summary), fails, or waits for a
  permission, and when Jarvis needs an answer from the user to continue a plan.
- Clicking the bell opens a short list. Clicking a notification opens the Work window at that session.
- A notification clears when it is opened or no longer true (a permission answered anywhere, a failed session
  resumed).
- Spoken: the summary is spoken as part of the work update; a permission or failure is announced in one short line
  if speech is on and nothing else is speaking.

### 5.6 Panel header

- **Work button:** the number of work sessions the current Jarvis chat manages, with a dot when one needs the user.
  Disabled, with the tooltip "This chat manages no work yet", when there are none. Opens the Work window filtered to
  this chat.
- **Bell:** see 5.5.
- **⋯ menu → All work:** opens the Work window showing all managed sessions of all Jarvis chats, even when the
  current chat manages nothing.

### 5.7 The Work window

A new resizable window (about 960×640), like Settings.

- **Top:** a filter: "This chat", "All managed" and "All sessions" (every recent session, each with a Watch button).
- **Left:** a tree (asked for by the user after the first real run): each Jarvis chat is a root, with lines to the
  sessions it manages, numbered in the order it started them; the lines take the colour of a working or
  needs-you session. Unmanaged sessions sit under "Not managed by Jarvis" in "All sessions". Selecting a chat shows
  its conversation (Jarvis's plan and the work updates) and a "Show in the panel" button. The cards
  below describe the session nodes.
- **Session nodes:** cards for the sessions. Each card shows the title, task folder, agent and model, a status chip (working
  with the current tool, waiting for permission, finished and unread, failed, idle), the managing Jarvis chat and
  the time of the last change. Needs-you items come first.
- **Right:** the selected session:
  - its transcript, live while it works (text and tool lines), with Jarvis's and the user's messages marked;
  - a pending permission with Allow once, Always and Reject;
  - a message box to write to the session directly;
  - Stop, Unwatch, and Open in OpenChamber (a link if OpenChamber supports one, otherwise it opens OpenChamber and
    copies the session title).

### 5.8 Changes to the `jarvis` agent

- When to use the work tools, with the examples in section 1.
- Pick the task folder from the user's words; ask only when no folder fits or several do.
- Match model names ("Luna", "Opus") with `list_models`; ask only when the match is unclear.
- Resolve "it" and "that session" to the managed session talked about last; ask when unclear.
- Turn spoken requests into clean, complete instructions without changing their meaning. The panel shows the exact
  text sent.
- For multi-step work, state the plan as a numbered list, run the steps in order, and continue on work updates.
  Give a session the paths of files that earlier steps produced.
- Read a session before saying what it did. Never answer permissions.

## 6. Steps

| Step | Work | Done when |
|---|---|---|
| S0 | Spike. Turn on OpenChamber's shared service and check live updates both ways. On OpenCode 2.5.1: sessions across folders with status; events for sessions in other folders; tool output in tool events; the session title event and rename call; prompting a busy session; whether MCP servers learn the calling session; whether OpenChamber opens a session by link. | Done 2026-12-13: section 3. Open: OpenChamber live updates after its restart. |
| S1 | Backend: sessions of all folders, session title and metadata updates, the `session.renamed` event; Jarvis chats created with the chat mark, prefixed when OpenCode names them, older `jarvis`-agent chats marked on connect (`chats.rs`); the panel's dropdown lists only Jarvis chats, without the folder picker. Status tracking and transcript tails moved to S3, where they are used. | Done 2026-12-13: unit tests, `npm run check`, panel preview, and the live test's new chat checks. |
| S2 | `jarvis-work` MCP binary (`work.rs`, `bin/jarvis-work.rs`, rmcp over stdio) with the tools of 5.2. `opencode.json` registers it with `codemode: false` and denies `jarvis_work_*` to every agent; the `jarvis` agent allows it and has a "Work sessions" section. `setup` and `check` report the work tools, `check` reports OpenChamber's shared-service setting; uninstall removes the registration with the other managed files. The installers stop running `jarvis-work` processes before replacing the app. Older Jarvis chats are marked by the app on connect, not by setup. | Done 2026-12-13: unit tests; the tools over stdio; in a scratch OpenCode folder a test agent started, read, messaged and listed a session (link metadata, `from` mark, title, model, agent all right) and `build` did not see the tools. Open: `check` on a real install. |
| S3 | Work updates and notifications in the app (5.4, 5.5). When a managed session ends a turn Jarvis started (the turn's message has the `from` mark), the app adds a notification and sends the managing chat a "Work update: …" message (metadata `workUpdate`) with the session id and its last reply: into the panel's own queue when that chat is on screen, otherwise through OpenCode's inbox (`delivery: queue`), and Jarvis's answer is spoken and becomes the notification's summary. Permission requests in such turns add a notification and a spoken line; an answer anywhere removes it. Notifications live in `notifications.json` in the settings folder (newest 50); the panel has a bell with the unread count and a list (open, mark all read, clear), the pet shows the count, and work updates show as "⚙ work update" lines. Opening a notification switches to its chat until the Work window exists (S4). | Done 2026-12-13: unit tests (notification store, turn info, update text, history), `npm run check`, panel and pet previews. Open: the live check in the installed app. |
| S4 | Panel header: a ▦ Work button with the number of sessions the chat manages and a dot when one needs the user (disabled when none), the bell, mute as an icon to save room, and ⋯ → All work. The Work window (`work.html`, `src/work/Work.svelte`): This chat / All managed / All sessions; cards sorted needs-you first; the selected session's transcript (Jarvis's, the user's and the agent's messages, tool lines), permission buttons, a message box (the user's own turn, so not reported back), Stop, Watch from this chat / Unwatch, Open in OpenChamber, Copy ID. The list and the open session are polled every 2.5 s. A notification opens the window at its session; the tray's "Attach to session…" became "Work…". The Settings → Sessions picker and its `list_projects`/`list_sessions` commands are gone. | Done 2026-12-13: `npm run check`, clippy, Work window and panel previews. Open: the live check in the installed app. |
| S5 | Agent rules (5.8) and the manual checks: the short examples and the multi-step example by voice, and continuing a managed session in OpenChamber and back. | They work end to end on Windows. |
| S6 | `docs/TESTING.md` and the v2 plan updated. | |

Each step is tested with unit tests and previews. The app is reinstalled only when the user asks.

## 7. Later

- **OpenCode's questions (forms).** Found in the first real run (2026-12-13): before its first web search OpenCode
  asks "Allow OpenCode to search the web?" as a form (`GET /api/session/{id}/form`, `metadata.kind:
  websearch.provider`). Jar-vis does not show forms, so the question went unanswered, was cancelled, and the
  work session's searches failed with "Web search cancelled". Show forms like permissions: in the panel for the
  current chat, and as notifications and in the Work window for work sessions.

- Jarvis creates a new task folder and clones the needed repositories into it (from the remotes of existing clones).
- Jarvis's plan steps shown as a checklist in the Work window.

## 8. Out of scope

- Jarvis choosing "always" for a permission; it only allows once.
- Sub-agent (child) sessions; only top-level sessions are listed.
- macOS (P7 of the v2 plan).

## 9. Decided

- The `jarvis - ` prefix is for Jarvis chats only (section 5.1). Work sessions that Jarvis starts keep normal
  titles, so they look like any other work in OpenChamber.

## 10. Privacy

Tests and docs use synthetic folders and repositories such as `bug-123`, `order-service` and `billing-service`.
Session ids, real repository names and transcripts stay out of Git.
