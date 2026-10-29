# Desktop design record

The original desktop proposal targeted OpenCode 1.x. The implemented Desktop architecture uses OpenCode 2.x and is independent of the optional LAN server. Start with the [Desktop guide](../README.md#desktop) and [test checklist](TESTING.md) for current operation.

## Desktop contracts

- Tauri owns the native pet, window behavior, global press/release hotkey, and audio capture/playback. Svelte owns the pet, panel and settings views. The Rust orchestrator drives recording, transcription, prompting, interruption, permissions and replies.
- The OpenCode adapter discovers the per-user background service and uses authenticated v2 `/api` calls. Workspace calls use `location[directory]`. Prompts target a session, and interruption uses its `interrupt` operation. The adapter normalizes OpenCode execution, tool and text events.
- Tauri sends a shared `snapshot` for UI state. Metering, progress and settings-tab events travel separately. The frontend mock supports development without Tauri.
- The default workspace groups Desktop sessions, using scoped OpenCode configuration generated from the source agents and skills. Attach mode stays in the selected project's session and requests speech-friendly output without changing that project's agent.
- Transcription and synthesis are local. Speech engines load lazily and can release memory on idle. The opening reply is spoken, and the full response remains available in the panel and OpenCode. See [voice rules](../assistant/agents/_voice-rules.md).
- Scheduled prompts are Desktop-owned and retain their originating session. See [schedule rules](../assistant/agents/_schedule-rules.md). User permission decisions are passed back to OpenCode.

## Deferred work

A production Codex adapter, Linux support and global hotkey suppression remain outside the current Desktop implementation. macOS build and physical voice acceptance remain unverified in the project records.

The [optional server and knowledge plan](../plan.agentic-rag.md) and [Light client plan](../plan.light-jarvis.md) cover the separate deployments. The original Desktop proposal remains in this file's Git history.
