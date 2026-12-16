# Changelog

What changed in each version of Jarvis Desktop (the Jar-vis app in `assistant/app`, its setup and its OpenCode
agent). Newest first. How to update an installed copy, and the steps each version needs, are in
[UPDATING.md](UPDATING.md).

The version is set in `assistant/app/package.json`, `assistant/app/src-tauri/Cargo.toml` and
`assistant/app/src-tauri/tauri.conf.json`. Only the maintainer starts a new version. Until then, every change is
listed under the current version below.

## 0.2.0 (current)

### Pet and logs

- The pet shows no line when idle (no more "hold secondary click to talk"). It shows a short line only for something
  that matters: an error, a permission request, offline, your words while you talk, work in progress, queued
  messages.
- Background warnings, such as problems syncing the agent and skills into OpenCode, go to the log only. The pet no
  longer shows them.
- New **Settings → Logs**: warnings and errors from the last days, newest first. "Show everything" adds the info
  lines. Buttons: Refresh, Open logs folder.

### OpenCode config

- `~/.config/opencode/opencode.json` is shared. Jar-vis now changes only its own `jarvis_*` entries there (the
  memory and work tools and the permission that hides the work tools from other agents) and keeps everything else
  OpenCode or you put there. The warning that this file "was edited after Jar-vis wrote it" is gone. Uninstall takes
  out only the `jarvis_*` entries, and removes the file only when nothing else is left in it.

### Voice

- The voice chosen in Settings → Voice output is used from the next answer. Before, the agent's own voice setting
  always won, so changing the voice seemed to do nothing.
- Speech input was already fine: a new speech recognition model loads on the next use.

### One agent: Jarvis

- Personalities are gone. Jar-vis talks to one OpenCode agent, `jarvis`.
- The second personality, Pixel, is removed. The `pixel.md` that Jar-vis installed into
  `~/.config/opencode/agents/` is removed on the next start or setup.
- The voice, speed and pet come only from Settings. The agent file no longer sets them (its `jarvis:` block is
  gone; one in your own override is ignored).
- Settings → "Personality & pet" is now **Pet** (the pet skin). The tray has no Personality menu.
- **Re-sync agent & skills** moved to Settings → Advanced.
- Config: `active` under `[persona]` is no longer used; an old value is ignored and dropped on the next save.

### Chats

- **New chat in folder…** in the chat list and the ⋯ menu: pick a folder, and Jar-vis starts a Jarvis chat that
  works there instead of in the projects folder. The header shows `attached: <folder>`, and the chat is listed with
  the others.
- A Jarvis chat in another folder keeps the Jarvis agent. Before, Settings → OpenCode → "Agent to switch attached
  sessions to" could replace it.

### Versions

- Versions, this changelog and [UPDATING.md](UPDATING.md).
- `jarvis-setup setup` records the installed version and commit in `installed.json` next to `config.toml`;
  `jarvis-setup check` reports it. Settings → Advanced shows the app's version.

### Setup

- When OpenCode still has the projects folder as it was before setup changed the agent, `jarvis-setup check`
  reloads that folder itself (`FIXED agent`) instead of asking you to restart OpenCode's service. Setup retries
  when OpenCode is slow to answer, and says so when it cannot reach it.

## 0.1.0

Everything up to Git commit `e2fc7d8` on `main`, the last commit before versions were tracked. It does not write
`installed.json`.

- **Jar-vis Desktop v2** on Windows (macOS from the same sources): a pet on the desktop, a chat panel, push-to-talk
  with local speech recognition (Parakeet, Whisper) and local voices (Piper), streaming spoken answers, scheduled
  tasks, and Settings.
- **Data folder** with notes, speech models, agent and skill overrides, pets and the memory database.
- **Memory**: Postgres with hybrid search in Docker, the `jarvis_memory` tools, notes in memory search, backups and
  restore, and a memory viewer in Settings.
- **The `jarvis` agent and its skills**, installed into OpenCode's global config so they work in every folder and in
  OpenChamber.
- **Jarvis work**: Jarvis chats (`jarvis - …` in OpenCode), the `jarvis_work` tools to see, start, read, message and
  stop OpenCode sessions, work updates and notifications, the Work window with a tree of chats and their sessions,
  and "Jarvis decides" for permission requests (Settings → Work).
- **Automatic installation**: the install scripts, `jarvis-setup` (`setup`, `check`, `move-data`,
  `restore-memory`, `uninstall`), the doctor scripts and automatic uninstall.
