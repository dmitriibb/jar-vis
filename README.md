# Jar-vis

Jar-vis is a voice companion for [OpenCode](https://opencode.ai). Hold to talk, release to send, and follow the conversation or hear a short reply.

| Client | Where speech and chat run |
| --- | --- |
| **Desktop** | Windows and macOS app with local speech models. It connects directly to OpenCode. |
| **Web** | Browser companion. Jarvis Server connects to OpenCode and can run speech, document search, and explicit memory tools. |
| **Light** | Windows tray app that packages the Web interface and connects to an HTTPS Jarvis Server. |

Desktop microphone audio is processed on the computer. Web and Light send microphone audio to the configured Jarvis Server when speech is enabled. Transcripts, prompts, attachments, and retrieved passages used in a turn can reach the selected model provider.

## Desktop

**To install, follow [INSTALL.md](INSTALL.md).** One script per platform (`scripts/install-desktop-windows.ps1`,
`scripts/install-desktop-macos.sh`) checks and installs the tools, builds and installs the app, and sets up the data
folder, memory, speech models and OpenCode, then runs a smoke test. In OpenCode, asking to "install jarvis desktop" in
this repository does the same through the `install-jarvis-desktop` skill. **To update** an installed copy, follow
[UPDATING.md](UPDATING.md); what changed in each version is in [CHANGELOG.md](CHANGELOG.md). The macOS script has not run on a Mac yet.

For development, install the tools the same way, then:

```sh
cd assistant/app
npm ci
npm run tauri dev
```

Use `npm run bundle:windows` for Windows installers and their speech DLLs. From the repository root, `powershell -NoProfile -File .\assistant\app\copy-release.ps1` copies an existing build into `assistant/app/release-app/`. The standalone copy uses the same configured data folder and runtime settings.

For development without native speech dependencies, use `npm run tauri dev -- --no-default-features`. Frontend-only work can use `npm run dev` and open `/pet.html`, `/panel.html`, or `/settings.html` at `http://localhost:1420`.

### Using Desktop

- First launch sets up the data and projects folders, OpenCode, permissions, a push-to-talk key, and speech models. The default hotkey is Right Ctrl on Windows and Right Command on macOS.
- Hold the hotkey to record. A second key cancels the recording. Holding the hotkey while Jar-vis speaks interrupts playback. Typed prompts use the same session.
- Click the pet to show or hide the panel, double-click to repeat the last reply, and right-click for the menu. The panel's 🧠 drawer switches the agent, model and thinking level. Resolve permission prompts in the panel or by voice.
- Whole-utterance commands include “stop,” “mute,” “unmute,” and “repeat.” “Start new session” can be followed by the first prompt. While a turn is active, a new recording queues a prompt.
- Desktop can schedule one-off and repeating prompts in the session that requested them. It must be running to execute them. A missed run fires once when the app returns. Repeating tasks default to 24 hours, and a scheduled response cannot create more tasks. See the [scheduling rules](assistant/agents/_schedule-rules.md).

Desktop finds the OpenCode background service through `~/.local/state/opencode/service.json`. Settings → OpenCode can start or test the service and configure another instance. The panel lists only Jarvis chats (titled `jarvis - …` in OpenCode). A new chat works in the projects folder; "New chat in folder…" in the chat list picks another folder for it. Jarvis can start, read, message and stop your other OpenCode sessions for you; the Work window (the panel's ▦ button, ⋯ → All work, or the tray's Work…) shows them live, with their permission requests and a box to write to them directly. Use the panel or tray menu to open a chat in OpenCode Web, the TUI, or a configured OpenChamber. OpenCode owns transcripts.

Desktop settings live in `%APPDATA%\jarvis\config.toml` on Windows and `~/Library/Application Support/jarvis/config.toml` on macOS. Settings → Advanced opens config and logs. If a global key fails on Windows, check whether an elevated app is focused. On macOS, check Accessibility permissions. If OpenCode shows offline, use `opencode service status`.

### Folders

- **Data folder:** Jar-vis's own files: notes, the memory database, speech models, agent overrides and pets. Choose it in the first-launch wizard; Settings → General can move it (copy, check, switch) or switch to another one. It must be outside this repository, and its `README.md` describes the layout.
- **Projects folder:** new voice sessions start here, usually where your repositories are cloned.

### Memory

- Say "remember that…" and Jarvis saves the fact; later questions look it up by meaning, so "who maintains invoicing?" finds "Team Atlas owns billing-service". "Forget…" deletes a fact. Jarvis saves only when asked and never stores secrets.
- Memory is a local Postgres with pgvector plus the [knowledge service](services/knowledge/README.md), run with Docker Desktop. Embeddings are computed locally (bge-small-en-v1.5); nothing leaves the computer.
- Desktop writes `compose.yaml` and a generated `.env` (database password and service token) into the data folder's `db/`, starts the containers when memory is down, and writes a daily `pg_dump` into `db/backups/`, keeping seven. Settings → General shows the status and can turn memory off.
- The tools reach OpenCode through `~/.config/opencode/opencode.json`, where Desktop keeps only its own `jarvis_*` entries and leaves the rest alone; OpenCode merges it with your own `opencode.jsonc`. Without memory, Jarvis falls back to notes.
- The service image `jarvis-knowledge:local` is built from this repository: a dev build does it on first start, or run `docker build -t jarvis-knowledge:local -f deploy/Dockerfile.knowledge .` from the repository root.
- Docker Desktop asks once to share the `db/` folder, and remembers it. If you move the data folder and later delete the old one, choose "Remove from configuration" when Docker asks.

### The Jarvis agent, skills, and speech models

- Jar-vis talks to one OpenCode agent, `jarvis` (`assistant/agents/jarvis.md`): a local work assistant for quick lookups beside OpenCode and for running your work sessions. The voice and pet are chosen in Settings. Desktop appends the [voice reply rules](assistant/agents/_voice-rules.md) and [scheduling rules](assistant/agents/_schedule-rules.md).
- Bundled skills are under `assistant/skills/`. In agent and skill files, `{{data_dir}}`, `{{notes_dir}}` and `{{projects_dir}}` are replaced with this machine's folders.
- Startup and Re-sync install the agent and skills into OpenCode's global config (`~/.config/opencode/agents` and `skills`), so they work in every folder and in OpenChamber. Jar-vis records what it wrote in `jarvis-managed.json` there, and never overwrites or removes other files.
- To change the agent or a skill, or add a skill, put it in the data folder's `agents/` or `skills/` and press Re-sync (Settings → Advanced). A dev build reads the bundled files from the checkout, so edits there apply on Re-sync without a rebuild.
- For a custom pet, add `pets/<name>/pet.json` in the data folder with `name`, `size`, and `states`. Each state uses a `src` image. A horizontal sprite sheet also specifies `frames` and `fps`. Missing states fall back to `idle`.
- Change input and output models in Settings. Desktop checks downloaded models against their checksums and can unload idle speech engines.

## Web, Server, and Light

For a local text setup, start [Jarvis Server](services/server/README.md) and [Jarvis Web](assistant/web/README.md) with Node.js 22.16+. Each uses a local `.env` copied from its own template. Open `http://localhost:47833`, enter the server secret, and select a model under Settings → Backend.

Use the [Compose deployment guide](deploy/README.md) for a LAN server, HTTPS, backups, and provider sign-in. See [Jarvis Light for Windows](assistant/light/README.md) to connect the native client.

- [CPU speech](services/speech/README.md) covers English/Russian streaming Vosk input and Piper output.
- [Chat attachments](docs/CHAT_ATTACHMENTS.md) covers supported formats, provider access, and retention.
- [Knowledge service](services/knowledge/README.md) covers keyword retrieval, source inspection, and explicit personal memory through MCP. Semantic embeddings remain planned.

## Development

- [Desktop testing](docs/TESTING.md) covers automated and manual checks.
- [Desktop design record](docs/PLAN.md), [server and knowledge roadmap](plan.agentic-rag.md), and [Light roadmap](plan.light-jarvis.md) record design decisions and remaining work.
- [Utilities](utils/README.md) includes the OpenCode session cleanup tool.

Keep deployment addresses, private hostnames, tokens, transcripts, uploaded files, and backups in local configuration or private storage. Use placeholders and synthetic fixtures in this public repository.
