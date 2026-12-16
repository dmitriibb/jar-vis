# Update Jarvis Desktop

Steps for an agent (or a person) asked to "update Jarvis" on a machine where Jarvis Desktop is already installed.
What changed in each version is in [CHANGELOG.md](CHANGELOG.md). A machine with no Jarvis yet follows
[INSTALL.md](INSTALL.md) instead.

## 1. Find the installed version

Read `installed.json` in the settings folder:

- Windows: `%APPDATA%\jarvis\installed.json`
- macOS: `~/Library/Application Support/jarvis/installed.json`

It looks like `{"version": "0.2.0", "commit": "abc1234"}`. When the file is missing but `config.toml` is in the
same folder, the installed version is **0.1.0**, which did not write it. When `config.toml` is missing too,
Jarvis was never set up here: follow INSTALL.md.

## 2. Get the new version

From the repository root:

```sh
git status
git pull
```

- If `git status` shows local changes, leave them as they are. Do not stash, reset or commit them. If `git pull`
  stops because of them, stop and ask the user.
- The new version is the first `## <version>` heading in [CHANGELOG.md](CHANGELOG.md).

## 3. Read what changed

Read every CHANGELOG.md section newer than the installed version, oldest first. When the installed version equals
the new one, the code may still be newer: compare the installed `commit` with `git log --oneline -1`, and read the
current version's section anyway.

Tell the user in a few lines what this update brings.

## 4. Apply it

1. Do the steps for each version in [Steps for each version](#steps-for-each-version) below, from the version after
   the installed one up to the new one, in order. Steps marked *before* come before the install script; the rest
   after it.
2. Run the install script. It is the same for every update: it rebuilds what changed, reinstalls the app (closing
   a running Jar-vis first), updates memory and the agent in OpenCode, runs the smoke test and starts Jar-vis. Docker
   Desktop must be running, unless memory is off.

   Windows (PowerShell):

   ```powershell
   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install-desktop-windows.ps1
   ```

   macOS:

   ```sh
   scripts/install-desktop-macos.sh
   ```

3. Every line should be `OK`, `FIXED` or `INFO`. For an `ACTION NEEDED` line, do what INSTALL.md's table "What to
   do for each ACTION NEEDED" says, then run the script again. It is safe to re-run.
4. Check that `installed.json` now has the new version.

## 5. Report

Tell the user: the old and new version, what changed (short), anything they must do by hand, and any line that was
not `OK`, `FIXED` or `INFO`.

## Rules

- The data folder (notes, memory, models), the settings and the user's own files in OpenCode's config stay as they
  are. The install script keeps them; never delete or move them during an update.
- Never add autostart (start at login), commit, push, or create Git tags as part of an update.
- To check an installation without changing anything, run the doctor script: `scripts\doctor-desktop-windows.ps1`
  or `scripts/doctor-desktop-macos.sh`.

## Steps for each version

Each section lists what the install script does not do by itself. "None" means running the install script is
enough.

### 0.2.0 (from 0.1.0)

- *Before:* none. The install script closes Jar-vis and stops the work tools itself.
- *After:* none. Expect these lines from the install script:
  - `FIXED agents and skills`: the old `pixel.md` agent is removed from `~/.config/opencode/agents/`.
  - `OK version - 0.2.0 (commit …)` in setup.
  - In the smoke test, the version line is `OK`.
- Tell the user:
  - Personalities are gone. Jarvis is the only agent. The voice and its speed are set in Settings → Voice output,
    and the pet in Settings → Pet. If they used Pixel before, its voice and pet are not picked automatically any
    more.
  - Warnings no longer show under the pet; Settings → Logs lists them.
  - The chat list has "New chat in folder…".
- Optional check: Settings → Advanced shows "Jar-vis 0.2.0", and `~/.config/opencode/agents/pixel.md` is gone.
