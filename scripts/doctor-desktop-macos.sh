#!/usr/bin/env bash
# Check a Jarvis Desktop installation on macOS without changing anything.
exec "$(dirname "$0")/install-desktop-macos.sh" --check-only "$@"
