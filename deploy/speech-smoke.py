"""Run inside the speech container. Synthetic fixtures only; never invokes cloud AI.

docker cp deploy/speech-smoke.py jarvis-speech-1:/tmp/speech-smoke.py
docker compose ... exec -T speech python /tmp/speech-smoke.py
"""
import asyncio
import json
import os
import ssl
import time
import urllib.request
import wave
from pathlib import Path

import numpy as np
from websockets.asyncio.client import connect

KEY = os.environ["SPEECH_KEY"]
BASE = os.environ.get("SPEECH_SMOKE_BASE", "http://server:47832/api")
ORIGIN = os.environ["SPEECH_SMOKE_ORIGIN"]
CONTEXT = ssl.create_default_context(cafile=os.environ.get("SPEECH_SMOKE_CA"))


def api(path, method="GET", value=None):
    data = json.dumps(value).encode() if value is not None else None
    request = urllib.request.Request(BASE + path, data=data, method=method, headers={
        "Authorization": "Bearer " + KEY, "Origin": ORIGIN, "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=30, context=CONTEXT) as response:
        return json.load(response)


async def wait_loaded(kind):
    api(f"/speech/{kind}/load", "POST", {})
    for _ in range(180):
        result = api("/speech")[kind]
        if not result["loading"]:
            assert result["loaded"], result.get("error")
            return
        await asyncio.sleep(1)
    raise AssertionError("Load timed out")


async def socket(kind):
    ticket = api("/speech/ticket", "POST", {"kind": kind})["ticket"]
    # Cross the static Web proxy as a real browser does. No secret in URL.
    base = (BASE.replace("https://", "wss://") if BASE.startswith("https:")
            else "ws://web:47833/api")
    return await connect(f"{base}/speech/stream/{kind}?ticket={ticket}", origin=ORIGIN,
                         max_size=1024 * 1024, **({"ssl": CONTEXT} if base.startswith("wss:") else {}))


async def main():
    for language, text in [("en", "Hello Jarvis. Please add a note to buy milk tomorrow."),
                           ("ru", "Привет Джарвис. Пожалуйста добавь заметку купить молоко завтра.")]:
        for kind, model in [("stt", "vosk-" + language), ("tts", "piper-" + language)]:
            api("/speech/" + kind, "PUT", {"enabled": True, "model": model})
            await wait_loaded(kind)
        started = time.monotonic()
        ws = await socket("tts")
        audio = bytearray()
        first = None
        rate = None
        await ws.send(json.dumps({"text": text}))
        async with ws:
            async for message in ws:
                if isinstance(message, bytes):
                    first = first or time.monotonic()
                    audio.extend(message)
                else:
                    value = json.loads(message)
                    assert value["type"] != "error", value
                    if value["type"] == "audio":
                        rate = value["sample_rate"]
                    if value["type"] == "done":
                        break
        assert rate and len(audio) > rate, "No synthesized audio"
        # Keep only this synthetic fixture for repeatable browser capture tests.
        with wave.open(str(Path(os.environ.get("SPEECH_SMOKE_OUTPUT", "/data")) / f"smoke-{language}.wav"), "wb") as fixture:
            fixture.setnchannels(1); fixture.setsampwidth(2); fixture.setframerate(rate)
            fixture.writeframes(audio)
        seconds = len(audio) / 2 / rate
        print(f"{language} Piper: {seconds:.2f}s audio, first chunk {(first-started):.2f}s, total {(time.monotonic()-started):.2f}s")
        samples = np.frombuffer(audio, dtype="<i2")
        converted = np.interp(np.arange(0, len(samples), rate / 16000), np.arange(len(samples)), samples).astype("<i2").tobytes()
        ws = await socket("stt")
        finals, partials = [], []
        async with ws:
            assert json.loads(await ws.recv())["type"] == "ready"
            async def send():
                for offset in range(0, len(converted), 1280):
                    await ws.send(converted[offset:offset+1280])
                    await asyncio.sleep(0.005)
                await ws.send("end")
            task = asyncio.create_task(send())
            async for message in ws:
                value = json.loads(message)
                assert value["type"] != "error", value
                if value["type"] == "partial": partials.append(value["text"])
                if value["type"] == "final": finals.append(value["text"])
                if value["type"] == "done": break
            await task
        assert partials and any(finals), "No streaming transcript"
        print(f"{language} Vosk: {len(partials)} partials; final: {' '.join(finals)}")
        # Exercise memory release and independent toggles through public API.
        for kind in ("stt", "tts"):
            api(f"/speech/{kind}/unload", "POST", {})
            assert api("/speech")[kind]["loaded"] is None
    # Leave the household defaults ready in English, not the test language.
    for kind, model in [("stt", "vosk-en"), ("tts", "piper-en")]:
        api("/speech/" + kind, "PUT", {"enabled": True, "model": model})
        await wait_loaded(kind)
    print("Speech smoke passed; English models ready; no cloud request made.")


if __name__ == "__main__":
    asyncio.run(main())
