# Light Jarvis on Web, Windows and Android

Date: 2026-10-24. Status: Windows light client implemented in `assistant/light` following the user's desktop-only implementation request. Release build, feature fixtures and initial native idle measurements are available; physical-device acceptance remains in [the testing record](docs/LIGHT_JARVIS_TESTING.md). Android implementation and its feasibility gate remain future work.

## 1. Recommendation

Keep the existing light web client as the single UI implementation. Package those same HTML, CSS, JavaScript and pet assets in a **new, minimal Tauri 2 app** for Windows and Android. Use the operating system's WebView and connect directly to the existing Jarvis Server through its HTTPS proxy.

This is feasible without turning Light Jarvis into another heavy desktop app. Cross-platform does not necessarily mean shipping a browser engine: Tauri uses WebView2 on Windows and the system Android WebView. Both remain Chromium-based runtimes with real memory costs. Avoid promising tiny RAM consumption just because the installer is small. [Tauri WebView documentation](https://v2.tauri.app/reference/webview-versions/), [WebView2 process model](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/process-model).

The architecture choice is conditional on an early Windows/Android prototype passing voice, file-handling and resource checks. Keep a small Kotlin WebView shell as the Android fallback if Tauri needs disproportionate mobile integration work. Either shell must consume the same web assets.

An installable PWA is a useful optional distribution path and performance baseline, but it should not replace the requested Windows installer and Android application.

## 2. Implementation baseline

[Web](assistant/web/README.md) owns the shared static UI. Windows Light packages
the same files and connects to the [gateway](services/server/README.md) over
HTTPS. The gateway handles sessions, live events, MCP, attachments and speech
tickets. [CPU speech](services/speech/README.md) runs on the server. Desktop
keeps its own UI, local speech engines and direct OpenCode access.

The [Windows testing record](docs/LIGHT_JARVIS_TESTING.md) covers implementation
evidence and remaining native acceptance. Later sections describe design and
acceptance criteria for Android and cross-platform parity.

## 3. Product contract and assumptions

**Required:** the same appearance, interaction patterns and light-client functionality on all three platforms, with very low idle CPU and bounded memory use. A UI fix should ship to every platform from one source change.

**Assumptions for the first release:**

- Android is a normal foreground application. The floating pet lives inside the app. Drawing over other apps, wake words, background recording and locked-screen playback are separate future features.
- Windows opens a compact pet/chat window. A tray icon can reopen it; always-on-top is optional. Full-desktop global push-to-talk and local OpenCode launching are outside light-client parity.
- “Same look” means the same design, pet, controls and conversation rendering, adapted for phone size, safe areas and the software keyboard. Native permission dialogs and file pickers use the platform's UI.
- Speech recognition, speech synthesis, AI, knowledge and conversation persistence stay remote. Offline mode explains the connection problem; it does not run local inference or silently queue prompts for later submission.
- Start with Windows 11 x64 and an Android arm64 phone. **Unknown:** the actual oldest Android/device combination to support; record it in milestone L0 before selecting the supported minimum. Other CPU architectures come after demand is established.
- “Remote” means reachable over the existing LAN or an already configured private network. Installing an Android client does not make the LAN server reachable over cellular. Public exposure or a new VPN is a separate deployment decision.

### Feature parity checklist

| Existing light-client feature | Windows and Android acceptance |
|---|---|
| Pet, expandable/minimized panel, working/offline/listening/speaking states | Same shared assets and interactions; mouse and touch both work |
| Server connection, disconnect, errors and reconnect | User can configure a reachable HTTPS endpoint before authenticating |
| Recent sessions, new session, streamed replies and tool activity | Same server sessions and recovery snapshots across devices |
| Stop and permission replies | Existing gateway arbitration, including simultaneous clients |
| Hold pet to speak, release to submit | Same threshold and recording limit; interruption and cancellation work |
| Spoken short answers, mute/unmute, test voice | Remote Piper audio; history and reconnects do not replay old speech |
| Backend model/agent, MCP and speech settings | Existing settings stay available; backend changes are shared, mute stays per device |
| Chat image/PDF/Markdown/text attachments | Picker everywhere; paste/drop wherever platform input supports them |
| Saved attachments, download and reattach | Authenticated download/save works in each shell, not just a desktop anchor click |
| Knowledge upload, import state, citations, source inspection/deletion | Same API and limits; missing knowledge does not break chat |
| Home-managed widget and standalone browser | Continue to work with relative paths and verified resize messages |

## 4. Framework decision

These are architectural tradeoffs, not measured performance rankings:

| Option | Fit for this repository | Decision |
|---|---|---|
| PWA | Reuses the page and browser runtime; convenient installation where supported | Optional early delivery/baseline; native integration remains browser-dependent |
| **Tauri 2** | Reuses plain web assets, supports both requested platforms and matches existing Rust/Tauri knowledge | **Preferred shell**, subject to prototype gates |
| Tauri on Windows + minimal Kotlin WebView on Android | Keeps the same UI; adds a second small platform shell with direct Android API access | Android fallback for permission, files or lifecycle blockers |
| Capacitor on Android + Tauri on Windows | Also reuses the web UI; supplies a mobile bridge/plugin ecosystem | Consider if several proven mobile plugins materially reduce custom work |
| Handwritten Win32/WebView2 + Kotlin WebView | Maximum shell control, but two native integration/build paths | Windows fallback only if measured Tauri overhead is the problem |
| Electron | Reuses web UI, but bundles Chromium/Node and needs another Android solution | Poor fit for the stated distribution goals |
| Flutter, React Native or native UI rewrite | Requires rebuilding/maintaining the current DOM/CSS interface | Unnecessary for current parity requirements; no assumption that these are inherently slow |

PWA installation depends on browser/platform requirements. Capacitor is a native runtime for web apps; adopting it does not require an Ionic UI rewrite. Electron explicitly bundles Chromium and Node. [PWA installation](https://developer.mozilla.org/en-US/docs/Web/Progressive_web_apps/Guides/Making_PWAs_installable), [Capacitor introduction](https://capacitorjs.com/docs/basics/workflow), [Electron process model](https://www.electronjs.org/docs/latest/tutorial/process-model).

If the WebView itself exceeds the memory requirement, replacing Tauri with a thinner shell may save little. At that point the real choice is a higher RAM budget, unloading the WebView while inactive, or a separately scoped native UI rewrite. Measure before choosing.

## 5. Shared architecture

```text
assistant/web/public                 one canonical UI and audio implementation
    |-- server-hosted browser page / Home widget
    `-- deterministic asset staging for assistant/light
            |-- Windows: Tauri + system WebView2
            `-- Android: Tauri + system Android WebView
                         (Kotlin WebView fallback if needed)

all clients -- HTTPS API / streamed fetch / WSS --> existing public proxy
            --> Jarvis Server --> OpenCode / knowledge / speech worker
```

Proposed additions:

```text
assistant/light/
  package.json                 build-time tooling only
  scripts/stage-web.mjs         copy shared assets and verify hashes
  src-tauri/                   new minimal Rust host and platform configuration
  dist/                        generated assets; ignored by Git
assistant/web/public/platform.js
                               small platform adapter; browser default
docs/LIGHT_JARVIS_TESTING.md    feature matrix and reproducible measurements
```

### Keep sharing simple

1. Keep `assistant/web/public` canonical initially. Do not create Windows/Android copies to edit independently or migrate the current UI to Svelte/React.
2. Stage the web assets byte-for-byte into the shell build. Record UI version/hash in release metadata so platform parity is auditable.
3. Introduce a narrow platform adapter for lifecycle notifications, window actions, external links and file save/pick fallbacks. Browser behavior is the default. Add native adapters only where a tested browser API cannot provide parity.
4. Keep gateway requests, event parsing, speech protocol and rendering in shared JavaScript. Avoid moving networking/audio into Rust merely because a native host is available.
5. Use one WebView for pet, chat and settings. On Windows resize the same window between pet and panel; avoid separate hidden settings/chat WebViews. Distinguish pet hold from window dragging so moving it cannot submit audio accidentally.
6. Give Light Jarvis its own app ID, settings/data directory, executable name and installer identity. The full desktop and light app must install, run and uninstall independently.

### Bundle the UI; keep services remote

Bundle trusted UI files in each native release. Do not load a changeable remote page into a privileged native bridge as the default design. This gives a reliable connection/offline screen and ties native permissions to reviewed application code. Native UI updates initially require a new app release; server-hosted Web still updates by refresh.

Create the host from a minimal template. Do not import the full desktop Rust crate and hide functionality with flags: even disabling its optional speech features leaves other audio, hotkey and orchestration dependencies. No client-side Node/Python process, local HTTP server, OpenCode executable, inference library, model download or database belongs in the light package.

## 6. Integration work that must be explicit

### Endpoint, authentication and deployment

- Native first launch must expose endpoint + server secret without requiring a working local `/api`. A bundled page cannot use the browser's blank-URL same-origin proxy default.
- Add an explicit normalized API base URL that supports a reverse-proxy prefix, for example `https://host/jarvis/api/`. Preserve browser origin-only configuration by migrating it to `origin/api/`; preserve Home-managed relative routing. Join routes without dropping the prefix or adding `/api` twice. Speech WSS URLs must use the same base.
- Point native clients at the public HTTPS proxy, not Docker service names or unpublished gateway/worker ports. Check DNS resolution and certificate trust separately on Windows and the phone. Existing notes record a LAN DNS filtering problem; its current status needs verification on the target devices.
- Use a stable secure bundled origin. Tauri documents `useHttpsScheme: true` for Windows/Android custom protocols; verify `isSecureContext`, AudioWorklet loading and the actual release origins in L1. This also prevents connections to insecure HTTP endpoints. [Tauri configuration](https://v2.tauri.app/reference/config/#usehttpsscheme).
- Extend the gateway HTTP CORS **and** speech WebSocket origin allowlists with the exact observed shell origins. Allow origins explicitly, retain authentication and avoid wildcard/`null` origins. Development origins remain separate configuration.
- Use the existing bearer flow for bundled cross-origin clients; retain browser/Home cookie flows. Keep authenticated `fetch` streaming and single-use speech tickets. Redact tickets/secrets from logs; never put the server secret into a URL.
- Default to the current session-only secret lifetime. Save the nonsecret endpoint and mute preference per device. If persistent sign-in is later requested, use an OS-protected credential adapter; do not silently switch to plaintext local storage.
- Server switching aborts streams, clears the previous session/authentication state and requires credentials for the new endpoint. A 401 returns to sign-in instead of retrying forever.

### Microphone and playback

- Preserve the existing PCM/resampling protocol and server Vosk/Piper selections. Do not replace them with operating-system recognition/voices, which would change behavior across devices.
- On Android, request runtime microphone permission after the user's talk gesture and ensure the WebView permission request is handled too. Grant only audio capture for the trusted bundled origin. Test initial denial, permanent denial, revocation and releasing the pet while a permission dialog is open. Android exposes this second permission layer through `WebChromeClient.onPermissionRequest`. [Android PermissionRequest](https://developer.android.com/reference/android/webkit/PermissionRequest).
- Verify Windows WebView2 microphone permission and OS privacy-denial handling as well.
- Test AudioWorklet, sample rates, touch pointer cancellation, audio unlock and Bluetooth/headset routing on a physical Android phone. An emulator-only success does not pass the gate.
- On focus loss/background/lock, stop recording/playback and release microphone tracks; suspend or close the idle AudioContext when safe. Resume audio through a new deliberate gesture. Retain the existing recording limit and immediate mute/interruption.
- If WebView microphone integration is blocked, first try a small platform permission hook. A native PCM capture adapter is a last resort and must feed the same speech protocol; account for its extra maintenance before choosing it.

### Attachments and mobile layout

- Verify native file-picker results work with the existing FormData upload, MIME types, four-file/10 MiB each/20 MiB turn limits, cancellation and reattachment.
- Test Android document/content URIs and provider-backed files. Add a bounded adapter only if the shell cannot expose them as browser Files.
- Implement a save/export adapter if the current authenticated blob + `<a download>` path does not work in the WebView. Cover both chat originals and knowledge originals; never send a bearer credential to an external browser to complete a download.
- Preserve HTML drag/drop on Windows; Tauri's native drag/drop handler can intercept it, so configure the handler deliberately. [Tauri drag/drop setting](https://v2.tauri.app/reference/config/#dragdropenabled).
- Test the existing CSS at narrow widths with keyboard open, rotation, large text and safe-area insets. Android Back closes the active source/settings/panel before leaving the app. Keep buttons reachable and hold-to-talk usable with touch.

### Lifecycle and native access

- Separate “panel minimized but pet visible” from “application hidden/backgrounded.” The visible pet remains interactive. A collapsed Windows panel must not retain keyboard focus invisibly.
- When backgrounded, stop status polling, event retries and speech; abort pending connect attempts. On foreground, reconnect once with bounded exponential backoff/jitter, restore the selected session from a fresh snapshot and preserve any in-memory unsent draft. Never automatically resubmit a prompt or replay historical TTS.
- Android process recreation restores endpoint/mute/selected-session metadata where available and safely asks for the session secret again. Remote turns continue on the server while the app is suspended; their results are recovered on return.
- Windows tray Hide may retain one suspended WebView initially. If measurements fail, destroy/recreate it while keeping only the small tray host; measure resume latency and sign-in behavior. True Quit exits the host and its owned WebView processes.
- Use a small native capability list and a defined CSP. Do not copy the full desktop's `csp: null`. Keep external navigation out of the privileged app WebView; validate external HTTPS links and open them in the system browser. Native commands and microphone grants apply only to bundled content. [Tauri capabilities](https://v2.tauri.app/security/capabilities/).

## 7. Performance requirements and measurement

**Unknown today:** actual full-desktop baseline, browser baseline, light-shell RAM/CPU, cold start and Android battery cost. The numbers below are proposed engineering targets, not forecasts or measured results. L0/L1 must record results and settle budgets before feature rollout. A failed budget triggers investigation or a documented product decision, not an unreported relaxation.

| Metric | Initial target |
|---|---|
| Shared UI assets | Under 200 KiB uncompressed, excluding required app launcher icons |
| Windows release installer | At most 15 MiB, excluding separately reported WebView2 runtime installation |
| Android arm64 device APK | At most 20 MiB; also report installed size and store/device download size separately |
| Windows connected idle, static visible pet | At most 150 MiB aggregate private working set across host and attributable WebView processes |
| Android connected idle | At most 150 MiB aggregate PSS across app and attributable WebView processes |
| Idle CPU after settling | Average at most 0.5% of one CPU core over five minutes; report p95 and GPU activity too |
| Hidden/background operation | No app polling, retry loops, microphone, audio processing or app-requested wake locks; CPU near zero |
| Startup to usable connection/chat UI | p95 at most 2 s warm / 4 s cold on named reference devices; exclude server inference |
| Repeated use | No monotonic retained-memory growth after 30 voice turns, 20 session changes and 10 upload/download cycles |

Memory metrics differ by OS and are not directly comparable. On Windows, report total working set/private bytes alongside the private-working-set budget. On Android, collect PSS for attributable renderer processes as well as the app; document shared-process attribution rather than double-counting it. A tiny host executable alone is not evidence of low total memory.

Benchmark release builds with devtools closed. Record hardware, OS, WebView provider/version, commit/UI hash, backend and test fixture. Compare the same conversation/tasks in browser Web, new native shells and the existing full desktop. Measure full desktop with speech unloaded and loaded separately; report server speech memory separately from client resources.

Run at least five cold/warm starts and record every result; gather more samples before treating p95 as a reliable release statistic. Sample idle for five minutes, then run typed streaming, a 60-second voice attempt, cancellation/mute, attachments near current limits, reconnect, background/resume and a longer battery observation on Android. Report settled memory, peaks, average/p95 CPU, network traffic and latency.

Shared optimizations, driven by those measurements:

- Stop animation when hidden; provide a static idle pet/low-motion mode and keep state-change feedback. Check visible pet animation cost before retaining continuous movement.
- Replace unconditional 30-second polling with lifecycle-aware scheduling; avoid duplicate event subscriptions and overlapping refreshes. Back off while disconnected.
- Bound transcript DOM/history, attachment preview buffers, object URLs and queued audio. Release completed sources, readers, worklets, timers and abort controllers. Fetch older history on demand if a measured long-session problem requires it.
- Avoid full message-tree reconstruction for every text delta. Make targeted rendering changes only where profiles show avoidable work.
- Use Evergreen WebView2 rather than bundling a fixed browser runtime; clearly report any runtime download/install prerequisite. [Microsoft WebView2 distribution](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution).

## 8. Implementation milestones

Complete in order. No deployment or full-desktop migration is necessary to begin.

### L0 — Baseline and acceptance contract

- Freeze the parity checklist against current Web, including speech, MCP and attachments.
- Record target Windows hardware and Android phone/OS/WebView versions, endpoint reachability/DNS and the desired minimum Android support.
- Capture baseline asset size, client RAM/CPU/startup and current Web voice/file behavior using reproducible steps.
- Document which budgets are accepted and which still need prototype evidence in `docs/LIGHT_JARVIS_TESTING.md`.

**Exit:** reference devices and a repeatable comparison procedure exist; pre-existing browser/network failures are distinguished from shell failures.

### L1 — Minimal shell proof on both platforms

- Create isolated `assistant/light` with pinned stable Tauri 2 tooling, lockfiles, separate app identity and deterministic staged assets. Do not depend on `assistant/app`.
- Build release Windows and Android packages with one WebView, secure bundled origin and a temporary/configurable HTTPS endpoint.
- Prove authenticated API + SSE fetch, STT ticket/WSS + AudioWorklet, Piper playback/mute, one upload and one authenticated download on both platforms.
- Exercise Android microphone deny/retry/background/resume on the actual phone. Measure empty shell versus loaded UI to locate costs.
- Record package size, total-process idle resources and startup against section 7.

**Decision gate:** continue with Tauri on both if behavior and budgets pass. If Android requires substantial framework work, compare a minimal Kotlin WebView proof using exactly the same assets and choose based on measured results/integration effort. Use Android's supported HTTPS-style asset loading for that fallback, not `file://` workarounds. [Android local web content](https://developer.android.com/develop/ui/views/layout/webapps/load-local-content).

**Exit:** both requested platforms have a demonstrated viable shell, or a specific measured blocker and an explicit revised architecture decision. Do not postpone Android voice feasibility until after Windows completion.

### L2 — Shared client preparation

- Add the platform adapter, native first-run connection screen behavior and normalized API-base routing.
- Integrate chosen native permission/file/lifecycle hooks. Preserve browser storage/auth and Home-managed behavior.
- Implement lifecycle-aware polling/reconnect, idle audio release and animation controls.
- Add focused regression coverage for prefixed API/WSS URLs, endpoint switching/401, one event stream after resume, no duplicate prompt/TTS, audio cleanup and attachment handling.
- Run existing Web/server regression suites; resolve shared-client regressions before proceeding.

**Exit:** browser, widget and both shells use the same functional client; no divergent platform UI copies.

### L3 — Windows release candidate

- Add compact window sizing/position persistence, pet/panel switching, optional tray reopen and clear Hide/Quit behavior.
- Verify microphone privacy prompts, drag/drop/paste, file save, display scaling/multiple monitors and keyboard operation.
- Produce an installable release using the system WebView2 runtime, plus documented runtime detection/bootstrap behavior.
- Verify side-by-side operation with full Jarvis and independent uninstall/settings paths. Re-run Windows resource gates after native integrations.

**Exit:** Windows parity checklist passes with installer and benchmark report.

### L4 — Android release candidate

- Finish touch/keyboard/safe-area/Back handling, picker/download adapters and Activity recreation handling.
- Test headset routing, interrupted permissions/recording, lock/unlock, Wi-Fi loss/change and server restart.
- Produce a signed arm64 APK for private installation; retain signing material outside source control. Add an AAB/store pipeline only when store distribution is wanted.
- Complete feature parity and CPU/memory/battery checks on the reference phone; test a second WebView/device version if claiming support beyond that phone.

**Exit:** Android parity checklist passes with signed package and benchmark report; foreground/background behavior is documented accurately.

### L5 — Release and maintenance

- Add a reproducible build/check pipeline for canonical UI hashes, package contents and both platform builds. Test that no local speech/OpenCode payload enters an artifact.
- Run one end-to-end conversation across Web, Windows and Android, including interruption, a permission reply, an attachment, source inspection and session recovery.
- Give the shell/UI an explicit version. Add a small additive gateway capability/version response, or an equivalent compatibility contract, so older installed apps receive an actionable error rather than failing silently after server changes.
- Initially ship signed app updates through the chosen distribution channel; Web continues refresh-based updates. Preserve a previous release and document downgrade behavior. Do not add remote-JS hot updates in the first release.
- Optionally add a web manifest/icons for PWA installation. If adding a service worker/offline shell, scope caching to versioned static assets; do not cache authenticated APIs, transcripts, files or speech tickets. Preserve `/jarvis/` subpath and iframe behavior.
- Update Web/root documentation with the distinction between full Jarvis and Light Jarvis, installation, connection, supported devices and measured budgets.

**Exit:** three maintained light distributions share one UI, with repeatable parity/resource checks and a clear update path.

## 9. Definition of done

- Web, Windows and Android pass the feature checklist against the same UI revision.
- Native packages contain the shared web client and a minimal shell; speech/AI/OpenCode remain remote.
- Release-build measurements meet agreed RAM/CPU/package/startup budgets on the named devices, including WebView processes and repeated-use checks.
- Backgrounding releases audio and stops active client work; returning restores server state without duplicate messages or speech.
- Existing full desktop and Home-managed embedding still work independently.
- Installation, HTTPS/DNS requirements, foreground-only Android behavior, app/server compatibility and updates are documented.

The first implementation task is **L0, followed immediately by the L1 Windows-and-Android feasibility prototype**. This resolves the two largest uncertainties—real resource cost and Android voice compatibility—before investing in packaging polish.
