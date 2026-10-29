#!/bin/sh
# OpenCode 2.0.26 unconditionally launches xdg-open even for device-code login.
# This container has no desktop. Keep the device-code poller alive; the human
# opens the already displayed verification URL on their own PC.
set -eu
if [ "${JARVIS_HEADLESS_LOGIN:-}" != "1" ]; then
    printf '%s\n' 'No browser is available here. Use sh deploy/connect-provider.sh and choose device-code login.' >&2
    exit 1
fi
case "${1:-}" in
    https://auth.openai.com/codex/device|https://auth.openai.com/codex/device\?*)
        printf '\n%s\n' 'Headless server: open the verification link shown above on your PC and enter the displayed code. Keep this terminal open.'
        ;;
    *)
        printf '%s\n' 'This server supports the OpenAI device-code login flow. Select Codex device code instead of browser callback login.' >&2
        exit 1
        ;;
esac
