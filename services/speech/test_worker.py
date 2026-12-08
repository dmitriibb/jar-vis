import asyncio
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import app
from fastapi import HTTPException


class WorkerTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = patch.object(app, "ROOT", Path(self.temp.name))
        self.root.start()
        app.engine = app.Engine()

    def tearDown(self):
        self.root.stop()
        self.temp.cleanup()

    async def test_independent_permissions_switch_unload_and_persistence(self):
        app.engine.models["stt"] = object()
        app.engine.loaded["stt"] = "vosk-en"
        await app.update("stt", app.Settings(enabled=True, model="vosk-ru"))
        self.assertIsNone(app.engine.loaded["stt"])
        self.assertTrue(app.engine.settings["tts"]["enabled"])
        await app.update("tts", app.Settings(enabled=False, model="piper-en"))
        restored = app.Engine()
        self.assertEqual(restored.settings["stt"]["model"], "vosk-ru")
        self.assertFalse(restored.settings["tts"]["enabled"])
        self.assertIsNone(restored.loaded["stt"])

    async def test_busy_engine_cannot_be_replaced_or_unloaded(self):
        app.engine.active["stt"] = True
        for call in (app.update("stt", app.Settings(enabled=False, model="vosk-en")),
                     app.manage("stt", "unload")):
            with self.assertRaises(HTTPException) as error:
                await call
            self.assertEqual(error.exception.status_code, 409)

    async def test_failed_load_is_recoverable_without_affecting_other_engine(self):
        with patch.object(app.engine, "load_sync", side_effect=ValueError("test")):
            await app.engine.load("stt")
        self.assertFalse(app.engine.loading["stt"])
        self.assertTrue(app.engine.failure["stt"])
        self.assertIsNone(app.engine.failure["tts"])
        with patch.object(app.engine, "load_sync", return_value=object()):
            await app.engine.load("stt")
        self.assertEqual(app.engine.loaded["stt"], "vosk-en")
        self.assertIsNone(app.engine.failure["stt"])
        self.assertTrue(app.Engine().settings["stt"]["resident"])
        await app.manage("stt", "unload")
        self.assertFalse(app.Engine().settings["stt"]["resident"])

    async def test_unknown_catalog_choices_rejected(self):
        with self.assertRaises(HTTPException):
            await app.update("stt", app.Settings(enabled=True, model="../../secret"))


class WakeStreamTests(unittest.TestCase):
    """The wake protocol with stand-ins for the models: "W" frames sound like the wake word,
    "F" frames end a sentence that Vosk reads as "play music"."""

    def setUp(self):
        import sys
        import types
        from fastapi.testclient import TestClient

        class Detector:
            def __init__(self, models): pass
            def reset(self): pass
            def push(self, audio): return 0.9 if audio[:1] == b"W" else 0.1

        class Recognizer:
            def __init__(self, model, rate): pass
            def AcceptWaveform(self, audio): return audio[:1] == b"F"
            def Result(self): return json.dumps({"text": "play music"})
            def PartialResult(self): return json.dumps({"partial": ""})
            def FinalResult(self): return json.dumps({"text": ""})

        self.temp = tempfile.TemporaryDirectory()
        self.patches = [patch.object(app, "ROOT", Path(self.temp.name)), patch.object(app, "KEY", "k" * 24),
                        patch.object(app.wake, "Detector", Detector), patch.object(app, "WAKE_PAUSE_S", 0),
                        patch.dict(sys.modules, {"vosk": types.SimpleNamespace(KaldiRecognizer=Recognizer)})]
        for each in self.patches:
            each.start()
        self.client = TestClient(app.app)
        self.client.__enter__()
        app.engine.wake = object()
        app.engine.models["stt"], app.engine.loaded["stt"] = object(), "vosk-en"

    def tearDown(self):
        self.client.__exit__(None, None, None)
        for each in reversed(self.patches):
            each.stop()
        self.temp.cleanup()

    def test_wake_word_then_one_command_then_waiting_again(self):
        with self.client.websocket_connect("/stream/wake", headers={"x-speech-key": "k" * 24}) as ws:
            self.assertEqual(ws.receive_json()["type"], "ready")
            self.assertEqual(app.engine.status()["wake"], {"loaded": True, "listening": 1})
            ws.send_bytes(b"\0" * 1280)
            ws.send_text("pause")
            ws.send_bytes(b"W" * 1280)          # ignored while Jarvis speaks
            ws.send_text("resume")
            ws.send_bytes(b"W" * 1280)
            self.assertEqual(ws.receive_json(), {"type": "wake"})
            self.assertTrue(app.engine.active["stt"])
            ws.send_bytes(b"F" * 1280)
            self.assertEqual(ws.receive_json(), {"type": "final", "text": "play music"})
            self.assertEqual(ws.receive_json(), {"type": "done", "text": "play music"})
            self.assertFalse(app.engine.active["stt"])
            app.engine.active["stt"] = True    # someone is holding the pet on another device
            ws.send_bytes(b"W" * 1280)
            self.assertEqual(ws.receive_json()["type"], "unavailable")
            app.engine.active["stt"] = False
            ws.send_bytes(b"W" * 1280)
            self.assertEqual(ws.receive_json(), {"type": "wake"})
        self.assertFalse(app.engine.active["stt"])   # a dropped stream releases recognition
        self.assertEqual(app.engine.wake_streams, 0)

    def test_stream_renews_and_rejects_bad_frames(self):
        with patch.object(app, "WAKE_RENEW_S", -1):
            with self.client.websocket_connect("/stream/wake", headers={"x-speech-key": "k" * 24}) as ws:
                ws.receive_json()
                ws.send_bytes(b"\0" * 1280)
                self.assertEqual(ws.receive_json(), {"type": "renew"})
        with self.client.websocket_connect("/stream/wake", headers={"x-speech-key": "k" * 24}) as ws:
            ws.receive_json()
            ws.send_bytes(b"\0" * 1281)
            self.assertEqual(ws.receive_json()["type"], "error")


class WakeFilesTests(unittest.TestCase):
    def test_digests_are_checked(self):
        with tempfile.TemporaryDirectory() as temp, patch.object(app, "ROOT", Path(temp)),                 patch.object(app, "download", return_value="0" * 64):
            with self.assertRaises(ValueError):
                app.wake_files()
            self.assertFalse((Path(temp) / "models" / "wake-hey-jarvis").exists())


if __name__ == "__main__":
    unittest.main()
