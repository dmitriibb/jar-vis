# Jarvis Light for Windows

The existing Jarvis Web UI in a separate Tauri 2 / system WebView2 application.
Speech recognition, speech synthesis, AI and knowledge run on your Jarvis server.
The client contains no speech models, OpenCode process, Node/Python runtime or local database.
The full desktop app in `assistant/app` remains independent.

## Run

After building, run `release-app/jarvis-light.exe`, or install
`release-app/Jarvis-Light-Setup.exe`. The installer can install Microsoft's
Evergreen WebView2 runtime if it is missing; the portable executable requires
that runtime already installed. This first release is unsigned.

On first launch enter:

- **Server address:** the HTTPS address of your Jarvis instance, such as `https://jarvis.example.test/jarvis-light/`.
- **Server password:** the existing Jarvis Server secret (`SERVER_TOKEN` in the private server `deploy/.env`, or `JARVIS_SERVER_TOKEN` for a standalone gateway). This is separate from your AI-provider login.

You can also enter another HTTPS Jarvis site, a reverse-proxy prefix, or its
explicit `/api/` address. HTTP is intentionally unavailable in the native
client. The server must allow the exact client origin `https://tauri.localhost`
for API requests and speech WebSockets. The Compose configuration includes it.
The Home-managed `/jarvis/` address uses Home authentication; use the dedicated
`/jarvis-light/` address for this application.

The hostname must resolve on the device and use a certificate it trusts. See the [LAN HTTPS guide](../../deploy/README.md#https-and-clients).

The address and mute preference persist per device. The password stays in
session storage and is cleared on disconnect; expect to sign in after quitting.
No server/provider secret is bundled in the executable or installer.

## Controls

- Click the pet to open/collapse the shared chat panel; hold to talk and release to submit.
- Drag using the small grip above the pet/panel. Dragging does not record speech.
- The crosshair toggles always-on-top. The × hides the application to its tray icon.
- Left-click the tray icon to reopen chat. Right-click it for Open, Hide and **Quit Jarvis Light**.
- Sessions, stop, permission replies, attachments, knowledge, backend/MCP/speech settings and mute use the existing Web interface.
- Downloads open a native Save dialog; uploads support the file picker, paste and HTML drag/drop.

The small pet window does not take keyboard focus. Opening chat enables focus.
Position/top preference are saved independently under the Tauri app identifier
`dev.jarvis.light`; this app does not read or modify full Jarvis configuration.

Microphone permission and any WebView local-network permission must be granted
by the user. Physical microphone/headset acceptance remains a separate check.
When hidden, the client cancels streams/retries/polling and releases audio.
Returning loads a fresh session snapshot; it never resubmits an unsent message
or automatically speaks old history. Remote turns continue on the server.

## Build and verify

Requires Windows Rust/MSVC build tools, Node.js 22.16+, and the Tauri 2 Windows
prerequisites. End users do not need these tools.

```powershell
cd assistant/light
npm ci
npm test
npm run build
powershell -NoProfile -File .\copy-release.ps1
```

`npm run dev` runs a development build. There is no local web server in either
build: a staging script copies `assistant/web/public` byte-for-byte and records
its SHA-256 manifest. Edit those canonical Web files, not `dist`.

The integration tests use installed Microsoft Edge headlessly and synthetic
fixtures; Playwright is a build/test dependency only. Also run:

```powershell
npm test --prefix ../web
npm test --prefix ../../services/server
cargo test --manifest-path src-tauri/Cargo.toml --release --locked
```

Run `node scripts/live-check.mjs` for an opt-in LAN check. Set
`LIGHT_TEST_HOST`, `LIGHT_TEST_IP`, and `LIGHT_TEST_SSH` for your deployment.
The script uses a test-only DNS mapping, a synthetic microphone and an isolated
Edge profile. It keeps the secret in memory and blocks prompt submission.

For native resources, keep the app idle and run:

```powershell
powershell -NoProfile -File .\scripts\measure.ps1 -AppPid <process-id> -Seconds 300 -Scenario connected-idle -OutputPath .\benchmarks\connected.json
```

Create `benchmarks/` first. The script measures the host and its process tree,
including WebView2, without logging command lines or secrets. Results and
remaining acceptance work are in [the testing record](../../docs/LIGHT_JARVIS_TESTING.md).

Android packaging remains future work; this implementation targets Windows x64.
