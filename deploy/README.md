# Deploy Jarvis on a LAN server

The Compose stack runs Jarvis Web, the gateway, OpenCode, PostgreSQL/pgvector, Knowledge, Vosk/Piper speech, Caddy, and an optional DuckDNS updater. OpenCode is pinned to 2.0.26 for the gateway's v2 API. Web and Caddy publish on the configured LAN IPv4. The databases, gateway, OpenCode, and speech worker use the internal Docker network.

## First install

On a Linux host with Docker Compose and Python, clone the repo. Substitute the host's LAN IPv4 in the first command. Pass `--lan-cidr` if client addresses use a subnet other than the host's /24. For a dashboard integration, pass `--home-origin` with that app's exact origin and, if its upstream differs, edit `HOME_UPSTREAM` in the generated configuration.

```sh
python3 deploy/init.py --lan-ip <JARVIS_LAN_IP>
docker compose --env-file deploy/.env -f deploy/compose.yaml up -d --build
sh deploy/connect-provider.sh
```

Initialization creates private `deploy/.env` and `~/jarvis-data` and refuses to overwrite an existing env file. Start with `http://<JARVIS_LAN_IP>:47833/`. Enter `SERVER_TOKEN` from the private env file and select an available model in Web → Settings → Backend. The provider login is separate. If the provider offers device login, follow the verification instructions on your computer. The OpenCode wrapper supports the OpenAI Codex device-code flow on a headless server.

## HTTPS and clients

- Caddy serves the configured LAN address on TCP 443 and 8443. The IP endpoint uses a private CA. Trust the CA on each client that needs voice, and share only its public certificate at `DATA_ROOT/tls/caddy/pki/authorities/local/root.crt`. Caddy accepts clients from `LAN_CIDR` and loopback. Keep router ingress closed.
- The default HTTPS route goes to Jarvis Web. If configured, `HOME_UPSTREAM` takes the root route and can embed Web through a same-origin proxy. Preserve relative paths, the origin-checked resize message, and server-side API authentication. See [the embed contract](../assistant/web/README.md).
- [Jarvis Light for Windows](../assistant/light/README.md) connects through the HTTPS prefix `/jarvis-light/`. It signs in directly to Jarvis. Compose allows the native origin `https://tauri.localhost`; preserve it if setting `JARVIS_LIGHT_ORIGINS`.
- For a trusted certificate on a DuckDNS name, supply `deploy/configure-duckdns.py` a **private** JSON file with `hostname` and `token`. It installs the Caddy site at `DATA_ROOT/duckdns/sites/duckdns.caddy`. Recreate `https` and `duckdns` to apply the updated environment. DNS-01 renews the certificate without public ingress. The updater publishes only the configured private IPv4. Clients must resolve the name to that address. For standalone Web on the DuckDNS hostname, add its exact HTTPS origin to `JARVIS_LIGHT_ORIGINS` alongside the native origin.
- During an update, copy the new DuckDNS template into the persistent sites directory if that site is enabled. Validate Caddy and recreate the HTTPS service. The existing private DNS credential stays in persistent state.

Enable, load, or unload the English/Russian models in Settings → Speech. The first download needs outgoing internet. Later speech processing uses cached models. For protocols and a synthetic smoke test, see [CPU speech](../services/speech/README.md).

## Persistence and backup

| Directory under `DATA_ROOT` | Contents |
| --- | --- |
| `postgres`, `originals` | Knowledge, memory, attachments, and retained source files |
| `opencode` | Conversations, configuration, and provider credentials |
| `gateway` | Shared defaults, MCP connections, generated workspace |
| `speech`, `tls`, `duckdns` | Models, settings, private CA/certificates, DNS configuration |

The bind mounts survive Compose teardown. Preserve `deploy/.env` and the existing database password during updates.

```sh
docker compose --env-file deploy/.env -f deploy/compose.yaml ps
python3 deploy/backup.py
docker compose --env-file deploy/.env -f deploy/compose.yaml up -d --build
```

The backup briefly stops writers, dumps PostgreSQL, archives private state and source/configuration, writes checksums and a `COMPLETE` marker, and restarts the previous services. Copy the full timestamp directory from `~/jarvis-backups/` to private off-host storage. Snapshots contain credentials, conversations, and originals. Back up connected apps separately.

Restore a trusted snapshot to an unused directory and Compose project. The script verifies checksums, starts an empty database, imports the dump, and starts the archived stack. Pass `--home-origin` when the dashboard address changes and `--lan-cidr` for a non-default subnet.

```sh
python3 deploy/restore.py /path/to/snapshot ~/jarvis-restored --lan-ip <NEW_LAN_IP> --project jarvis-restored
```

Stop the old writers before running against restored provider/session state. Verify conversations, documents, facts, and client access before switching clients. When restoring older snapshots, check their archived proxy settings against the new LAN before switching traffic.

## MCP, verification, and credentials

Manage independent remote connections under Web → Settings → MCP servers. The private configuration lives under `DATA_ROOT/gateway/mcp.json`. Refresh MCP reloads the gateway workspace's tool schemas after changes. Finish active turns first. HTTP endpoints must be on the LAN or loopback. The built-in Knowledge connection also accepts the internal Docker service name.

- `deploy/smoke.mjs` uses synthetic fixtures for MCP memory and keyword retrieval. Run inside the gateway with `SMOKE_PHASE=seed`, restart, then use `verify` and `cleanup`. It does not call an AI model.
- `python3 deploy/test-knowledge.py` builds the test image and uses an isolated database. The separate [attachment smoke test](../docs/CHAT_ATTACHMENTS.md#verification) is opt-in and uses the configured model.
- `python3 deploy/rotate-secrets.py` rotates the database password and service secrets. Update clients and the dashboard's private server secret afterward, then take a fresh backup. Provider login has separate credentials.

Keep env files, local addresses, DNS credentials, and snapshots out of Git. Avoid sharing rendered Compose configuration or unfiltered DNS errors because they can contain credentials.
