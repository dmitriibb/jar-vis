# Windows Light Jarvis validation

Implementation date: 2026-10-24. Target: Windows 11 Pro 10.0.26300,
AMD Ryzen 7 5800U, approximately 16 GB physical RAM. Build: Windows x64 release,
Tauri 2.12.2 with the system WebView2 runtime. Android was outside this request.

## Automated checks

| Check | Coverage |
|---|---|
| Web Node suite | Origin/prefix/API URL normalization, HTTPS validation, CRLF SSE parsing, abort/reconnect/401 behavior, PCM resampling, speech cancellation/mute, asset isolation and proxy behavior |
| Light client suite | Byte-identical deterministic staging; shared UI in headless installed Edge with a narrow native bridge fixture; setup, real DOM chat/file interactions, authenticated download bytes, MCP, hidden reconnect cancellation, draft preservation, no prompt replay, existing Home-managed widget |
| Gateway suite | Existing authentication/session/attachment/MCP/settings contracts; browser and native-origin speech preflight, single-use WebSocket tickets and disallowed-origin rejection |
| Rust release tests | Download names cannot supply local paths; host and bounded raw-byte save command compile in release mode |
| Native release build | Executable and NSIS installer built; no local speech, model or OpenCode payload is bundled |

The native-bridge fixture tests shared frontend behavior, not Windows permission
dialogs or the OS file picker. Those distinctions matter when reporting parity.

## Native observation and resources

Observed the actual release application with Windows computer-use tooling:
secure `https://tauri.localhost/` origin, first-run server/password screen,
shared appearance, compact transparent pet, expand/collapse and Hide to tray.
The application has one WebView; its renderer/browser/GPU/helper processes must
all be included in a resource report.

Initial prototype measurements, before sign-in, with devtools closed:

| Scenario | Duration / samples | Mean aggregate private working set | Peak | Mean CPU, one-core scale |
|---|---|---|---|---|
| Collapsed static pet | 300.46 s / 128 | 128.08 MiB | 130.71 MiB | 0.000% at script precision |
| Hidden to tray | 61.97 s / 26 | 90.03 MiB | 90.49 MiB | 0.000% at script precision |
| Expanded sign-in screen, subsequent release | 60.65 s / 25 | 147.71 MiB | 151.66 MiB | 3.387%, including two early CPU spikes |

These are initial idle measurements, not a connected voice/chat benchmark or a
claim of zero CPU. The prototype's collapsed aggregate working set was
446.26 MiB and private bytes 215.11 MiB; hidden figures were 432.89 MiB and
177.17 MiB. Summed working sets include shared pages and are not equivalent to
unique resident memory. The plan's 150 MiB target refers to private working set.
The final shared client additionally suspends its idle AudioContext.
The expanded sample had a CPU p95 of 41.7% with activity around seconds 13/18;
samples from second 20 onward were below displayed CPU precision. This short
sample is not evidence that the settled expanded/connected CPU budget passed.

The first release installer measured approximately 1.18 MiB, with an executable
of approximately 3.33 MiB. WebView2's separate runtime installation/cache is
excluded. `assistant/light/release-app/release-info.json` records exact final
artifact sizes, hashes and the canonical UI hash. Raw local measurements go in
ignored `assistant/light/benchmarks/`, never in bundled `dist/` assets.

## Live server connection

The dedicated HTTPS prefix `/jarvis-light/` forwards to Web, including bearer
authentication and WebSocket upgrades. The gateway allows the native origin
`https://tauri.localhost`. See [HTTPS deployment](../deploy/README.md#https-and-clients).

Verified from the Windows host with certificate validation enabled and an
explicit test-only destination-IP mapping:

- Unauthenticated API access returns 401; native-origin preflight returns 204.
- Authenticated `/auth`, `/status`, `/settings` and `/speech` return 200.
- OpenCode and knowledge report available; both existing speech models are loaded.
- STT and TTS ticket-based WebSocket connections both upgrade with 101.
- The existing dashboard route also responded.

The opt-in headless shared-client live check also passed authenticated setup,
session event access, remote Piper playback (74,240 PCM bytes), and synthetic
microphone capture through the resampler and Vosk stream (2,560 PCM bytes sent,
ready/done received), with no uncaught UI errors or AI prompt submission.
Because AudioWorklet fetches bypass the test browser's virtual-origin router,
that harness loads a blob module assembled from the canonical processor/helper
sources. It validates the real audio processing and server protocol; loading
the packaged worklet in native WebView2 still requires the physical acceptance
check below. Microphone and local-network permissions are granted only to the
isolated test browser context, never to the Windows application or OS.

## Remaining acceptance

- User sign-in and physical microphone/headset round trip in native WebView2,
  including initial permission denial, retry, mute and interruption.
- Native Save dialog, file picker/drop/paste and mixed monitor/DPI movement with
  real user interaction; their shared frontend paths have fixture coverage.
- Connected native five-minute RAM/CPU and GPU measurements, long-session and
  repeated voice/upload cycles, plus sufficient cold/warm startup samples.
- Signed Windows distribution once a signing identity is available.

Reproduction commands and lifecycle behavior are documented in
[the client README](../assistant/light/README.md).
