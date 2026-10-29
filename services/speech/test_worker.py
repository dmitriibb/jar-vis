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


if __name__ == "__main__":
    unittest.main()
