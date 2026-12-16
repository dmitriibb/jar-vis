# Install Jarvis Desktop

This guide is for people and for AI agents. An agent in OpenCode can follow it when asked to "install jarvis desktop"
(the repository's `install-jarvis-desktop` skill points here).

One script does everything: it checks the tools, builds the app, installs it, sets up the data folder, memory, speech
models and OpenCode, runs a smoke test and starts Jar-vis. It is idempotent, so you can re-run it after fixing a
problem, after `git pull`, or just to check. Finished steps print `OK` and are skipped.

## Before you start

- **Windows 11 x64** or a **Mac with Apple Silicon**.
- On Windows, a checkout path of at most 70 characters (for example `C:\src\jar-vis`).
- **OpenCode 2.x**, installed from [opencode.ai](https://opencode.ai) and signed in with `opencode auth login`.
- **Docker Desktop**, installed and running, for memory. Without it, use `-NoMemory` / `--no-memory`; Jarvis then
  keeps notes only.
- About 10 GB of free disk space for the build, plus about 600 MB for the speech models.
- The first run takes 20 to 40 minutes: the app build and the memory image build are the slow parts.

## Run it

From the repository root.

Windows (PowerShell):

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-desktop-windows.ps1
```

macOS:

```sh
scripts/install-desktop-macos.sh
```

Options (Windows / macOS):

| Option | Meaning | Default |
|---|---|---|
| `-DataDir <folder>` / `--data-dir <folder>` | The Jar-vis data folder: notes, memory database, models, agent overrides. An existing data folder is reused as it is. Must be outside this repository. | The folder already configured, else `<projects>/jar-vis-data` |
| `-ProjectsDir <folder>` / `--projects-dir <folder>` | Where new voice sessions start, usually where your repositories are cloned. | The folder already configured, else `~/projects` (or `C:\projects`) |
| `-NoMemory` / `--no-memory` | Leave memory (Docker) off, or turn it off: running memory containers are stopped, and the data stays in `db/`. To turn it on again, use Settings → General, or set `enabled = true` under `[memory]` in `config.toml` and re-run. | Memory on |
| `-NoLaunch` / `--no-launch` | Do not start Jar-vis at the end. | Start it |
| `-CheckOnly` / `--check-only` | Change nothing; report only. The doctor scripts run this. | |

To check an installation without changing it, run `scripts\doctor-desktop-windows.ps1` or
`scripts/doctor-desktop-macos.sh`.

## What each step does

Every line starts with `OK` (already in place), `FIXED` (the script just did it), `ACTION NEEDED` (you must do
something; the line says what) or `INFO`. The exit code is 1 when anything needs action.

1. **Prerequisites.**
   - Windows: Windows 11 x64, Visual Studio C++ build tools and a Windows SDK, Rust (stable MSVC), Node.js 22+, CMake,
     LLVM 20 with `LIBCLANG_PATH`, Docker Desktop, OpenCode 2.x. Missing tools are installed with winget, except
     Visual Studio, Docker Desktop and OpenCode.
   - macOS: Apple Silicon, Xcode command-line tools, Homebrew, Rust, Node.js 22+, CMake, Docker Desktop, OpenCode 2.x.
     Missing tools are installed with Homebrew, except the Xcode tools, Homebrew itself, Docker Desktop and OpenCode.
2. **Build.** `npm ci`, then `tauri build`, which builds the frontend, the app, `jarvis-setup` and `jarvis-work` in one compile, then
   the installer (Windows NSIS) or app bundle (macOS). Skipped when the build is newer than the sources.
3. **Install.**
   - Windows: the installer runs silently for this user into `%LOCALAPPDATA%\Jar-vis`.
   - macOS: the app is copied to `/Applications/Jar-vis.app` and signed ad hoc.
   - A running Jar-vis is closed first and started again in step 6. Running work tools (`jarvis-work`, which OpenCode
     starts) are stopped too, so their file can be replaced; OpenCode starts them again in step 4.
4. **Jar-vis setup** (`jarvis-setup setup`, built in step 2):
   - Data folder and projects folder, and `config.toml` (`%APPDATA%\jarvis\` on Windows,
     `~/Library/Application Support/jarvis/` on macOS) with the default hotkey, so the first-run wizard is skipped.
     Its `[work]` section starts with you answering the permission requests of Jarvis's sessions
     (`permissions = "me"`), a never-allow list (force pushes, recursive deletes) and an always-ask list (anything
     outside a session's folder); change them in Settings → Work.
   - Memory: writes `compose.yaml` and a `.env` with a generated database password and token into `<data>/db/`, builds
     the `jarvis-knowledge:local` image when its sources changed, starts Postgres and the memory service, and waits
     until they answer. The first start also downloads the 65 MB embedding model inside the container. Then it indexes
     the notes folder (`<data>/notes`, Markdown files) so `search_memory` finds notes too; Jar-vis keeps that index
     current while it runs.
   - Speech models: Parakeet TDT 0.6B for speech recognition (about 480 MB) and the Lessac voice (about 70 MB),
     checked against their checksums.
   - OpenCode: installs the Jarvis agent and skills into OpenCode's global config (`~/.config/opencode/agents` and
     `skills`) and registers the memory tools (`jarvis_memory`) and the work tools (`jarvis_work`, the installed
     `jarvis-work` binary) in `~/.config/opencode/opencode.json`. The work tools let Jarvis see, start, read, message
     and stop your OpenCode sessions; that file denies them to every agent, and the `jarvis` agent allows them for
     itself. Jar-vis changes only its own `jarvis_*` entries in that file and keeps anything else OpenCode or you put
     there. Other files Jar-vis did not write are never changed.
   - Version: records the installed version (and the checkout's commit) in `installed.json` next to `config.toml`.
     [UPDATING.md](UPDATING.md) reads it to know which update steps apply. Version 0.1.0 did not write it.
5. **Smoke test** (`jarvis-setup check`): the installed version, config and folders, memory health and the notes index, the models, OpenCode reachable with the
   `jarvis` agent (it reloads the projects folder in OpenCode when the agent is missing there; `FIXED agent`), `jarvis_memory` and `jarvis_work` connected (it starts the work tools again in each folder
   OpenCode has loaded, since step 3 stopped them; `FIXED work tools`), whether OpenChamber shares OpenCode's service (an
   `INFO` line when it does not; see below), and a speech round trip (the voice says a sentence and speech recognition
   must hear it).
6. **Launch.** Starts Jar-vis (the pet appears on the desktop) and lists the manual steps left.

## What to do for each ACTION NEEDED

| Line | What to do |
|---|---|
| Windows 11 x64 / macOS on Apple Silicon | Not supported on this computer. |
| checkout path length (Windows) | The C++ build fails past Windows' 260-character path limit. Clone the repository to a short path, such as `C:\src\jar-vis`, and run the script from there. |
| winget | Install "App Installer" from the Microsoft Store, then re-run. |
| Visual Studio C++ tools / Windows SDK | Install Visual Studio or Build Tools with the "Desktop development with C++" workload (it includes an SDK). This needs admin rights, so the user does it. |
| Xcode command-line tools | Run `xcode-select --install` and finish the dialog. |
| Homebrew | Install it from [brew.sh](https://brew.sh). |
| Rust, Node.js, CMake, LLVM | The script installs them. If it says "installed, but not found yet", open a new terminal and re-run. |
| LIBCLANG_PATH | The script sets it for the user; new terminals pick it up. |
| Docker Desktop | Install Docker Desktop and start it (on Windows the per-user install with Docker VMM needs no admin rights), wait until it says "Engine running", then re-run. Or re-run with `-NoMemory` / `--no-memory`. |
| OpenCode 2.x | Install OpenCode 2.x, run `opencode auth login`, then re-run. |
| app build | Read the error above the line. Toolchain problems are covered in [docs/TESTING.md](docs/TESTING.md#windows-toolchain-notes). |
| app installed | Run the installer named in the line by hand, or copy the app as the line says. |
| Jar-vis: another copy is running | Quit the other Jar-vis (for example a `tauri dev` window) and re-run. |
| data folder | The folder is inside this repository or cannot be created. Pass another `-DataDir` / `--data-dir`. |
| projects folder | Create it, or pass `-ProjectsDir` / `--projects-dir`. |
| memory: Docker is not running | Start Docker Desktop and re-run. |
| memory: memory is not answering yet / the service does not answer | Wait a minute and re-run. The first start downloads the embedding model. If it persists, run `docker compose logs` in `<data>/db`. |
| speech recognition / voice | The download failed or the file is damaged. Check the network and re-run; a damaged file is downloaded again. |
| agents and skills: … was not written by Jar-vis | A file of yours has the same name as one Jar-vis installs. Rename or remove yours, then re-run. |
| agent: jarvis is not listed | The smoke test reloads the projects folder in OpenCode itself (`FIXED agent`). If a session is busy there, re-run when it is done. If it stays, restart OpenCode's background service (`opencode service stop`, then `opencode service start`) and re-run. |
| memory tools: jarvis_memory is … | Memory is not running; fix the memory line first. Then re-run. |
| work tools: jarvis-work is not installed | The app is missing or older than this checkout. Run the install script again. |
| work tools: jarvis_work is … / not registered | Run `jarvis-setup setup` (or the install script) again. If it stays `failed`, restart OpenCode's background service and re-run. |
| notes: the memory service is too old | The memory image predates notes search. Re-run the install script from an updated checkout; it rebuilds the image. |
| microphone (Windows) | Settings → Privacy & security → Microphone: turn on "Let desktop apps access your microphone". |

## Manual steps that remain

- **Docker Desktop file sharing (Windows).** The first memory start may show a Docker prompt to share the data
  folder's `db/` folder. Choose "Share it". Docker remembers it.
- **Microphone.**
  - Windows: allowed for desktop apps in Privacy settings (the script checks).
  - macOS: Jar-vis asks on first use; allow it.
- **Accessibility (macOS)** for the Right Command push-to-talk key: System Settings → Privacy & Security →
  Accessibility, add Jar-vis, then restart it. After a rebuild macOS may ask again. Without it, use the pet's
  hold-to-talk or the panel's microphone button.
- **Optional:** add your work tools (for example a Confluence or Jira MCP server) to OpenCode in your own
  `~/.config/opencode/opencode.jsonc`. Jar-vis never edits that file.
- **OpenChamber (optional).** OpenChamber normally runs its own OpenCode server, so sessions Jarvis drives show up
  there only after a reload. To see them live and continue them there, set `"useGlobalOpenCodeService": true` in
  `~/.config/openchamber/settings.json` and restart OpenChamber; it then uses the same OpenCode service as Jar-vis.
  The smoke test reports this setting but never changes it.

## Upgrade

Follow [UPDATING.md](UPDATING.md): it finds the installed version, lists what changed since then
([CHANGELOG.md](CHANGELOG.md)) and the steps for each version. In short: `git pull`, then run the install script
again. It rebuilds what changed, reinstalls the app, applies a changed memory service image and updates the agents
in OpenCode. Your data folder, settings and memories are kept.

## Move the data folder

In the app: Settings → General → Move data folder. Or quit Jar-vis and run, from `assistant/app/src-tauri`:

```sh
target/release/jarvis-setup move-data <new folder>
```

It stops memory, copies the folder, checks the copy (file count and size), switches to it, restarts memory and updates
the paths in OpenCode. The old folder is left for you to delete. On Windows, if Docker Desktop later reports a
missing shared folder, choose "Remove from configuration".

## Restore memory from a backup

Jar-vis keeps a daily backup of its memory in `<data>/db/backups/` (the last seven). With memory running, from
`assistant/app/src-tauri`:

```sh
target/release/jarvis-setup restore-memory --list           # the backups, newest first
target/release/jarvis-setup restore-memory                  # restore the newest one
target/release/jarvis-setup restore-memory <backup file>    # restore a chosen one
```

It first saves the current memory as `memory-<date>-before-restore.dump` in the same folder (restore that file to
undo), restores the backup into a separate database, and switches to it only when that worked: a damaged file leaves
memory unchanged. Memory is unavailable for a few seconds during the switch. Then the notes folder is indexed again.
Backups from older versions are updated when the memory service starts.

## Uninstall

Run the uninstall script from the repository root:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\uninstall-desktop-windows.ps1
```

```sh
bash scripts/uninstall-desktop-macos.sh
```

It prints the same `OK` / `FIXED` / `ACTION NEEDED` / `INFO` lines as the installer, and can be re-run:

1. Quits Jar-vis.
2. Runs `jarvis-setup uninstall`:
   - saves a last memory backup (`db/backups/memory-<date>-before-uninstall.dump`);
   - stops and removes the memory containers. Docker must be running (otherwise `ACTION NEEDED`: start Docker
     Desktop and re-run), because the containers would start again with it;
   - removes the files Jar-vis wrote into OpenCode's global config (listed in `~/.config/opencode/jarvis-managed.json`),
     then that list. Files you edited after Jar-vis wrote them stay, each named on an `INFO kept` line. It also takes
     the `jarvis_*` entries out of `opencode.json` (the file goes when nothing else is in it), which unregisters the
     memory and work tools.
3. Removes the app: Windows runs its uninstaller in `%LOCALAPPDATA%\Jar-vis`; macOS deletes `/Applications/Jar-vis.app`.
   Work tools OpenCode still runs from there are stopped first.

What stays, listed at the end so you can keep or delete it:

- the data folder (notes, the memory database and its backups, models);
- the settings folder (`%APPDATA%\jarvis` or `~/Library/Application Support/jarvis`);
- the Docker images and the embedding cache: `docker image rm jarvis-knowledge:local pgvector/pgvector:pg17` and
  `docker volume rm jarvis-memory_embed-cache` free that space.

Running the installer again later picks up the kept data folder and settings.

## For maintainers

[AGENTS.md](AGENTS.md) requires every setup change to update this file, both install scripts, `jarvis-setup` and the
smoke test in the same change. Setup includes dependencies, config keys, data layout, services, models, OpenCode
registration and permissions.
