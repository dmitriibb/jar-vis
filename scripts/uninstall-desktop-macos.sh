#!/usr/bin/env bash
# Uninstall Jarvis Desktop on macOS.
#
# Undoes scripts/install-desktop-macos.sh, but keeps your data:
#   1. Quit Jar-vis
#   2. jarvis-setup uninstall: a last memory backup, the memory containers stopped and removed,
#      and Jar-vis's agents, skills and memory tools taken out of OpenCode's global config
#   3. Remove /Applications/Jar-vis.app
# The data folder (notes, memory database and backups, models) and the settings folder
# (~/Library/Application Support/jarvis) stay; the last lines say where they are. Delete them
# by hand if you no longer want them. Re-running the installer later picks them up again.
#
# Each line starts with OK, FIXED, ACTION NEEDED or INFO, like the installer.
# scripts/uninstall-desktop-windows.ps1 does the same on Windows.
#
# Usage: bash scripts/uninstall-desktop-macos.sh
set -uo pipefail

case "${1:-}" in
  -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
  "") ;;
  *) echo "unknown argument: $1" >&2; exit 2 ;;
esac

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
INSTALLED="/Applications/Jar-vis.app"
FAILURES=0

# Docker Desktop's CLI is not on PATH in every shell.
if ! command -v docker >/dev/null 2>&1 && [ -x /Applications/Docker.app/Contents/Resources/bin/docker ]; then
  PATH="/Applications/Docker.app/Contents/Resources/bin:$PATH"
fi

result() {
  # result <status> <name> [detail]
  local status="$1" name="$2" detail="${3:-}" color=""
  case "$status" in
    OK) color="\033[32m" ;;
    FIXED) color="\033[36m" ;;
    "ACTION NEEDED") color="\033[33m"; FAILURES=$((FAILURES + 1)) ;;
    *) color="\033[90m" ;;
  esac
  if [ -n "$detail" ]; then
    printf "${color}%-14s %s - %s\033[0m\n" "$status" "$name" "$detail"
  else
    printf "${color}%-14s %s\033[0m\n" "$status" "$name"
  fi
}

# The installed copy goes away in step 3, so prefer the one built in the clone.
SETUP_BIN=""
for candidate in "$REPO_ROOT/assistant/app/src-tauri/target/release/jarvis-setup" "$INSTALLED/Contents/MacOS/jarvis-setup"; do
  if [ -x "$candidate" ]; then SETUP_BIN="$candidate"; break; fi
done

step_quit() {
  printf "\n[1] Quit Jar-vis\n"
  if ! pgrep -x jar-vis >/dev/null 2>&1; then result OK "Jar-vis" "not running"; return 0; fi
  osascript -e 'tell application "Jar-vis" to quit' >/dev/null 2>&1 || true
  sleep 2
  pkill -x jar-vis >/dev/null 2>&1 || true
  # A process that was just stopped can stay listed for a moment.
  local i=0
  while pgrep -x jar-vis >/dev/null 2>&1 && [ "$i" -lt 10 ]; do
    sleep 1
    i=$((i + 1))
  done
  if pgrep -x jar-vis >/dev/null 2>&1; then
    result "ACTION NEEDED" "Jar-vis" "it is still running; quit it from the menu bar and re-run"
    return 1
  fi
  result FIXED "Jar-vis" "closed"
}

step_setup() {
  printf "\n[2] Memory and OpenCode (jarvis-setup uninstall)\n"
  if [ -z "$SETUP_BIN" ]; then
    result "ACTION NEEDED" "jarvis-setup" "not found; build it with: cargo build --release --bin jarvis-setup (in assistant/app/src-tauri), or follow the manual steps under Uninstall in INSTALL.md"
    return 1
  fi
  if ! "$SETUP_BIN" uninstall; then
    FAILURES=$((FAILURES + 1))
    return 1
  fi
}

step_remove_app() {
  printf "\n[3] Remove the app\n"
  if [ ! -d "$INSTALLED" ]; then result OK "app" "not installed"; return; fi
  # OpenCode may still run the work tools from the app bundle.
  pkill -f "$INSTALLED/Contents/MacOS/jarvis-work" >/dev/null 2>&1 || true
  if rm -rf "$INSTALLED"; then
    result FIXED "app" "removed $INSTALLED"
  else
    result "ACTION NEEDED" "app" "could not remove $INSTALLED; drag it to the Trash"
  fi
}

printf "Jarvis Desktop uninstaller for macOS\n"
if step_quit; then
  # The app goes even if memory or OpenCode need a hand, so the steps can be finished one at a time.
  step_setup || true
  step_remove_app
fi

if [ "$FAILURES" -gt 0 ]; then
  printf "\n\033[33m%s item(s) need action. Fix them and re-run this script.\033[0m\n" "$FAILURES"
  exit 1
fi
printf "\n\033[32mJarvis Desktop is uninstalled. Your data and settings are kept (see the INFO lines above).\033[0m\n"
exit 0
