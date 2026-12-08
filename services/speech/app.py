"""Private, CPU-only speech worker. Jarvis authenticates all browser requests.

Adapters follow playground-tts-stt: stateful Vosk recognition; sentence Piper
synthesis. No recordings/transcripts are persisted. Models/settings are durable.
"""
import asyncio
import gc
import hashlib
import hmac
import json
import os
import re
import shutil
import tempfile
import time
import urllib.request
import zipfile
from contextlib import asynccontextmanager
from pathlib import Path

from fastapi import FastAPI, HTTPException, Request, WebSocket, WebSocketDisconnect
from fastapi.responses import JSONResponse
from pydantic import BaseModel, ConfigDict

import wake

ROOT = Path(os.environ.get("SPEECH_DATA", "/data"))
KEY = os.environ.get("SPEECH_KEY", "")
CATALOG = {
    "stt": {
        "vosk-en": {"label": "Vosk small · English", "language": "en", "size_mb": 40,
                    "url": "https://alphacephei.com/vosk/models/vosk-model-small-en-us-0.15.zip"},
        "vosk-ru": {"label": "Vosk small · Russian", "language": "ru", "size_mb": 45,
                    "url": "https://alphacephei.com/vosk/models/vosk-model-small-ru-0.22.zip"},
    },
    "tts": {
        "piper-en": {"label": "Piper Lessac · English", "language": "en", "size_mb": 63,
                     "path": "en/en_US/lessac/medium/en_US-lessac-medium"},
        "piper-ru": {"label": "Piper Irina · Russian", "language": "ru", "size_mb": 63,
                     "path": "ru/ru_RU/irina/medium/ru_RU-irina-medium"},
    },
}
# Devices listening for "Hey Jarvis" at once. Each costs about 2% of one CPU core.
WAKE_STREAMS = 4
# A wake stream ends after this long while waiting (the proxies cap a WebSocket at two
# minutes) and the device opens the next one at once.
WAKE_RENEW_S = 90
WAKE_SCORE = 0.7       # openWakeWord's 0.5 let a synthetic "Hey Travis" through
WAKE_SILENCE_S = 6     # nothing said after the wake word: give up
WAKE_PAUSE_S = 1.0     # quiet after a sentence before it counts as the whole command
WAKE_COMMAND_S = 15    # longest command after the wake word
DEFAULT = {"stt": {"enabled": True, "model": "vosk-en", "resident": False},
           "tts": {"enabled": True, "model": "piper-en", "resident": False}}


def download(url, destination):
    """Fixed catalog only. TLS verification, bounded size; record downloaded digest."""
    digest = hashlib.sha256()
    total = 0
    with urllib.request.urlopen(url, timeout=120) as response, destination.open("wb") as out:
        while chunk := response.read(1024 * 1024):
            total += len(chunk)
            if total > 160 * 1024 * 1024:
                raise ValueError("Model exceeds download limit")
            digest.update(chunk)
            out.write(chunk)
    return digest.hexdigest()


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def wake_files():
    """The three fixed openWakeWord files, checked against pinned digests."""
    folder = ROOT / "models" / "wake-hey-jarvis"
    if all((folder / name).is_file() and sha256(folder / name) == digest for name, digest in wake.FILES.items()):
        return folder
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent) as temporary:
        for name, digest in wake.FILES.items():
            if download(wake.RELEASE + name, Path(temporary) / name) != digest:
                raise ValueError("Wake word model digest mismatch")
        if folder.exists():
            shutil.rmtree(folder)
        shutil.copytree(temporary, folder)
    return folder


def model_files(kind, model):
    folder = ROOT / "models" / model
    if (folder / "complete.json").is_file():
        return folder
    folder.parent.mkdir(parents=True, exist_ok=True)
    # A partial download can never be mistaken for a complete model.
    with tempfile.TemporaryDirectory(dir=folder.parent) as temporary:
        temp = Path(temporary)
        spec = CATALOG[kind][model]
        checksums = {}
        if kind == "stt":
            archive = temp / "model.zip"
            checksums["download.zip"] = download(spec["url"], archive)
            with zipfile.ZipFile(archive) as source:
                expanded = 0
                for member in source.infolist():
                    target = (temp / member.filename).resolve()
                    expanded += member.file_size
                    if not target.is_relative_to(temp.resolve()) or expanded > 300 * 1024 * 1024:
                        raise ValueError("Invalid model archive")
                source.extractall(temp)
            archive.unlink()
        else:
            base = "https://huggingface.co/rhasspy/piper-voices/resolve/v1.0.0/" + spec["path"]
            for suffix in (".onnx", ".onnx.json"):
                name = "voice" + suffix
                checksums[name] = download(base + suffix, temp / name)
        (temp / "complete.json").write_text(json.dumps(checksums))
        if folder.exists():
            shutil.rmtree(folder)
        shutil.copytree(temp, folder)
    return folder


class Settings(BaseModel):
    model_config = ConfigDict(extra="forbid")
    enabled: bool
    model: str


class Engine:
    def __init__(self):
        ROOT.mkdir(parents=True, exist_ok=True)
        self.settings = json.loads(json.dumps(DEFAULT))
        if (ROOT / "settings.json").exists():
            self.settings = json.loads((ROOT / "settings.json").read_text())
        self.models = {"stt": None, "tts": None}
        self.loaded = {"stt": None, "tts": None}
        self.active = {"stt": False, "tts": False}
        self.loading = {"stt": False, "tts": False}
        self.failure = {"stt": None, "tts": None}
        self.lock = asyncio.Lock()
        self.wake = None            # shared wake word models, loaded by the first wake stream
        self.wake_streams = 0
        self.wake_lock = asyncio.Lock()

    def status(self):
        return {"wake": {"loaded": self.wake is not None, "listening": self.wake_streams}, **{kind: {**self.settings[kind], "loaded": self.loaded[kind],
                       "busy": self.active[kind], "loading": self.loading[kind],
                       "error": self.failure[kind],
                       "models": [{"id": name, **{k: v for k, v in spec.items() if k in
                                  ("label", "language", "size_mb")}} for name, spec in CATALOG[kind].items()]}
                for kind in CATALOG}}

    def save(self):
        temporary = ROOT / "settings.new"
        temporary.write_text(json.dumps(self.settings))
        temporary.replace(ROOT / "settings.json")

    def unload(self, kind):
        self.models[kind] = None
        self.loaded[kind] = None
        gc.collect()

    def load_sync(self, kind, model):
        folder = model_files(kind, model)
        if kind == "stt":
            import vosk
            vosk.SetLogLevel(-1)
            return vosk.Model(str(next(p for p in folder.iterdir() if p.is_dir())))
        import onnxruntime as ort
        from piper import PiperVoice
        from piper.config import PiperConfig
        from piper.phonemize_espeak import ESPEAK_DATA_DIR
        options = ort.SessionOptions()
        options.intra_op_num_threads = 2
        options.inter_op_num_threads = 1
        session = ort.InferenceSession(str(folder / "voice.onnx"), sess_options=options,
                                      providers=["CPUExecutionProvider"])
        return PiperVoice(session=session,
                          config=PiperConfig.from_dict(json.loads((folder / "voice.onnx.json").read_text())),
                          espeak_data_dir=Path(ESPEAK_DATA_DIR))

    async def load(self, kind):
        async with self.lock:
            if self.active[kind] or self.loading[kind]:
                raise HTTPException(409, "Speech engine is busy; finish the current operation first.")
            if not self.settings[kind]["enabled"]:
                raise HTTPException(409, "Enable this speech engine first.")
            self.loading[kind] = True
            self.failure[kind] = None
            self.unload(kind)
            model = self.settings[kind]["model"]
        try:
            instance = await asyncio.to_thread(self.load_sync, kind, model)
            self.models[kind], self.loaded[kind] = instance, model
            self.settings[kind]["resident"] = True
            self.save()
        except Exception:
            self.failure[kind] = "Could not download/load model. Check disk space and retry Load."
        finally:
            self.loading[kind] = False


engine = None
tasks = set()


@asynccontextmanager
async def lifespan(app):
    global engine
    if len(KEY) < 24:
        raise RuntimeError("Configure a private SPEECH_KEY")
    engine = Engine()
    # Restore only models the user left loaded. Explicit Unload remains unloaded.
    for kind in CATALOG:
        if engine.settings[kind]["enabled"] and engine.settings[kind].get("resident"):
            task = asyncio.create_task(engine.load(kind))
            tasks.add(task)
            task.add_done_callback(tasks.discard)
    yield


app = FastAPI(lifespan=lifespan, docs_url=None, redoc_url=None, openapi_url=None)


@app.middleware("http")
async def authenticate(request: Request, call_next):
    if not KEY or not hmac.compare_digest(request.headers.get("x-speech-key", ""), KEY):
        return JSONResponse({"error": "Unauthorized"}, 401)
    try:
        return await call_next(request)
    except Exception:
        return JSONResponse({"error": "Speech worker failed."}, 500)


@app.get("/settings")
async def settings():
    return engine.status()


@app.put("/settings/{kind}")
async def update(kind: str, value: Settings):
    if kind not in CATALOG or value.model not in CATALOG[kind]:
        raise HTTPException(400, "Unknown speech model")
    async with engine.lock:
        if engine.active[kind] or engine.loading[kind]:
            raise HTTPException(409, "Finish speech or model loading before changing settings.")
        keep_loaded = bool(value.enabled and value.model == engine.loaded[kind])
        if not keep_loaded:
            engine.unload(kind)
        engine.settings[kind] = {**value.model_dump(), "resident": keep_loaded}
        engine.failure[kind] = None
        engine.save()
    return engine.status()


@app.post("/models/{kind}/{action}")
async def manage(kind: str, action: str):
    if kind not in CATALOG or action not in ("load", "unload"):
        raise HTTPException(404, "Unknown operation")
    if action == "load":
        # Return immediately; the UI polls only while this explicit operation runs.
        if engine.active[kind] or engine.loading[kind]:
            raise HTTPException(409, "Speech engine is busy")
        if not engine.settings[kind]["enabled"]:
            raise HTTPException(409, "Enable this speech engine first.")
        if engine.loaded[kind]:
            return engine.status()
        task = asyncio.create_task(engine.load(kind))
        tasks.add(task)
        task.add_done_callback(tasks.discard)
        await asyncio.sleep(0)
    else:
        async with engine.lock:
            if engine.active[kind] or engine.loading[kind]:
                raise HTTPException(409, "Speech engine is busy")
            engine.unload(kind)
            engine.settings[kind]["resident"] = False
            engine.save()
    return engine.status()


@app.websocket("/stream/{kind}")
async def stream(ws: WebSocket, kind: str):
    if not KEY or not hmac.compare_digest(ws.headers.get("x-speech-key", ""), KEY) or (kind not in CATALOG and kind != "wake"):
        await ws.close(code=1008)
        return
    await ws.accept()
    if kind == "wake":
        await wake_stream(ws)
        return
    claimed = False
    try:
        async with engine.lock:
            if (not engine.settings[kind]["enabled"] or engine.loaded[kind] is None
                    or engine.loading[kind] or engine.active[kind]):
                await ws.send_json({"type": "error", "error": "Speech is disabled, unloaded or busy. Check Speech settings."})
                return
            engine.active[kind] = True
            claimed = True
        if kind == "stt":
            await recognize(ws)
        else:
            await synthesize(ws)
    except (WebSocketDisconnect, asyncio.TimeoutError):
        pass
    except Exception:
        try:
            await ws.send_json({"type": "error", "error": "Speech operation failed. Try again."})
        except Exception:
            pass
    finally:
        if claimed:
            engine.active[kind] = False
        try:
            await ws.close()
        except Exception:
            pass


async def recognize(ws):
    import vosk
    recognizer = vosk.KaldiRecognizer(engine.models["stt"], 16000)
    await ws.send_json({"type": "ready", "sample_rate": 16000})
    total = 0
    previous = ""
    started = time.monotonic()
    while time.monotonic() - started < 90:
        message = await asyncio.wait_for(ws.receive(), timeout=15)
        if message["type"] == "websocket.disconnect":
            return
        if message.get("bytes") is not None:
            audio = message["bytes"]
            total += len(audio)
            if len(audio) > 16384 or len(audio) % 2 or total > 16000 * 2 * 60:
                raise ValueError("Audio limit")
            final = await asyncio.to_thread(recognizer.AcceptWaveform, audio)
            if final:
                result = json.loads(recognizer.Result())
                await ws.send_json({"type": "final", "text": result.get("text", "")})
                previous = ""
            else:
                partial = json.loads(recognizer.PartialResult()).get("partial", "")
                if partial != previous:
                    await ws.send_json({"type": "partial", "text": partial})
                    previous = partial
        elif message.get("text") == "end":
            await ws.send_json({"type": "final", "text": json.loads(recognizer.FinalResult()).get("text", "")})
            await ws.send_json({"type": "done"})
            return
        else:
            raise ValueError("Invalid audio frame")


async def synthesize(ws):
    import numpy as np
    text = await asyncio.wait_for(ws.receive_text(), timeout=10)
    request = json.loads(text)
    text = request.get("text")
    if not isinstance(text, str) or not text.strip() or len(text) > 4000:
        raise ValueError("Invalid speech text")
    voice = engine.models["tts"]
    await ws.send_json({"type": "audio", "sample_rate": voice.config.sample_rate})
    # Bound sentence size even for unpunctuated model output. Audio is never stored.
    parts = re.split(r"(?<=[.!?…])\s+|\n+", text)
    for part in parts:
        for start in range(0, len(part), 240):
            segment = part[start:start + 240]
            if not segment.strip():
                continue
            def generate():
                return b"".join(np.clip(chunk.audio_float_array * 32767, -32768, 32767)
                                .astype("<i2").tobytes() for chunk in voice.synthesize(segment))
            audio = await asyncio.to_thread(generate)
            for offset in range(0, len(audio), 16384):
                await ws.send_bytes(audio[offset:offset + 16384])
    await ws.send_json({"type": "done"})


async def claim_stt():
    async with engine.lock:
        if (not engine.settings["stt"]["enabled"] or engine.loaded["stt"] is None
                or engine.loading["stt"] or engine.active["stt"]):
            return False
        engine.active["stt"] = True
        return True


async def wake_stream(ws):
    """Wait for "Hey Jarvis", then recognize one command on the same stream, and wait again.

    The device streams 16 kHz PCM all the time. Text "pause" makes the worker ignore it
    (Jarvis is speaking or the pet is held) until "resume". Nothing is stored.
    """
    if engine.wake_streams >= WAKE_STREAMS:
        await ws.send_json({"type": "error", "error": "Too many devices are listening for Hey Jarvis."})
        await ws.close()
        return
    engine.wake_streams += 1
    claimed = False
    try:
        async with engine.wake_lock:
            if engine.wake is None:
                try:
                    engine.wake = await asyncio.to_thread(lambda: wake.WakeModels(wake_files()))
                except Exception:
                    await ws.send_json({"type": "error", "error": "Could not download/load the Hey Jarvis model. Check internet access and retry."})
                    return
        detector = wake.Detector(engine.wake)
        await ws.send_json({"type": "ready", "sample_rate": 16000})
        opened = time.monotonic()
        paused = False
        recognizer = None
        while True:
            message = await asyncio.wait_for(ws.receive(), timeout=15)
            if message["type"] == "websocket.disconnect":
                return
            now = time.monotonic()
            if message.get("text") in ("pause", "resume"):
                paused = message["text"] == "pause"
                if not paused:
                    detector.reset()
                continue
            audio = message.get("bytes")
            if audio is None or len(audio) > 16384 or len(audio) % 2:
                raise ValueError("Invalid audio frame")
            if recognizer is None:
                if now - opened > WAKE_RENEW_S:
                    await ws.send_json({"type": "renew"})
                    return
                if paused or await asyncio.to_thread(detector.push, audio) < WAKE_SCORE:
                    continue
                detector.reset()
                claimed = await claim_stt()
                if not claimed:
                    await ws.send_json({"type": "unavailable", "error": "Speech recognition is busy or unloaded. Check Speech settings."})
                    continue
                import vosk
                recognizer = vosk.KaldiRecognizer(engine.models["stt"], 16000)
                heard, partial, woke, quiet_until = [], "", now, None
                await ws.send_json({"type": "wake"})
                continue
            if await asyncio.to_thread(recognizer.AcceptWaveform, audio):
                text = json.loads(recognizer.Result()).get("text", "")
                partial = ""
                if text:
                    heard.append(text)
                    quiet_until = now + WAKE_PAUSE_S
                    await ws.send_json({"type": "final", "text": text})
            else:
                current = json.loads(recognizer.PartialResult()).get("partial", "")
                if current != partial:
                    partial = current
                    await ws.send_json({"type": "partial", "text": partial})
                if partial:
                    quiet_until = None  # still talking
            if ((quiet_until is not None and now >= quiet_until)
                    or (not heard and not partial and now - woke > WAKE_SILENCE_S)
                    or now - woke > WAKE_COMMAND_S):
                if partial:
                    heard.append(json.loads(recognizer.FinalResult()).get("text", ""))
                recognizer = None
                engine.active["stt"] = claimed = False
                detector.reset()
                await ws.send_json({"type": "done", "text": " ".join(t for t in heard if t).strip()})
    except (WebSocketDisconnect, asyncio.TimeoutError):
        pass
    except Exception:
        try:
            await ws.send_json({"type": "error", "error": "Hey Jarvis listening failed. It reconnects by itself."})
        except Exception:
            pass
    finally:
        engine.wake_streams -= 1
        if claimed:
            engine.active["stt"] = False
        try:
            await ws.close()
        except Exception:
            pass
