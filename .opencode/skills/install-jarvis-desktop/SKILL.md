---
name: install-jarvis-desktop
description: Install, upgrade, check, repair or uninstall Jarvis Desktop (Jar-vis) on this computer from this repository. Use when the user asks to install, set up, update, upgrade, reinstall, check, troubleshoot or uninstall Jarvis Desktop.
---

# Install Jarvis Desktop

Follow `INSTALL.md` at the repository root exactly. It is the source of truth; this skill only says how to drive it.

**To update or upgrade** a copy that is already installed ("update Jarvis", "do update"), follow `UPDATING.md`
instead: it finds the installed version, reads what changed in `CHANGELOG.md`, does each version's extra steps and
runs the same install script. Steps 3 to 5 below apply to that run too.

1. Read `INSTALL.md` in full before running anything.
2. From the repository root, run the install script for this platform:
   - Windows: `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/install-desktop-windows.ps1`
   - macOS: `scripts/install-desktop-macos.sh`
   Pass the data folder and projects folder options only when the user named folders.
   To only check an installation, run the doctor script instead.
3. The first run builds the app and the memory image: 20 to 40 minutes. Give the command a time limit of at least 60 minutes (3600000 ms); a background command is still stopped when its limit runs out. Wait for it to finish. Re-runs skip finished steps.
4. Report each step's result lines. For every `ACTION NEEDED` line, do what `INSTALL.md` says for it. When it needs the user (an installer that needs admin rights, a sign-in, a permission dialog, Docker Desktop's file-sharing prompt), tell them exactly what to click or run, wait for them, then re-run the script.
5. Never edit the data folder's `db/` files or OpenCode's `opencode.json` by hand, and never print `db/.env` or `opencode.json`: they hold secrets.
6. Finish with the smoke test result (step 5) and the manual steps that are left.

To uninstall, run `scripts/uninstall-desktop-windows.ps1` or `scripts/uninstall-desktop-macos.sh` as described under "Uninstall" in `INSTALL.md`, and report its lines. It keeps the data folder and settings; delete them only when the user asks for that in so many words.
