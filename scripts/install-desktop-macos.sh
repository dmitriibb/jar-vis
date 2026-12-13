#!/usr/bin/env bash
# Install or check Jarvis Desktop on macOS (Apple Silicon).
#
# Idempotent: every step checks before it acts, so the script can be re-run at any time
# (also to upgrade after `git pull`). Each line starts with one of:
#   OK              already in place
#   FIXED           was missing or outdated, and this script set it up
#   ACTION NEEDED   the user (or the agent driving this script) must do something; the line says what
#   INFO            for information only
#
# Steps (the same as scripts/install-desktop-windows.ps1; keep both, INSTALL.md and the
# smoke test in step with each other, see AGENTS.md):
#   1. Prerequisites: Apple Silicon, Xcode command-line tools, Homebrew, Rust, Node.js, CMake, Docker, OpenCode
#   2. Build the app and jarvis-setup (release)
#   3. Install the app into /Applications
#   4. Set up Jar-vis with jarvis-setup: data and projects folders, config, memory in Docker,
#      speech models, agents and memory tools in OpenCode
#   5. Smoke test (jarvis-setup check): config, memory, models, OpenCode, a speech round trip
#   6. Launch, and list what is left for the user
#
# Usage:
#   scripts/install-desktop-macos.sh [--data-dir <folder>] [--projects-dir <folder>] [--no-memory] [--no-launch] [--check-only]
#
# Written to the Windows script's steps; its first run on a Mac is phase P7 of
# plan.jarvis-desktop-v2.md.

set -u

DATA_DIR=""
PROJECTS_DIR=""
NO_MEMORY=0
NO_LAUNCH=0
CHECK_ONLY=0
while [ $# -gt 0 ]; do
  case "$1" in
    --data-dir) DATA_DIR="${2:-}"; shift 2 ;;
    --projects-dir) PROJECTS_DIR="${2:-}"; shift 2 ;;
    --no-memory) NO_MEMORY=1; shift ;;
    --no-launch) NO_LAUNCH=1; shift ;;
    --check-only) CHECK_ONLY=1; shift ;;
    -h|--help) sed -n '2,24p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_DIR="$REPO_ROOT/assistant/app"
TAURI_DIR="$APP_DIR/src-tauri"
RELEASE_DIR="$TAURI_DIR/target/release"
SETUP_BIN="$RELEASE_DIR/jarvis-setup"
BUNDLE="$RELEASE_DIR/bundle/macos/Jar-vis.app"
INSTALLED="/Applications/Jar-vis.app"
FAILURES=0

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

have() { command -v "$1" >/dev/null 2>&1; }

# Load Homebrew and cargo into PATH when they are installed but not yet on it.
refresh_path() {
  if [ -x /opt/homebrew/bin/brew ]; then eval "$(/opt/homebrew/bin/brew shellenv)"; fi
  if [ -d "$HOME/.cargo/bin" ]; then PATH="$HOME/.cargo/bin:$PATH"; fi
  export PATH
}

# brew_tool <name> <command> <formula> [version check]
brew_tool() {
  local name="$1" cmd="$2" formula="$3"
  if have "$cmd"; then result OK "$name" "$("$cmd" --version 2>/dev/null | head -n 1)"; return 0; fi
  if [ "$CHECK_ONLY" = 1 ] || ! have brew; then result "ACTION NEEDED" "$name" "brew install $formula"; return 1; fi
  echo "  installing $name with Homebrew..."
  if brew install "$formula" >/dev/null && have "$cmd"; then
    result FIXED "$name" "$("$cmd" --version 2>/dev/null | head -n 1)"
  else
    result "ACTION NEEDED" "$name" "brew install $formula failed; run it by hand"
    return 1
  fi
}

step_prerequisites() {
  printf "\n[1] Prerequisites\n"
  refresh_path
  if [ "$(uname -s)" = Darwin ] && [ "$(uname -m)" = arm64 ]; then
    result OK "macOS on Apple Silicon" "$(sw_vers -productVersion)"
  else
    result "ACTION NEEDED" "macOS on Apple Silicon" "found $(uname -s) $(uname -m); Jarvis Desktop supports Apple Silicon Macs"
  fi

  if xcode-select -p >/dev/null 2>&1; then
    result OK "Xcode command-line tools" "$(xcode-select -p)"
  else
    result "ACTION NEEDED" "Xcode command-line tools" "run: xcode-select --install, finish the dialog, then re-run"
  fi

  if have brew; then
    result OK "Homebrew" "$(brew --version | head -n 1)"
  else
    result "ACTION NEEDED" "Homebrew" "install it from https://brew.sh, then re-run"
  fi

  if have rustup; then
    result OK "Rust (rustup)" "$(rustc --version 2>/dev/null)"
  elif [ "$CHECK_ONLY" = 1 ] || ! have brew; then
    result "ACTION NEEDED" "Rust (rustup)" "brew install rustup && rustup-init -y"
  else
    echo "  installing Rust with Homebrew and rustup..."
    if brew install rustup >/dev/null && rustup-init -y --no-modify-path >/dev/null; then
      refresh_path
      result FIXED "Rust (rustup)" "$(rustc --version 2>/dev/null)"
    else
      result "ACTION NEEDED" "Rust (rustup)" "brew install rustup && rustup-init -y"
    fi
  fi

  brew_tool "Node.js" node node
  if have node; then
    local major
    major="$(node --version | sed 's/^v//' | cut -d. -f1)"
    if [ "$major" -lt 22 ]; then result "ACTION NEEDED" "Node.js 22+" "found $(node --version); brew upgrade node"; fi
  fi
  brew_tool "CMake" cmake cmake

  # Docker Desktop is not installed automatically: the user accepts its licence.
  if ! have docker && [ -x /Applications/Docker.app/Contents/Resources/bin/docker ]; then
    PATH="/Applications/Docker.app/Contents/Resources/bin:$PATH"
  fi
  if ! have docker; then
    result "ACTION NEEDED" "Docker Desktop" "install Docker Desktop for Apple Silicon, start it, then re-run"
  elif docker info --format '{{.ServerVersion}}' >/dev/null 2>&1; then
    result OK "Docker Desktop" "$(docker --version)"
  else
    result "ACTION NEEDED" "Docker Desktop" "installed but the engine is not running; start Docker Desktop"
  fi

  if ! have opencode; then
    result "ACTION NEEDED" "OpenCode 2.x" "install OpenCode 2.x from https://opencode.ai, then run: opencode auth login"
  elif opencode --version 2>/dev/null | grep -Eq '^v?2\.'; then
    result OK "OpenCode 2.x" "$(opencode --version)"
  else
    result "ACTION NEEDED" "OpenCode 2.x" "found $(opencode --version); Jarvis needs OpenCode 2.x"
  fi
}

# outdated <target> <paths...>: true when a source file is newer than the target.
outdated() {
  local target="$1"; shift
  [ -e "$target" ] || return 0
  local newer
  newer="$(find "$@" -type f -newer "$target" -not -path '*/target/*' -not -path '*/node_modules/*' -not -path '*/dist/*' 2>/dev/null | head -n 1)"
  [ -n "$newer" ]
}

step_build() {
  printf "\n[2] Build\n"
  if ! outdated "$BUNDLE" "$APP_DIR/src" "$APP_DIR/package.json" "$APP_DIR/package-lock.json" \
      "$TAURI_DIR/src" "$TAURI_DIR/Cargo.toml" "$TAURI_DIR/Cargo.lock" "$TAURI_DIR/resources" \
      "$TAURI_DIR/tauri.conf.json" "$REPO_ROOT/assistant/agents" "$REPO_ROOT/assistant/skills" \
      "$REPO_ROOT/assistant/pets" && [ -x "$SETUP_BIN" ]; then
    result OK "app build" "$BUNDLE"
    return 0
  fi
  if [ "$CHECK_ONLY" = 1 ]; then result "ACTION NEEDED" "app build" "missing or older than the sources; run the installer"; return 1; fi
  (
    set -e
    cd "$APP_DIR"
    if [ ! -f node_modules/.package-lock.json ] || [ package-lock.json -nt node_modules/.package-lock.json ]; then
      echo "  npm ci..."
      npm ci --no-audit --no-fund
    fi
    # tauri build builds the frontend, the app and jarvis-setup, then the bundle, in one compile.
    # (A separate `cargo build` first compiled the app twice: tauri builds with other settings.)
    echo "  building the app and jarvis-setup, then the bundle (about 10 minutes the first time)..."
    npx tauri build --bundles app
  ) 2>&1 | sed 's/^/  /'
  if [ "${PIPESTATUS[0]}" -ne 0 ] || [ ! -d "$BUNDLE" ]; then
    result "ACTION NEEDED" "app build" "the build failed; fix the error above and re-run"
    return 1
  fi
  result FIXED "app build" "$BUNDLE"
}

# Stops the app and the work tools OpenCode runs from the bundle (jarvis-work); OpenCode starts them again when
# jarvis-setup reloads it.
stop_installed_app() {
  if pgrep -f "$INSTALLED/Contents/MacOS/" >/dev/null 2>&1; then
    result INFO "Jar-vis" "quitting the running app to update it"
    osascript -e 'tell application "Jar-vis" to quit' >/dev/null 2>&1 || true
    sleep 2
    pkill -f "$INSTALLED/Contents/MacOS/" >/dev/null 2>&1 || true
  fi
  # A process that was just stopped can stay listed for a moment.
  local i=0
  while pgrep -x jar-vis >/dev/null 2>&1 && [ "$i" -lt 10 ]; do
    sleep 1
    i=$((i + 1))
  done
  if pgrep -x jar-vis >/dev/null 2>&1; then
    result "ACTION NEEDED" "Jar-vis" "another copy is running; quit it and re-run"
    return 1
  fi
}

step_install() {
  printf "\n[3] Install\n"
  # Signing changes the installed binary, so the stamp holds the hash of the build that was installed.
  local built="$BUNDLE/Contents/MacOS/jar-vis" stamp="$HOME/Library/Application Support/jarvis/.installed-from" hash=""
  [ -f "$built" ] && hash="$(shasum -a 256 "$built" | cut -d' ' -f1)"
  if [ -d "$INSTALLED" ] && [ -n "$hash" ] && [ -f "$stamp" ] && [ "$(cat "$stamp")" = "$hash" ]; then
    result OK "app installed" "$INSTALLED"
    return 0
  fi
  if [ "$CHECK_ONLY" = 1 ]; then result "ACTION NEEDED" "app installed" "missing or older than the build; run the installer"; return 1; fi
  stop_installed_app || return 1
  rm -rf "$INSTALLED"
  if ! ditto "$BUNDLE" "$INSTALLED"; then
    result "ACTION NEEDED" "app installed" "could not copy to /Applications; copy $BUNDLE there by hand"
    return 1
  fi
  # Ad-hoc signature: macOS may ask again for Microphone and Accessibility after a rebuild.
  codesign --force --deep --sign - "$INSTALLED" >/dev/null 2>&1 || true
  mkdir -p "$(dirname "$stamp")" && printf '%s' "$hash" > "$stamp"
  result FIXED "app installed" "$INSTALLED"
}

run_setup() {
  "$SETUP_BIN" "$@"
  [ $? -eq 0 ] || FAILURES=$((FAILURES + 1))
}

step_setup() {
  printf "\n[4] Jar-vis setup\n"
  stop_installed_app || return
  set -- setup
  [ -n "$DATA_DIR" ] && set -- "$@" --data-dir "$DATA_DIR"
  [ -n "$PROJECTS_DIR" ] && set -- "$@" --projects-dir "$PROJECTS_DIR"
  [ "$NO_MEMORY" = 1 ] && set -- "$@" --no-memory
  run_setup "$@"
}

step_smoke_test() {
  printf "\n[5] Smoke test\n"
  if [ ! -x "$SETUP_BIN" ]; then result "ACTION NEEDED" "smoke test" "jarvis-setup is not built yet; run the installer"; return; fi
  run_setup check
}

step_launch() {
  printf "\n[6] Launch\n"
  result INFO "permissions" "on first use allow the Microphone; for the Right Command key allow Jar-vis under System Settings > Privacy & Security > Accessibility, then restart it"
  if [ "$CHECK_ONLY" = 1 ] || [ "$NO_LAUNCH" = 1 ]; then return; fi
  if pgrep -f "$INSTALLED/Contents/MacOS/" >/dev/null 2>&1; then result OK "Jar-vis" "running"; return; fi
  open "$INSTALLED" && result FIXED "Jar-vis" "started; the pet appears on the desktop"
}

if [ "$CHECK_ONLY" = 1 ]; then echo "Jarvis Desktop installer for macOS (check only)"; else echo "Jarvis Desktop installer for macOS"; fi
step_prerequisites
if [ "$FAILURES" -gt 0 ] && [ "$CHECK_ONLY" = 0 ]; then
  printf "\n%s prerequisite(s) need action. Fix them and re-run this script.\n" "$FAILURES"
  exit 1
fi
INSTALLED_OK=0
if step_build && step_install; then INSTALLED_OK=1; fi
if [ "$CHECK_ONLY" = 1 ]; then
  step_smoke_test
elif [ "$INSTALLED_OK" = 1 ]; then
  step_setup
  [ "$FAILURES" -eq 0 ] && step_smoke_test
fi
[ "$INSTALLED_OK" = 1 ] && step_launch

echo
if [ "$FAILURES" -gt 0 ]; then
  echo "$FAILURES item(s) need action. Fix them and re-run this script; finished steps are skipped."
  exit 1
fi
echo "Jar-vis is installed. Hold Right Command, speak, and let go."
exit 0
