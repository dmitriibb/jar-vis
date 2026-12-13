# Jarvis Desktop v2: a local work assistant on Windows and macOS

Date: 2026-12-12. Status: P0–P6 done on Windows (P3 with a few manual checks open); macOS CI waits for the push of `main`; the macOS
install script waits for P7.

- **P6 on Windows (automatic installation):**
  - `jarvis-setup` (`src-tauri/src/bin/jarvis-setup.rs`) does what the app knows how to do, so both platform scripts
    stay thin: `setup` (data and projects folders, `config.toml` with the wizard's answers, memory, speech models,
    agents, skills and memory tools in OpenCode), `check` (the smoke test, ending with a speech round trip) and
    `move-data` (the CLI form of Settings → Move data folder). It prints the scripts' `OK` / `FIXED` /
    `ACTION NEEDED` lines.
  - `scripts/install-desktop-windows.ps1`: prerequisites, build (skipped when newer than the sources), silent
    per-user NSIS install into `%LOCALAPPDATA%\Jar-vis`, `jarvis-setup setup`, `jarvis-setup check`, launch.
    `scripts/install-desktop-macos.sh` follows the same steps with Homebrew and `/Applications`; its first run is P7.
  - The memory image carries a hash of its sources as a label, so re-runs skip the build and `git pull` with a
    changed service rebuilds it; `docker compose up` then recreates the container.
  - `INSTALL.md` (steps, expected output, what to do for each `ACTION NEEDED`, upgrade, move, uninstall), the
    repository skill `.opencode/skills/install-jarvis-desktop` (OpenCode 2.5 lists skills; markdown commands in
    `.opencode/commands` are not loaded), and the AGENTS.md rule that setup changes update all of them together.
  - Checked on Windows: a fresh clone in a new folder installs, sets up and passes the smoke test in about 25
    minutes (`-NoLaunch`); a re-run prints only OK lines in about 40 s; the doctor changes nothing. The C++ build
    fails past Windows' 260-character path limit, so the script asks for a checkout path of at most 70 characters.
- **P6 checked in OpenCode:** "install jarvis desktop" in an OpenCode session (OpenCode 2.5.1, the build agent) loads
  the repository skill, reads `INSTALL.md`, runs the script with `-NoLaunch` when asked not to start the app, and
  reports the result. Found and fixed on the way: OpenCode stops a background command at its time limit (the skill
  now asks for 60 minutes); the script could report a just-closed Jar-vis as "another copy is running"; `setup
  --no-memory` left running containers up; `setup` did not reload OpenCode after changing the memory registration;
  `check` trusted OpenCode's stale "connected" while memory was down; and the agent fell back to notes only when
  the memory tools were missing, not when they failed.
- **P6 open:** the first macOS run (P7), and the P3 manual checks that need a person: the memory switch in Settings,
  moving the data folder while memory runs (Docker Desktop's file-sharing prompt), and voice with Docker stopped.

- **P5 on Windows (speech input):**
  - Bake-off with `src-tauri/examples/stt_bench.rs` (30 work-style prompts spoken by two Piper voices, 60 clips):
    | Engine | Word error rate | Delay after release |
    |---|---|---|
    | Whisper base.en (old default) | 4.5% | 870 ms |
    | Whisper small.en | 1.9% | 3205 ms |
    | Parakeet TDT 0.6B v2 int8 | 2.3–3.0% | 150–200 ms |
    | Parakeet TDT 110M int8 | 3.8–5.5% | 52–74 ms |
    | Moonshine base int8 | 6.0% | 98 ms |
    | Streaming Zipformer (Kroko 2025) | 9.6% | 19 ms |
    | Streaming Zipformer 2023, NeMo FastConformer 480 ms | over 20% | under 50 ms |
  - The true streaming models are fast but far less accurate, and they cut the ends of utterances. Parakeet TDT 0.6B
    is the new default. It is offline, so "streaming" is done around it instead of a `StreamingSttEngine` trait:
    - Live text: every 0.6 s while the key is held, the audio so far is re-decoded and shown on the pet and the panel.
    - Settling at pauses (`stt::segment`): once a quiet stretch of 0.35 s appears after at least 2 s of speech, the
      audio up to it is decoded for good. After release only the rest is decoded. Long 20 s recordings: 1.6 s after
      release when decoded whole, 0.27 s when split at pauses, with no more errors.
    - Hotwords need beam search, which the NeMo models do not support in sherpa-onnx 1.12.9. Instead
      `stt::vocab` respells the user's vocabulary and the projects folder's repository names after decoding.
  - Folder models: an STT catalog entry may name an `archive_root`; it installs as `models/stt/<id>/`, and a folder
    model runs on sherpa-onnx (Parakeet or Moonshine) while a file model runs on Whisper, which stays available.
  - The bundled sherpa-onnx (1.12.9, through sherpa-rs 0.6.8) cannot run the 2026 Nemotron streaming or
    Parakeet-unified models. Recheck when sherpa-rs moves to a newer sherpa-onnx.
- **P5 open:** repeat `stt_bench` on the M3 in P7.

- **P4 on Windows (streaming speech):**
  - `reply::IntroStream` hands out the spoken intro sentence by sentence from the text deltas, with the rules of
    `reply::split`: stop at the separator, a code fence, 50 words or `max_spoken_chars`; without a separator only the
    first two sentences of the first paragraph, later ones held until a separator releases them.
  - The TTS worker takes an utterance as a stream of sentences (`TtsHandle::begin` / `SpeechStream::say`); each is
    synthesized on arrival and queued behind the one playing. Interrupting bumps the generation and stops the sink.
  - The orchestrator streams only its own turns, speaks the summary at the end only if nothing streamed, preloads the
    voice when a turn is sent, silences the rest of the intro on barge-in, stop, abort and permission replies, and
    queues a permission announcement after the current sentence.
  - Measured: Piper lessac-medium gives first audio 62 ms after a sentence arrives and a real-time factor of 0.03,
    so the sherpa-onnx callback API was not needed. On a real question speech began 1.3 s before the turn ended;
    the model writes its final text fast, so the gain grows with longer answers.
  - Jarvis may run read-only `git -C <folder> …` commands without asking.
  - Voice bake-off on Windows (`voice_latency`): Piper lessac-medium first audio 70 ms, real-time factor 0.03;
    Piper ryan-high 287 ms, 0.15; Kokoro int8 2.8 s, 1.18 (slower than real time, so streaming would pause). The
    user listened to samples and kept lessac-medium as the default.
- **P4 open:** repeat the bake-off on the M3, where Kokoro may be fast enough.

- **P3 on Windows (memory):**
  - The knowledge service gained tags, a keyword index and local embeddings (fastembed, bge-small-en-v1.5 quantized,
    384 dimensions, in-process ONNX) with hybrid search by reciprocal rank fusion. Existing facts are kept and embedded
    in the background. A second MCP endpoint, `/memory/mcp`, has only `remember`, `search_memory`, `list_memory` and
    `forget`; `/mcp` for the home server is unchanged.
  - `deploy/desktop/compose.yaml`: Postgres (pgvector) and the service, run from `<data>/db` with a generated `.env`.
    Only the service port is published, on loopback (47833). The image moved to Debian 13, because the prebuilt ONNX
    runtime needs glibc 2.38.
  - Desktop supervises memory: starts it when down (a dev build also builds the image), re-applies a changed compose
    file, makes a daily `pg_dump` (seven kept), stops the database before a data-folder move, and shows the status in
    Settings → General with an on/off switch.
  - OpenCode registration through a Jar-vis-owned global `opencode.json` (v2 `mcp.servers`, `codemode: false`),
    tracked in `jarvis-managed.json`. OpenCode merges it with the user's `opencode.jsonc`, which stays untouched.
  - Verified: the bind-mount risk did not happen on Windows (Docker VMM); real-database tests; Jarvis sessions remember,
    recall a reworded question and forget, without permission prompts; data survives container removal.
  - Found on the way: Docker Desktop (VMM) adds every bind-mounted folder to its file sharing list and refuses to start
    when one is deleted. So only `<data>/db` is mounted, and the embedding cache (which needs symlinks) is a named
    volume. Also: `.gitattributes` keeps PDF fixtures binary on Windows checkouts.
- **Notes in memory search (W3 item 6):** Desktop mirrors `<data>/notes` into the memory service (upload when a note's
  hash changes, delete when it disappears, checked every minute while Jar-vis runs, first done by `jarvis-setup setup`).
  The service splits each note into list items and paragraphs (headings kept as context), embeds them like facts, and
  `search_memory` returns matching lines under `notes` next to the facts. A dedicated table instead of the document
  importer: the importer is keyword-only and built for rulebooks, and its `search_knowledge` tool is not on the
  Desktop memory endpoint. Checked: real-database tests, `jarvis-setup setup`/`check`, and a jarvis session that
  answered a reworded question from a note. Found on the way: sqlx refused to start when a migration file's line
  endings changed between checkouts (CRLF on Windows); the service now accepts a checksum that matches the other line
  endings, and `.gitattributes` keeps migrations LF.
- **Restore from backup (W3 item 8):** `jarvis-setup restore-memory [file|--list]` saves the current memory as a
  safety dump, restores the backup into a side database and swaps it in only when that worked, then re-indexes notes.
  Checked: a round trip leaves the data identical, a damaged file changes nothing, and a backup from before notes
  search is migrated on start.
- **Uninstall:** `scripts/uninstall-desktop-{windows.ps1,macos.sh}` quit the app, run `jarvis-setup uninstall` (a
  last memory backup, the containers removed, Jar-vis's unchanged files taken out of OpenCode's config) and remove
  the app; the data folder and settings stay. Checked on Windows, including a re-run and a reinstall afterwards.
- **Memory viewer:** Settings → Memory lists the facts, searches them like the agent does (by meaning and words),
  edits a fact's text and tags in place, and forgets one after a confirmation. The service has plain `/v1/memory` endpoints for it (`memory_api` capability);
  an older service image gets "run the installer again". The image build is limited to two compile jobs (Docker
  Desktop's 2 GB VM stalled with one per CPU) and keeps compiled crates in a BuildKit cache.
- **P3 open:** check the memory on/off switch, Move to… with memory running, and the Docker-stopped fallback by hand;
  the bind-mount check on the Mac (P7).

- **P2 done on Windows:**
  - One header row: session title, mute, ⏱ (only when tasks are scheduled), 🧠, ⋯ (new session and "open in"),
    settings, minimize.
  - The 🧠 drawer: agents with the Jar-vis personality first and marked default, models grouped by provider with
    search past 8 models, and thinking levels when the model has any.
  - Thinking levels are opencode model variants: read from `/api/model`, sent as `model.variant` when a session is
    created or its model changes, and stored as `opencode.variant` in `config.toml`. opencode reports a cleared
    variant as `default`, which Jar-vis reads as none.
  - Checked in the mock preview, by 91 unit tests, the live OpenCode test, and in the real panel, including after a
    restart.

- **P1 done on Windows:**
  - Data and projects folders, including the v1 upgrade.
  - Move/Switch in Settings.
  - Agents and skills installed globally into `~/.config/opencode`, tracked by `jarvis-managed.json`.
  - The rewritten `jarvis` agent.
  - 91 unit tests pass.
  - The live OpenCode test creates its session with the global `jarvis` agent.
  - Physical voice check in the projects folder: "Note that …" writes `notes/YYYY-MM-DD.md` with no permission prompt.
- **P1 fixes found in the voice check:**
  - A saved session outside the projects folder (the v1 `sessions/` folder) is replaced by a new one on the next turn.
  - OpenCode matches paths inside the session folder in relative form, so absolute permission patterns under the
    projects folder get a relative twin.
  - Every voice message carries a `Local time:` line, because the model has no clock.
  - Jar-vis personalities get only that line, not the "load the jarvis-session skill" request, which made the model skip
    the actual work.
  - OpenAI models get a `patch` tool instead of `edit`/`write`, so the note instructions name `patch`. Naming only
    `edit`/`write` made the model decide it could not write.
- **P1 open:** moving the data folder by command line is deferred to the P6 installer.
- **P0 done on Windows:**
  - The prerequisites step of `scripts/install-desktop-windows.ps1`, plus the doctor script.
  - Toolchain installed by that script, with LLVM pinned to 20.x.
  - `cargo test --lib` (79 tests) and `npm run check` pass.
  - The live OpenCode round trip passes against OpenCode 2.5.1, with no API drift.
  - `tauri dev` connects to OpenCode.
  - The live speech tests and a physical voice round trip pass.
- **P0 open:** the first CI run, which is the macOS build check. CI is written but not pushed.

The Desktop v1 design record is [docs/PLAN.md](docs/PLAN.md).

## 1. Goal

Jarvis Desktop becomes a local voice assistant on a work MacBook (Apple M3 Pro). Development and testing happen on a Windows 11 machine. The Mac gets the result once it works there, so every feature must work on both platforms. It runs next to OpenCode and OpenChamber, which are still where the real work happens. When a question comes up mid-task, the user holds the push-to-talk key and asks, for example:

- "What team is responsible for the billing service?"
- "Check Confluence for the on-call rotation."
- "Remember that the staging database is rebuilt every Sunday."

Jarvis answers in a short spoken reply, with the full answer in the panel. It remembers facts when told to, and searches its memory when it decides that helps.

### Decisions already made

| Topic | Decision |
|---|---|
| Platform | Windows 11 and macOS on Apple Silicon are both supported. Work is built and tested on Windows day to day. CI compiles and unit-tests macOS on every push. The Mac is installed from a clean clone at the end (phase P7). Linux remains out of scope. |
| Smart home | Not connected. No Jarvis Server, Light client or LAN deployment is used. Everything runs on the machine Jarvis is installed on. |
| Activation | Push-to-talk only. No wake word and no background listening. |
| Language | English only, for both speech input and speech output. |
| Memory store | PostgreSQL with pgvector in Docker (Docker Desktop on both machines), reusing `services/knowledge`. The database files are bind-mounted into the Jarvis data folder, under `db/`. |
| Memory policy | Write only when the user explicitly asks to remember, correct or forget something. Search whenever the agent judges it useful. |
| Data folder | Chosen during installation; the suggested default is `<projects>/jar-vis` (`~/projects/jar-vis` on the Mac, for example `C:\projects\jar-vis` on Windows). It is not the repository clone, which lives somewhere else. It must be possible to move it later. |
| Session folder | New Jarvis sessions start in the projects folder (configurable), where the repositories are cloned. |
| Default agent | `jarvis`, rewritten as the user's local work assistant. |
| Panel | Kept compact. A single brain icon opens a small drawer for model, thinking level and agent. |
| Install | Clone the repo, open it in OpenCode and say "install jarvis desktop". The steps are scripted for both platforms and kept up to date. Windows is the first platform it is proven on. |

"STS" in the original request is read as speech-to-text (STT).

## 2. Current state (v1)

- **App:** `assistant/app` is Tauri 2 with a Rust backend and Svelte UI. [orchestrator.rs](assistant/app/src-tauri/src/orchestrator.rs) drives each turn: push-to-talk, transcription, prompt, events, reply, speech.
- **OpenCode:**
  - [backend/opencode](assistant/app/src-tauri/src/backend/opencode) finds the background service through `service.json`, calls the v2 `/api` and reads the event stream.
  - The model is sent with each prompt as `{providerID, id}`. The model `variant` (thinking level) is currently ignored.
- **Speech-to-text:** Whisper via `whisper-rs` (Metal on macOS). It transcribes the whole clip after the key is released. Models range from tiny.en to large-v3-turbo; the default is base.en.
- **Text-to-speech:**
  - `sherpa-rs` with Piper voices and Kokoro.
  - Speech starts only after the turn finishes (`SessionIdle` → `show_answer` → `speak`). The spoken part is the text before the `-----` separator, at most 50 words.
  - Each clip is synthesized in full before playback starts.
- **Agents:** sources in `assistant/agents/*.md` are converted to `<workspace>/.opencode/agents` by [personas.rs](assistant/app/src-tauri/src/personas.rs). This only works while sessions run inside the Jarvis workspace folder.
- **Data:**
  - One "home" folder holds `assistant/`, `sessions/` and `models/`.
  - `config.toml` lives in `~/Library/Application Support/jarvis/`.
  - There is no memory.
- **Memory service:** `services/knowledge` is a Rust service with Postgres. It has keyword (full-text) search, remember/forget/list fact tools over MCP, and the pgvector extension, but no embeddings yet.
- **Panel:**
  - The header has a session dropdown (with a folder picker), mute, open-in, new session, settings and minimize.
  - A second row has an agent dropdown and a model dropdown. There is no thinking level.
- **Platforms:**
  - v1 was developed and voice-tested on Windows.
  - The existing release workflow (`.github/workflows/release.yml`) builds macOS installers only when a version tag is pushed. Nothing checks the macOS build on ordinary pushes.
  - The README states that a macOS build and a physical voice round trip have never been verified.
- **This dev machine (checked 2026-12-11):**
  - Present: Node 24, OpenCode 2.5.1 and Visual Studio.
  - Missing: Docker, WSL, Rust, CMake and LLVM/libclang.

## 3. Target architecture

```text
 push-to-talk ──► mic ──► streaming STT (partial text live) ──► final text on release
                                                                    │
                                     Jarvis Desktop (Tauri, Rust)   ▼
                                     orchestrator ──prompt──► OpenCode service (local)
                                         ▲                       │  agent: jarvis
     streaming TTS ◄── sentences ◄── text deltas ◄── events ◄────┤  tools: bash/read, MCPs
     (speaks while the reply is still arriving)                  │  (Confluence etc. from the
                                                                 │   user's OpenCode config)
                                                                 ▼
                                              jarvis-memory MCP (knowledge service, :47831)
                                                                 │
                                              Postgres + pgvector (Docker)
                                              data: <data>/db/postgres

 <data>/  (default <projects>/jar-vis)
   notes/        markdown notes Jarvis writes
   db/           postgres/ (bind mount), originals/, backups/
   models/       stt/ tts/ embed/
   agents/       optional user overrides of the bundled personas
   jarvis.toml   pointer file: data-folder version and service settings
```

OpenCode stays the agent runtime and owns transcripts. Jarvis Desktop stays a voice front end, plus the manager of the local memory services.

## 4. Workstreams

### W0. Windows baseline and a cross-platform safety net (do first)

All development runs on Windows, and the Mac only gets finished work. So the Windows build must work first, and macOS breakage must be caught without the Mac.

1. **Set up this machine:**
   - Install Rust (rustup, MSVC toolchain), CMake, LLVM (set `LIBCLANG_PATH`), Docker Desktop (per-user install with the Docker VMM backend; WSL 2 is not required).
   - Check that the Visual Studio C++ build tools workload is installed.
   - Do these steps through the W7 Windows install script from the start, so the script is tested on real use rather than written at the end.
2. **Check the v1 baseline on Windows:**
   - `cargo test --lib` and `npm run check` pass.
   - `npm run tauri dev` starts.
   - A physical voice round trip works against OpenCode 2.5.1, which is newer than v1 was built against. Fix API drift.
3. **CI on every push and pull request:** a new workflow builds Desktop and runs unit tests on `windows-latest` and `macos-latest` (arm64; `macos-14` was retired), plus the knowledge service tests.
   - This is how macOS compile, link and test failures are caught while developing on Windows.
   - The release workflow is unchanged.
   - Later changed to run by hand only, with macOS off by default: runner minutes added up (macOS costs ten times Windows), and the product is finished on Windows before macOS work resumes.
4. **Platform rules for new code:**
   - Paths come from `directories` or `config`, never string concatenation with `/` or `\`.
   - Scripts come in pairs: `.ps1` for Windows and `.sh` for macOS, built from the same list of steps.
   - Platform-specific code sits behind `cfg(target_os)` with both branches written in the same change.
   - Docker commands are identical on both platforms.
   - Every workstream's "done when" is checked on Windows, plus a green macOS CI run. Physical macOS checks are collected for P7.

**Done when:**
- a voice round trip works on this Windows machine;
- CI is green on Windows and macOS for the v1 code;
- the Windows install script has set up the toolchain at least once.

### W0b. macOS delivery (at the end, phase P7)

1. Clone on the M3 and run the macOS install script (W7).
2. Fix anything only visible on real hardware:
   - sherpa-onnx static linking at runtime;
   - Whisper with Metal;
   - rdev and the Accessibility permission;
   - microphone permission prompts;
   - the Docker Desktop for Mac bind mount.
3. Make rebuilds keep the Accessibility and Microphone permissions. Unsigned builds lose them, so sign with a stable local identity (a self-signed certificate created by the installer, or ad-hoc signing if that keeps the grant).
4. Re-run the STT and TTS benchmarks on the M3 and adjust the macOS default models. Apple Silicon may favor different models than the Windows CPU.
5. Fill in the macOS column of the manual checklist in [docs/TESTING.md](docs/TESTING.md).

**Done when** the full manual checklist passes on the M3 from a clean clone and install.

### W1. Data folder, session folder and agent installation

1. **Split "home" into two roots:**
   - The *app resources*: bundled personas, skills, pet and model catalog. These ship inside the app and are seeded from the repo at build time.
   - The *data folder*: user-owned and configurable, holding notes, db, models and agent overrides.
   - `config.toml` gets `data_dir`. The existing `home` value is migrated on first start.
2. **Session folder:**
   - `opencode.workspace_dir` defaults to the projects folder chosen in the installer (`~/projects` on the Mac, for example `C:\projects` on Windows).
   - New voice sessions start there, so Jarvis can see every repository.
   - Attach mode (joining an existing OpenCode session) is unchanged.
3. **Install the agent in OpenCode's global config, not in `<workspace>/.opencode`:**
   - Sessions in the projects folder (and agent selection in OpenChamber) must find `jarvis`. Write the generated `jarvis.md` and the Jarvis skills to OpenCode's global agents and skills folders, marked with the existing `GENERATED` header so re-sync only overwrites files it owns.
   - Never write config files into the projects folder itself.
   - OpenCode's global config folder may differ between Windows and macOS. Resolve it from what the installed OpenCode reports, not from a hard-coded path.
   - Verify the global paths and the v2 format against the installed OpenCode version's own documentation, not v1 examples.
4. **Moving the data folder:**
   - Add Settings → Data → "Move data folder…" and a CLI form (`jar-vis --move-data <new path>`, or a script under `scripts/`).
   - Steps: stop the memory containers, copy the folder, verify file count and size, update `config.toml` and the compose env, restart, run a health check, then delete the old folder only after confirmation.
   - If anything fails, roll back to the old path.
   - A "use existing data folder" option during install supports re-installs and new laptops.
5. **Notes:** Jarvis writes notes as Markdown under `<data>/notes/`. That path is put into the agent prompt at sync time, so the agent never guesses it.

**Done when:**
- a fresh install asks for the data folder;
- voice sessions start in the projects folder;
- `jarvis` appears in OpenCode and OpenChamber agent lists;
- moving the data folder keeps notes, memory and models working.

### W2. Rewrite the `jarvis` agent

Rewrite [assistant/agents/jarvis.md](assistant/agents/jarvis.md) and the generated workspace `AGENTS.md`:

- **Identity:** the user's local work assistant on this computer, used beside OpenCode and OpenChamber for quick lookups, not for long coding tasks.
- **Where things are:**
  - repositories under the session folder (the projects folder, inserted at sync time);
  - its own files under `<data>/notes`;
  - memory through the `jarvis-memory` tools;
  - company systems (Confluence, Jira, service catalogs and so on) through whatever MCP servers the user's OpenCode config provides. If a needed tool is missing, say so instead of guessing.
- **Memory rules:**
  - Call `remember` only when the user explicitly asks to remember something, and include the source session.
  - Call `forget` or correct a fact on request.
  - Call `search_memory` before answering questions about people, teams, ownership, services, preferences, conventions or past decisions, and whenever the answer could be something the user said earlier.
  - When a memory is used, say so briefly ("from memory: …").
- **Lookup behavior:**
  - Prefer reading over changing.
  - Search the repositories (ownership files, READMEs, service catalogs) before asking.
  - Stay in read-only tools by default. Edits outside `<data>` need permission.
- **Permissions in the frontmatter:**
  - Reads, `git log` and `git status` inside the session folder, and the `jarvis-memory` tools, are allowed.
  - Edits outside `<data>/notes` and the remaining bash commands need confirmation.
  - Web fetch stays allowed.
- Keep the voice rules and schedule rules. Keep `pixel` as an optional persona.

**Done when** it answers the three example questions correctly in a manual check (with the Confluence MCP configured), stores memories only when asked, and finds them later in a new session.

### W3. Local memory (Postgres + pgvector + embeddings)

1. **Desktop compose profile** (for example `deploy/desktop/compose.yaml`, or `services/knowledge/compose.yaml` with a profile):
   - `postgres` uses the pgvector image, with data bind-mounted from `${JARVIS_DATA}/db/postgres`, listening on `127.0.0.1` only.
   - `knowledge` reuses `deploy/Dockerfile.knowledge`, with originals in `${JARVIS_DATA}/db/originals`. It listens on `127.0.0.1:47831` with a token generated into `<data>/.env` (never into the repo).
   - The containers restart automatically.
2. **Memory model:** extend `facts` into a memory table with:
   - `key` (stable, for corrections), `text`, `tags`, `source_session`, `created_at`, `updated_at`;
   - `embedding vector(N)`, plus a full-text column.
   - Add a migration that keeps existing facts.
3. **Embeddings, all local:**
   - Embed inside the knowledge service with an ONNX embedding model (for example `fastembed` with bge-small-en-v1.5 or nomic-embed-text v1.5). No extra service is needed and nothing leaves the computer.
   - Model files are kept under `<data>/models/embed` and downloaded with checksums.
   - Embed when a fact is written. Re-embed in the background when the model changes.
4. **Search:** hybrid search that combines vector similarity and full-text rank with reciprocal rank fusion, filtered by tags. Return the fact, its key, its age and its source.
5. **MCP tools** for OpenCode (`jarvis-memory`):
   - `remember(key?, text, tags?)`, `forget(key)`, `search_memory(query, limit?)`, `list_memory(tag?)`.
   - The tool descriptions repeat the memory rules from W2, so the rules hold even in sessions without the agent prompt.
   - Register the MCP server in OpenCode's global config, using the v2 format with `codemode: false` as found in the knowledge README.
6. **Notes as searchable knowledge (optional, after the above works; done, see the status at the top: a notes table searched by `search_memory`, not the document importer):**
   - Index `<data>/notes/*.md` through the existing document importer, so `search_knowledge` finds notes too.
   - Re-import a note when it changes.
7. **Desktop service management:**
   - On start, Desktop checks the memory health endpoint. If memory is down and Docker is running, it runs `docker compose up -d`.
   - The pet shows "memory offline" without blocking voice.
   - Settings → Memory shows status and the data path, and can open the notes folder.
8. **Backups:**
   - A daily `pg_dump` into `<data>/db/backups/`, keeping the last 7.
   - Move-data and uninstall use dumps instead of relying on raw files alone.

**Risk:**
- Postgres data on a Docker Desktop bind mount can hit file-permission or fsync problems.
- This is more likely on Windows: Postgres often refuses a data directory on an NTFS bind mount because of its ownership and permissions.
- Check this in the first spike on Windows, and again on the Mac in P7.
- If it fails, keep the live data in a named volume and make `<data>/db/` hold the dumps, which then become the source for moves.
- Tell the user if the fallback is chosen, because it changes the "data lives in `<data>/db`" promise.

**Done when:**
- "remember X" stores one row;
- a paraphrased question in a new session finds it through `search_memory`;
- forgetting removes it;
- data survives a Docker restart and a data-folder move.

### W4. Compact panel with the brain drawer

- **Header:** session title (with the existing session and folder dropdown), mute, a brain icon, settings and minimize. Fold "open in", "new session" and the folder tools into the session dropdown or a single overflow menu.
- **Drop the second model/agent row.** The brain icon opens a small drawer with:
  - **Agent:** primary agents, with `jarvis` first and marked as the default.
  - **Model:** grouped by provider, with search when the list is long.
  - **Thinking:** the variants the selected model offers (for example low, medium, high), shown only when the model has any.
- **Selections persist** per session in OpenCode and as defaults in `config.toml`.
- **Backend:**
  - Read model variants from `/api/model`.
  - Send `variant` with the prompt or the session model update. Verify the field name against OpenCode v2.
  - Add `variant` to `ModelRef`, keeping deserialization tolerant.
- The default agent for new sessions is `jarvis` (`opencode` agent setting plus the installer default).
- Update the frontend `mock.ts` so the drawer can be developed without Tauri.

**Done when:**
- the panel has one header row and the transcript;
- switching agent, model and thinking level from the drawer takes effect on the next prompt;
- the choice survives a restart.

### W5. Streaming speech-to-text

Goal: the live transcript appears while the key is held, and the final text is ready within about 200 ms of release.

1. **Engine bake-off** with a small benchmark binary under `src-tauri/examples/`. Run it on this Windows machine during development and again on the M3 in P7, and record both results. The default model may differ per platform. Candidates, all English and all through sherpa-onnx, which is already a dependency:
   - a streaming Zipformer transducer (true streaming, small);
   - NVIDIA Parakeet TDT 0.6B, int8, decoded in VAD-cut chunks (high accuracy, fast on Apple Silicon);
   - Moonshine (built for short commands).
   - Measure the word error rate on a fixed set of 30 recorded work-style prompts (service names, team names, code words), the delay from key release to final text, memory use and CPU while idle.
   - Whisper large-v3-turbo on Metal is the reference.
2. **New `StreamingSttEngine` trait** with `start()`, `accept(pcm_chunk)`, `partial()`, `finish()`.
   - Capture feeds 100–200 ms chunks while the key is held, instead of buffering the whole clip.
   - Whisper stays as a non-streaming engine behind an adapter and as a fallback.
3. **Partial text** goes to the panel and pet ("listening: …"). Voice commands still run on the final text.
4. **Vocabulary biasing:**
   - Keep the existing word-list idea: hotwords from repository names in the projects folder, plus user-added terms in Settings.
   - Use hotwords where the engine supports them (transducers do). Otherwise, post-correct against the word list.
5. Add the winning models to `models.catalog.json` with checksums. Update the wizard and the default model.

Outcome (P5): Parakeet with live re-decoding and settling at pauses, see the status at the top.

**Done when** the delay from key release to prompt sent is at most 300 ms for a 5-second utterance (on Windows first, then confirmed on the M3), and the error rate on the prompt set is no worse than Whisper small.en.

### W6. Streaming text-to-speech

Goal: speech starts within about a second of the first words of the reply, not when the turn ends.

1. **Speak from text deltas:**
   - Feed `BackendEvent::TextDelta` into an incremental splitter that emits whole sentences of the spoken intro (before the separator), using the same rules as `reply::split`.
   - Stop when the separator arrives or the 50-word limit is reached.
   - When there is no separator, speak the first two sentences, as today.
   - The display path is unchanged.
2. **Pipelined synthesis:**
   - Synthesize sentence N+1 while sentence N plays.
   - Use sherpa-onnx's callback API to start playback from the first audio chunk of each sentence.
   - The queue lives in the TTS worker. Interrupting (key press, "stop", new turn) clears it immediately.
3. **Voice bake-off** on Windows, repeated on the M3 in P7: Kokoro-82M (quality), Piper medium/high (speed), and optionally a newer small model if sherpa-onnx supports it by then. Measure the time to the first audio and the real-time factor. Make the best voice the default.
4. **Edge cases:**
   - If the agent uses tools before writing the intro, no speech starts until intro text arrives.
   - If a turn is interrupted, nothing more is spoken.
   - The repeat command replays the full intro.
   - If the intro is still streaming when a permission request arrives, finish the sentence, then announce the request.

**Done when** the first audio plays within 1 s of the first intro sentence arriving, there are no gaps longer than 150 ms between sentences, and pressing the key silences playback within 100 ms.

### W7. Automated installation for AI agents

Target: clone the repo anywhere, open it in OpenCode, say "install jarvis desktop", and end with a working app.

1. **Two install scripts with the same steps:** `scripts/install-desktop-windows.ps1` and `scripts/install-desktop-macos.sh`.
   - Both are idempotent: every step checks before acting and can be re-run safely.
   - Each step prints `OK`, `FIXED` or `ACTION NEEDED: …`.
   - The Windows script is written first and proven on this machine in W0, since it sets up the missing toolchain. The macOS script follows the same step list, and its first real run is P7.

   Steps:
   1. **Check prerequisites.** Missing tools are installed with winget (Windows) or brew/rustup (macOS), or the script prints the one command the user must run.
      - Windows: Windows 11 x64, Visual Studio C++ build tools, Rust (MSVC), Node, CMake, LLVM with `LIBCLANG_PATH`, Docker Desktop running (Docker VMM or WSL 2 backend), and OpenCode 2.x signed in.
      - macOS: Apple Silicon, Xcode command-line tools, Homebrew, Rust, Node, CMake, Docker Desktop running, and OpenCode 2.x signed in.
   2. **Ask for the data folder and the projects/session folder.** The defaults are `<projects>/jar-vis` and `<projects>`, and both can be passed as flags, so an agent can run the script non-interactively. "Use an existing data folder" is supported.
   3. **Create the data folder layout** and a random service token in `<data>/.env`.
   4. **Start the memory compose stack** and wait for health.
   5. **Build the app** (`npm ci`, then `tauri build` or `npm run bundle:windows`).
      - Windows: install from the built installer, or copy with `copy-release.ps1`.
      - macOS: sign with the local identity and copy to `/Applications`.
   6. **Write `config.toml`:** data folder, session folder, default agent `jarvis`, model defaults.
   7. **Download the default models** for speech-to-text, text-to-speech and embeddings, with checksums.
   8. **Set up OpenCode:** install the `jarvis` agent and skills, and register the `jarvis-memory` MCP in OpenCode's global config. Show a diff and back up any existing config first.
   9. **Launch the app** and print the remaining manual steps.
      - macOS: grant Microphone and Accessibility.
      - Windows: allow the microphone in Privacy settings.
      - Both, optionally: add the Confluence/Jira MCP to OpenCode.
   10. **Run a smoke test:** memory health, MCP tool list, OpenCode agent list, text-to-speech synthesis, and speech-to-text on a bundled sample clip.
2. **Doctor scripts** (`scripts/doctor-desktop-windows.ps1`, `scripts/doctor-desktop-macos.sh`): the same checks without changes, for troubleshooting and upgrades.
3. **`INSTALL.md`** at the repo root, written for both humans and agents:
   - Exact steps and what each verifies.
   - Expected outputs.
   - What to do for each `ACTION NEEDED`.
   - Upgrade (`git pull`, re-run the script) and uninstall (stop the stack, remove the app, keep or delete the data).
   - Replaces the scattered Desktop install text in `README.md` and `how-to-build-on-mac.md`, which then link to it.
4. **A repo OpenCode command or skill** (`.opencode/commands/install-jarvis-desktop.md`, or a skill) that tells the agent to read `INSTALL.md`, run the script, and report each step.
5. **Rule in [AGENTS.md](AGENTS.md):** any change to setup must update `INSTALL.md`, the install and doctor scripts, and the smoke test in the same change. Setup includes dependencies, config keys, data layout, services, models, OpenCode registration and permissions. The doctor script is the test of that.

**Done when:**
- on Windows, a fresh clone in a new folder (or a second Windows user account) gets to a working voice round trip with memory from "install jarvis desktop" in OpenCode;
- in P7, the same works on the M3;
- the only manual steps are permission grants and sign-ins.

## 5. Order and phases

Phases are numbered P0–P7 to avoid confusion with the M3 chip.

| Phase | Where | Contents | Why this order |
|---|---|---|---|
| P0 | Windows + CI | W0: toolchain set up through the Windows install-script skeleton, v1 baseline on OpenCode 2.5.1, CI for Windows and macOS | Nothing can be verified until the Windows build works, and macOS breakage must be caught from the start. |
| P1 | Windows | W1 and W2 | Data folder, projects-folder sessions and the new persona make Jarvis useful right away with text and the v1 voice. |
| P2 | Windows | W4 | Small and independent; it unblocks choosing a fast model and thinking level for voice. |
| P3 | Windows | W3 | Memory, the main new capability. Do the bind-mount spike first. |
| P4 | Windows | W6 | Streaming speech output: the largest perceived speed gain for the least work. |
| P5 | Windows | W5 | Streaming speech input: needs the bake-off, so it comes after speech output. |
| P6 | Windows | W7 finished: both install and doctor scripts, `INSTALL.md`, the OpenCode install command, the AGENTS.md rule | A fresh-folder install on Windows is the check before going to the Mac. |
| P7 | Mac (M3) | W0b: clean clone, macOS install script, hardware fixes, benchmarks, macOS checklist | Delivery. Anything fixed here goes back through Windows and CI before it counts as done. |

Each phase extends `INSTALL.md` and the scripts, and adds its checks to `docs/TESTING.md`. Every phase ends green on Windows and macOS CI.

## 6. Testing

- **Unit tests** (`cargo test --lib`):
  - config migration from `home` to `data_dir`;
  - the incremental sentence splitter (mirroring the `reply::split` cases);
  - the TTS queue and interruption logic;
  - variant parsing;
  - memory migration and hybrid ranking (with a deterministic stub embedder).
- **Live tests** (`--ignored`), extending `tests/live.rs`:
  - streaming STT on bundled sample clips;
  - streaming TTS time to first audio;
  - memory round trip over MCP against the compose stack;
  - an OpenCode agent-list check that `jarvis` is installed globally.
- **Benchmark records:** STT and TTS bake-off results are committed as a short table in `docs/TESTING.md`. They contain only synthetic or self-recorded test prompts, never work content.
- **CI** (W0): build, `cargo test --lib`, `npm run check` and the knowledge service tests run on `windows-latest` and `macos-latest` for every push and pull request. Live tests do not run in CI.
- **Manual:** the existing checklist in `docs/TESTING.md`, plus memory, the drawer, data-folder move, and install from a clean clone. It gets separate Windows and macOS columns. Windows is filled in each phase and macOS in P7.

## 7. Privacy and repository rules

- This repository is public. Work content (memories, notes, transcripts, company names, internal hostnames, Confluence URLs, tokens) lives only in the data folder or OpenCode, never in Git. Fixtures and benchmark prompts are synthetic.
- Memory, speech and embeddings stay on the computer. Prompts, retrieved memories and tool results still go to whichever model provider the session uses. `INSTALL.md` states this.
- The service token and database password are generated locally into `<data>/.env`. Services bind to `127.0.0.1` only.
- The installer edits OpenCode's global config only in sections it owns, and backs up the file first.

## 8. Open points to verify during implementation

- In OpenCode v2: the paths for global agents, skills and MCP servers, how a model `variant` (thinking level) is sent with a prompt or session, and whether OpenChamber lists globally installed agents.
- Whether Postgres works reliably on a Docker Desktop bind mount, on Windows (NTFS shared into the Docker VMM or WSL 2 backend) and on the Mac (see the W3 risk).
- Which OpenCode 2.5.1 API changes affect the v1 adapter, which was built against an earlier 2.x.
- Whether CI's `macos-latest` runner can build sherpa-onnx static and whisper with Metal without the cache timing out. If not, build the macOS job with `--no-default-features` and run the speech crates in a separate, less frequent job.
- Which sherpa-onnx streaming models and callback APIs `sherpa-rs` 0.6 exposes. Upgrading the crate or binding the C API directly may be needed.
- How to keep macOS permissions across rebuilds with local signing.
- Whether the work laptop's management software (MDM) blocks Accessibility for self-built apps. If it does, use the pet's hold-to-talk and the panel microphone button as fallbacks.
