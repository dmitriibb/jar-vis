""""Hey Jarvis" detection for a continuous microphone stream.

The openWakeWord pipeline (https://github.com/dscripka/openWakeWord) on ONNX Runtime,
without the package and its training dependencies: every 80 ms of 16 kHz audio becomes
mel-spectrogram frames, the last 76 frames one speech embedding, and the last 16
embeddings one score for the wake word. Streams share the models; each has a Detector.
"""
import numpy as np

CHUNK = 1280                # 80 ms of 16 kHz audio: one score
CONTEXT = 480               # earlier samples the mel model needs to fill its window
MEL_FRAMES, EMBEDDINGS = 76, 16
THRESHOLD = 0.5
WARMUP = 5                  # scores ignored after a reset, as openWakeWord does

FILES = {
    "melspectrogram.onnx": "ba2b0e0f8b7b875369a2c89cb13360ff53bac436f2895cced9f479fa65eb176f",
    "embedding_model.onnx": "70d164290c1d095d1d4ee149bc5e00543250a7316b59f31d056cff7bd3075c1f",
    "hey_jarvis_v0.1.onnx": "94a13cfe60075b132f6a472e7e462e8123ee70861bc3fb58434a73712ee0d2cb",
}
RELEASE = "https://github.com/dscripka/openWakeWord/releases/download/v0.5.1/"


class WakeModels:
    def __init__(self, folder):
        import onnxruntime as ort
        options = ort.SessionOptions()
        options.intra_op_num_threads = 1
        options.inter_op_num_threads = 1

        def session(name):
            return ort.InferenceSession(str(folder / name), sess_options=options,
                                        providers=["CPUExecutionProvider"])
        self.mel = session("melspectrogram.onnx")
        self.embed = session("embedding_model.onnx")
        self.word = session("hey_jarvis_v0.1.onnx")
        noise = np.random.default_rng(0).integers(-1000, 1000, 16000 * 4).astype(np.int16)
        spec = self.melspectrogram(noise)
        windows = [spec[i:i + MEL_FRAMES] for i in range(0, len(spec) - MEL_FRAMES + 1, 8)]
        # Neutral history for a fresh detector: embeddings of quiet noise.
        self.initial = np.stack([self.embedding(w) for w in windows])[-EMBEDDINGS:]

    def melspectrogram(self, samples):
        x = samples.astype(np.float32)[None, :]
        spec = np.squeeze(self.mel.run(None, {self.mel.get_inputs()[0].name: x})[0])
        return spec / 10 + 2

    def embedding(self, window):
        x = window.astype(np.float32)[None, :, :, None]
        return np.squeeze(self.embed.run(None, {self.embed.get_inputs()[0].name: x})[0])

    def score(self, features):
        x = features.astype(np.float32)[None, :, :]
        return float(np.squeeze(self.word.run(None, {self.word.get_inputs()[0].name: x})[0]))


class Detector:
    def __init__(self, models):
        self.models = models
        self.reset()

    def reset(self):
        self.pending = np.empty(0, np.int16)
        self.raw = np.empty(0, np.int16)
        self.mel = np.ones((MEL_FRAMES, 32), np.float32)
        self.features = self.models.initial.copy()
        self.scored = 0

    def push(self, audio):
        """Add 16-bit little-endian PCM; return the highest new score (0 if none yet)."""
        self.pending = np.concatenate((self.pending, np.frombuffer(audio, "<i2")))
        best = 0.0
        while len(self.pending) >= CHUNK:
            chunk, self.pending = self.pending[:CHUNK], self.pending[CHUNK:]
            self.raw = np.concatenate((self.raw, chunk))[-(CHUNK + CONTEXT):]
            self.mel = np.vstack((self.mel, self.models.melspectrogram(self.raw)))[-MEL_FRAMES:]
            self.features = np.vstack((self.features, self.models.embedding(self.mel)))[-EMBEDDINGS:]
            self.scored += 1
            if self.scored > WARMUP:
                best = max(best, self.models.score(self.features))
        return best
