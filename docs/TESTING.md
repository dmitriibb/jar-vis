# Testing Jar-vis

## Automated

Run from `assistant/app/src-tauri`.

| Command | Covers | Needs |
|---|---|---|
| `cargo test --lib` | Voice command parsing, reply splitting, speech sanitizing, hallucination filter, config, persona sync, pet skins, model catalog and archive extraction, opencode event and message parsing | Nothing |
| `cargo test --test live opencode_round_trip -- --ignored --nocapture` | Service discovery, auth, event stream, agents, session create / list / prompt / delete | opencode running and signed in |
| `cargo test --release --test live speech_round_trip -- --ignored --nocapture` | Model download and checksum, Piper synthesis, resampling, transcription with the default model (Parakeet) | Network on first run (about 550 MB), or `JARVIS_MODELS_DIR` pointing at installed models |
| `cargo test --release --test live whisper_handles_silence -- --ignored --nocapture` | Silence is dropped, and Whisper is built optimized | Whisper base.en in `JARVIS_MODELS_DIR` |
| `cargo test --test live voice_latency -- --ignored --nocapture` | Per installed voice: load time, time to first audio of a sentence, real-time factor (must stay below 1) | Voices in `JARVIS_MODELS_DIR` (default: the repository's `models/`) |
| `cargo run --release --example stt_bench` | Speech-to-text bake-off: word error rate and delay after release on 30 work-style prompts spoken by the installed Piper voices; `STT_BENCH_LONG=1` adds long recordings decoded whole and split at pauses. Usage in the file header. | `JARVIS_MODELS_DIR` and `STT_BENCH` |
| `target/release/jarvis-setup check` | The installed setup: config and folders, memory health, models, OpenCode with the `jarvis` agent and `jarvis_memory` connected, and a speech round trip with the configured voice and speech model | A finished install |

`opencode_round_trip` fails when the model provider rejects opencode's credentials. Set
`JARVIS_ALLOW_PROVIDER_ERROR=1` to check everything except the model's answer.

Frontend types: `npm run check` in `assistant/app`.

Install scripts: `scripts/doctor-desktop-windows.ps1` (or `scripts/doctor-desktop-macos.sh`) runs every install step in
check-only mode, including `jarvis-setup check`. See [INSTALL.md](../INSTALL.md).

Memory service, from `services/knowledge` with its development database (`docker compose up -d --wait`):
`cargo test --locked --test memory -- --ignored --nocapture` covers keyword and meaning search, tags, corrections, the
`/memory/mcp` tools and forgetting. It downloads the 65 MB embedding model on the first run.

CI (`.github/workflows/ci.yml`) runs only when started by hand (Actions > CI > Run workflow), not on push. It runs the
frontend check, `cargo test --lib` and a debug build on Windows (and on macOS, Apple Silicon, when "Also build on macOS"
is ticked), plus the Web, Server and Knowledge tests on Linux. Live tests do not run in CI.

### Windows toolchain notes

`scripts/install-desktop-windows.ps1` sets the toolchain up; `scripts/doctor-desktop-windows.ps1` checks it.

- **LLVM must be 20.x.** `whisper-rs-sys` pins bindgen 0.71. With libclang 23 it turns `whisper_full_params` into an
  empty placeholder and the build fails with ``attempt to compute `1_usize - 264_usize` ``. After changing LLVM, run
  `cargo clean -p whisper-rs-sys`, because Cargo reuses the old generated bindings.
- **Create `target/debug/deps` before the first build.** Cargo 1.100 no longer creates it before build scripts run, and
  `sherpa-rs-sys` panics with "Failed to copy … cargs.dll" when it is missing.

### Baseline runs

| Date | Platform | Toolchain | Result |
|---|---|---|---|
| 2026-12-11 | Windows 11 x64 | rustc 1.100.1, LLVM 20.1.8, CMake 4.4.4, Visual Studio 2026, Node 24, OpenCode 2.5.1 | `cargo test --lib` 79 passed. `opencode_round_trip`, `speech_round_trip` and `whisper_handles_silence` passed. `npm run check` 0 errors. `tauri dev` starts and connects to OpenCode. Physical push-to-talk voice round trip works. |
| 2026-12-11 | Windows 11 x64 | same, after P1 | `cargo test --lib` 91 passed. Live `opencode_round_trip` with the global `jarvis` agent passed. Physical voice check: a new session starts in the projects folder with `jarvis`, and "Note that …" writes the data folder's `notes/` without a permission prompt. |
| 2026-12-11 | Windows 11 x64 | same, after P2 | `cargo test --lib` 91 passed, live `opencode_round_trip` passed, `npm run check` 0 errors. The brain drawer works in the real panel: agent, model and thinking level switch, and the choice survives a restart. |
| 2026-12-12 | Windows 11 x64 | same, Docker Desktop 29.10 (VMM) | `cargo test --lib` 94 passed; knowledge `cargo test`, clippy, `retrieval` and `memory` real-database tests passed. Postgres on a Windows bind mount survives container removal. Desktop starts memory, registers `jarvis_memory` in OpenCode, writes a daily backup. Jarvis sessions: remember, recall by a reworded question, forget, all without permission prompts. |
| 2026-12-12 | Windows 11 x64 | same, after P4 | `cargo test --lib` 102 passed. `voice_latency`: Piper lessac-medium first audio 62–70 ms, real-time factor 0.03; ryan-high 287 ms, 0.15; Kokoro int8 2.8 s, 1.18 (too slow on this CPU). Physical check: speech starts while the answer streams, and Right Ctrl silences it at once. |
| 2026-12-12 | Windows 11 x64 | same, after P5 | `cargo test --lib` 112 passed; live `speech_round_trip` (Parakeet) and `whisper_handles_silence` passed. `stt_bench`, 60 clips (lessac and ryan), word error rate and delay after release: Whisper base.en 4.5%, 870 ms; Whisper small.en 1.9%, 3205 ms; Parakeet TDT 0.6B v2 int8 2.3–3.0%, 150–200 ms; Parakeet 110M 3.8–5.5%, 52–74 ms; Moonshine base 6.0%, 98 ms; streaming Kroko 9.6%, 19 ms; streaming Zipformer and NeMo FastConformer over 20%. Long 20 s recordings with Parakeet 0.6B: decoded whole 1.6 s after release, split at pauses while held 0.27 s (0.41 s with loud room noise), error rate no worse. Physical check: live text shows while the key is held and the answer starts sooner. |
| 2026-12-12 | Windows 11 x64 | same, after P6 | `cargo test --lib` 113 passed. `install-desktop-windows.ps1 -NoLaunch` from a fresh clone (short path): build, per-user install, setup and smoke test pass; a re-run prints only OK lines in about 40 s; the doctor exits 0. A clone under a deep folder failed the whisper.cpp build on the 260-character path limit, now checked by the script. |
| 2026-12-12 | Windows 11 x64 | same, notes in memory search | `cargo test --lib` 116 passed; knowledge `cargo test` and clippy passed; real-database `memory` tests (facts, notes, line-ending migration check) passed. `jarvis-setup setup` indexes the notes folder; a jarvis session answered a reworded question from a note via `search_memory`; a deleted note drops out. |

## Manual checklist

Run this on each OS before a release. None of it can be automated, because it depends on real windows, keys and
audio devices.

### Install

- [x] A fresh clone in a new folder: the install script ends with "Jar-vis is installed" and the smoke test passes.
- [x] A second run of the script prints only OK lines and finishes in about a minute.
- [x] The doctor script changes nothing and exits 0.
- [ ] After `git pull` with a change under `services/knowledge`, a re-run rebuilds the memory image and memory stays up.
- [ ] `jarvis-setup move-data <folder>` moves the data folder; notes, memories and models still work after a restart.
- [x] In OpenCode, in this repository, "install jarvis desktop" loads the `install-jarvis-desktop` skill and runs the script.
- [x] When Jar-vis is running, the script closes it before installing.
- [x] `setup --no-memory` stops running memory containers; a later `setup` with memory on starts them, registers
      `jarvis_memory` again and reloads the projects folder in OpenCode, so `check` passes.

### Startup

- [ ] First launch opens the wizard, and `config.toml` is created with defaults.
- [ ] The tray icon appears. On macOS there is no Dock icon.
- [ ] A second launch does not start a second instance; it shows the pet.
- [ ] With opencode not installed, the pet shows "offline" and Settings → OpenCode says the binary was not found.
- [ ] With opencode installed but its service stopped (`opencode service stop`), Jar-vis starts it and connects.

### Focus (a showstopper if it fails)

Type continuously in an editor while doing each of these. No keystroke may be lost and the editor must stay focused.

- [ ] An answer arrives and the panel shows itself.
- [ ] A permission request appears.
- [ ] The pet changes state (listening, working, speaking, error).
- [ ] Click the pet, drag the pet, right-click the pet.
- [ ] Click into the panel's text box: now the panel has focus. Press Esc or click away: the panel gives it up.

### Push-to-talk

- [ ] Hold the key, speak, release: the transcript appears and is sent.
- [ ] With Parakeet (the default), the words appear on the pet and in the panel while the key is held.
- [ ] A long request (20 s or more, with pauses) is sent well under a second after release; the log line "transcribed … (… of it while held)" shows most of it was decoded while held.
- [ ] A repository name from the projects folder is spelled the way the folder is named.
- [ ] Switching to Whisper in Settings → Voice input still works (no live text there).
- [ ] A tap shorter than 0.3 s is ignored.
- [ ] Pressing another key while holding cancels the recording.
- [ ] Holding the key down for a long time produces one recording (key repeat is ignored).
- [ ] Try each candidate key: Right Ctrl, Right ⌘, F13, Pause. The key still reaches the focused app.
- [ ] Record a new key in Settings; it takes effect without a restart.
- [ ] Windows: the key is not seen while an elevated window has focus (expected, documented).
- [ ] The microphone indicator of the OS is on only while the key is held.
- [ ] Microphone permission denied: the pet shows a clear error, and nothing crashes.

### Turns

- [ ] "What is two plus two" creates a session in `sessions/` and the answer is shown and spoken.
- [ ] The same session is visible in the opencode TUI or web UI and can be continued there.
- [ ] "Start new session" creates a new one; "start new session, list the files" also sends the prompt.
- [ ] Speaking while a turn runs queues the prompt, and it is sent when the turn ends.
- [ ] "Stop" aborts a running turn.
- [ ] A command that needs permission shows the card; Allow once, Always and Deny all work; "yes" and "no" work by voice.
- [ ] Restart opencode in the middle of a turn (`opencode service restart`): Jar-vis goes offline, reconnects and recovers.
- [ ] Restart Jar-vis: it continues in the same session.

### Speech output

- [x] Speech starts while the panel still shows "working…" (the log says "speaking the intro … while the answer streams").
- [x] Pressing the push-to-talk key while it speaks silences it at once, and nothing more of that answer is spoken.
- [ ] A permission request during the intro is announced after the current sentence.

- [ ] The summary starts speaking within about a second of the answer arriving.
- [ ] Holding the key while it speaks stops it at once.
- [ ] Mute stops speech and frees the voice model's memory (check in Task Manager or Activity Monitor).
- [ ] "Repeat" and a double-click on the pet replay the last answer.
- [ ] Voice preview in Settings plays each installed voice.

### Settings and models

- [ ] Switching `base.en` to `small.en` downloads it and swaps it without a restart.
- [ ] Cancelling a download leaves no `.part` file behind.
- [ ] "New chat in folder…" opens a folder picker; the new chat runs the `jarvis` agent in that folder, shows
      "attached: <folder>" and is listed with the other chats.
- [ ] Choosing another voice in Settings → Voice output is used for the next answer, without a restart.
- [ ] After an update, `~/.config/opencode/agents/pixel.md` is gone and the tray has no Personality menu.
- [ ] Putting `jarvis.md` in the data folder's `agents/` and pressing Re-sync (Settings → Advanced) changes the agent's behaviour. In a dev
      build, editing `assistant/agents` and pressing Re-sync does too.

### Data and projects folders

- [x] A fresh install, or an upgrade from a v1 config with `home`, opens the wizard at Folders. An upgrade copies the
      models and notes and removes the generated agents from the old `sessions/.opencode/agents`.
- [ ] A folder inside the Jar-vis source checkout is refused as data folder.
- [ ] `opencode debug agents` run in the projects folder lists `jarvis`, and `~/.config/opencode/jarvis-managed.json`
      lists exactly the files Jar-vis installed. Your own agents and skills there are untouched.
- [x] A new voice session starts in the projects folder with the `jarvis` agent.
- [x] "Note that …" writes to the data folder's `notes/` without a permission prompt.
- [ ] Settings → General → Move to… an empty folder copies everything, switches, and keeps the old folder. A non-empty
      folder is refused. Notes and models work from the new place.
- [x] Changing the projects folder, model or agent does not reconnect to opencode.

### Brain drawer

- [x] The panel has one header row. ⏱ shows only when something is scheduled.
- [x] 🧠 lists agents with the Jarvis agent first and marked default, then models by provider.
- [x] Thinking shows only for a model with variants. A model without the current level resets it to default.
- [x] A new agent, model or thinking level applies to the next prompt and is still selected after a restart.

### Memory

- [x] With Docker running, Desktop creates `db/` in the data folder, starts the containers and shows "Running" in
      Settings → General. Docker asks once to share `db/`.
- [x] OpenCode lists `jarvis_memory` as connected; `~/.config/opencode/opencode.json` has the `jarvis_*` entries.
- [x] "Remember that …" saves a fact; a reworded question in a new session finds it; "forget …" deletes it.
- [x] The data survives `docker compose down` in `db/`, and Desktop starts memory again within a minute.
- [x] A backup appears in `db/backups/`.
- [x] `jarvis-setup restore-memory <file>` restores a backup (also one from before notes search), writes a
      `…-before-restore.dump` that undoes it, and leaves memory unchanged when the file is damaged.
- [x] `scripts/uninstall-desktop-windows.ps1` saves a `…-before-uninstall.dump`, removes the memory containers, the
      Jar-vis files in OpenCode's config (leaving the user's own) and the app, and keeps the data folder and settings;
      a re-run prints only OK lines; the installer then brings everything back. With Docker stopped, it asks to
      start Docker instead of leaving containers that would restart.
- [x] Settings → Memory lists the facts (newest first, with the total), finds one by a reworded search, Edit changes a fact's
      text and tags in place (found by its new meaning), and Forget asks once more before it deletes; the service's `/v1/memory` endpoints refuse requests without the token.
- [x] The memory image builds in about 4 minutes on Docker Desktop's 2 GB VM (two compile jobs; with one per CPU it
      stalled), and a rebuild reuses the compiled crates.
- [ ] Turning memory off in Settings stops the containers and removes `jarvis_memory` from `opencode.json`; turning it on restores both.
- [ ] A key added by hand to `~/.config/opencode/opencode.json` survives a Re-sync, and no warning appears on the pet.
- [ ] Settings → Logs lists recent warnings and errors; "Show everything" adds the info lines.
- [ ] A line added to a note in `notes/` is found by `search_memory` within a minute while Jar-vis runs, also when
      asked in other words; after the line is deleted it is no longer found.
- [ ] Move to… with memory running stops the database, copies it, and memory comes back from the new folder.
- [x] With the memory containers stopped, `check` reports memory as down (not the stale "connected" from OpenCode),
      and the jarvis agent says memory is unavailable and looks in local files instead.
- [ ] With Docker stopped, voice still works and Jarvis falls back to notes.

### Attach mode

- [ ] Attach to a session in another project and ask "what did we just change?": the answer uses that session's context.
- [ ] The attached session's own UI shows the voice messages.
- [ ] Detach returns to the previous workspace session.

### Endurance

- [ ] Sleep the machine for a while with Jar-vis running. After waking, the first key press works.
- [ ] After 50 turns, memory use is stable.
- [ ] Left idle for several days, it still responds on the first press.
