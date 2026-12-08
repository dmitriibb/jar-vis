# Jarvis CPU speech

Private Python worker for the Node gateway. CPU-only Vosk STT and Piper TTS;
no cloud speech service, GPU, database, recordings or transcript files.
The existing `playground-tts-stt` adapters/protocol informed this implementation;
the playground itself remains unchanged and is not a production dependency.

## Use

In Jarvis Web, open Settings → Speech. STT and TTS have independent Enable,
model, Save, Load and Unload controls. English and Russian are separate models:
Vosk small EN 0.15 / RU 0.22, Piper Lessac / Irina medium.
Save a changed choice, then Load. First load downloads from the fixed official
catalog; subsequent loads use persistent files. A selected model can remain
unloaded. Disable releases it; Unload keeps its selection enabled but releases
the model. Models left loaded reload after a worker restart. One loaded model
per engine; unused language files stay on disk. Settings are shared by clients.

Hold the pet for 280 ms to start, release to finish and submit the final text.
The ring shows listening; partial text appears in the panel when open. Quick
clicks still open/minimize the panel. Recordings stop after 59 seconds. If Jarvis
is already working, the transcript remains in the composer for later sending.
Leaving the page, pointer cancellation, disconnect or session switching stops
capture. Browser microphone consent is required; release during permission
setup safely discards the late stream.

The speaker button mutes immediately and remembers the choice per browser/origin.
Mute affects output only. New completed replies speak their introduction (up to
50 words), not history or the long answer after its separator. Tap once to unlock
browser playback; Test voice works without an AI provider. Holding the pet stops
current playback before listening.

## Hey Jarvis

Settings → Speech → **Listen for “Hey Jarvis” on this device** is a per-browser switch
(`localStorage` `jarvis.speech.wake`), off by default: other devices are unaffected, and
no device can switch on another's microphone. While on, connected and visible, the page
streams the microphone (same 16 kHz frames) over `/speech/stream/wake`. The worker runs
openWakeWord's pretrained `hey_jarvis` model (`wake.py`: its mel → embedding → score
pipeline on the existing ONNX Runtime, scores identical to the openWakeWord package,
about 2% of one CPU core per listening device, at most four devices). A score of 0.7 or
more claims the STT engine and the same stream recognizes one command: it ends 1 s after
a sentence, 6 s after the wake word if nothing is said, or at 15 s. The page then submits
it like a released hold and waits for the wake word again.

The page sends `pause` while Jarvis talks or the pet is held, so Jarvis never wakes
itself. If STT is busy or unloaded the worker answers `unavailable` and keeps waiting.
Proxies cap a WebSocket at two minutes, so an idle wake stream ends after 90 s with
`renew` and the page reconnects at once; other drops reconnect with backoff. The pet
shows a green dot while waiting for the wake word, amber when it needs a tap or is
reconnecting, its ring while hearing a command, and a short chime when woken. Embedding
pages receive `jarvis:audio` `{active}` while Jarvis listens or talks (Home lowers that
device's music). Audio is never stored; only the command text becomes a message.

The three model files (about 3.7 MB) download once from the openWakeWord v0.5.1 release
into `DATA_ROOT/speech/models/wake-hey-jarvis` and are checked against pinned SHA-256
digests. openWakeWord's code is Apache-2.0; its pretrained models are CC BY-NC-SA 4.0
(non-commercial use).

## Transport and resource bounds

- Browser AudioWorklet resamples microphone PCM to mono 16 kHz signed little-endian
  16-bit frames (40 ms each). Vosk returns partials/finals over a real WebSocket.
- Piper sends raw PCM with sample-rate metadata, generated sentence by sentence;
  this is segment streaming, not sample-by-sample model inference. Web Audio
  schedules chunks for playback and can cancel them immediately.
- `GET /api/speech`, `PUT /api/speech/{stt|tts}` and
  `POST /api/speech/{stt|tts}/{load|unload}` use normal gateway authentication.
- `POST /api/speech/ticket` returns a single-use 15-second WebSocket ticket. The
  browser never puts its long-lived secret in a WebSocket URL. Web → gateway →
  worker upgrades preserve backpressure and close together. Home also checks
  WebSocket Origin before supplying its integration credential.
- The worker has no published port; only authenticated private gateway requests
  can manage engines or open streams. The gateway injects the private worker key.
- One STT and one TTS stream at a time (a woken wake stream counts as the STT stream); busy engines reject unload/switch until
  finished. One active ONNX session uses two threads. Compose caps this worker
  at 2 CPU units / 1200 MiB. Audio/time/message/queue bounds limit runaway clients.
- Download URLs are fixed; zip extraction is path/size checked, incomplete
  downloads are discarded, and SHA-256 digests are recorded. HTTPS authenticates
  sources; these digests are not independently pinned upstream signatures.

All state lives under `DATA_ROOT/speech`: settings, model files/digests and the
synthetic smoke WAVs. Snapshots include it. Explicitly unloaded models remain
unloaded after restart. There is no automatic retry of a failed load; retry Load.
`requirements.lock` pins the tested Linux dependencies. Piper engine is GPL-3.0;
check each voice's upstream model card when redistributing voices.

## Validation, 2026-10-19

Unit/contract checks cover model isolation, persistence, unloading, busy refusal,
failed-load recovery, ticket authentication/reuse, proxy upgrades, resampling,
late microphone permission, release/final submission and immediate mute.

Real CPU tests passed for both languages through Web and the LAN HTTPS/Home
proxy. Synthetic Piper samples (3.1 / 4.3 seconds) produced first audio in about
0.1–0.2 seconds. Vosk emitted partials and nonempty finals; English mistook
“note” for “know”. These are integration/latency checks, not a natural microphone
accuracy benchmark. Idle English engines used about 313 MiB in the initial
measurement. No cloud request was made. Tablet/finger/microphone and complete
AI-response checks remain user acceptance steps.

Run `python -m unittest test_worker` inside the speech image. For real-model
checks, copy `deploy/speech-smoke.py` into the running worker and run it there.
It changes speech model selections temporarily, creates only synthetic WAVs,
and leaves both English models enabled/loaded. Never run during household use.

For microphone HTTPS and certificate setup, see [LAN deployment](../../deploy/README.md#https-and-clients).
