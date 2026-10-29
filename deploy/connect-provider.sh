#!/bin/sh
# Complete provider login interactively, then reload the gateway's model catalog.
set -eu
cd "$(dirname "$0")/.."
printf '%s\n' 'For ChatGPT: select OpenAI, then Codex device code (legacy). Open the displayed link on your PC; keep this terminal open until login succeeds.'
docker compose --env-file deploy/.env -f deploy/compose.yaml exec -e JARVIS_HEADLESS_LOGIN=1 opencode opencode auth login --server http://127.0.0.1:4096
docker compose --env-file deploy/.env -f deploy/compose.yaml restart server
printf '\nRefresh Home and open Jarvis. Choose a model in Jarvis Settings > Backend.\n'
