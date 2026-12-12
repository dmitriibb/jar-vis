//! Text to speech. One worker thread owns the engine and the audio output,
//! because neither is `Send` on every platform.

pub mod sanitize;
#[cfg(feature = "tts-sherpa")]
pub mod sherpa;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result};
use parking_lot::Mutex;
use rodio::buffer::SamplesBuffer;
use rodio::{OutputStream, Sink};

#[derive(Debug, Clone, PartialEq)]
pub struct VoiceSpec {
    /// Catalog id, e.g. `piper-en_US-lessac-medium`.
    pub id: String,
    /// Folder holding the model, `tokens.txt` and `espeak-ng-data/`.
    pub dir: PathBuf,
    /// `piper` or `kokoro`.
    pub engine: String,
}

pub trait TtsEngine: Send {
    fn load(&mut self, voice: &VoiceSpec) -> Result<()>;
    fn is_loaded(&self) -> bool;
    fn unload(&mut self);
    /// Returns mono samples and their sample rate.
    fn synthesize(&mut self, text: &str, speed: f32) -> Result<(Vec<f32>, u32)>;
}

#[cfg(not(feature = "tts-sherpa"))]
struct NoTts;

#[cfg(not(feature = "tts-sherpa"))]
impl TtsEngine for NoTts {
    fn load(&mut self, _: &VoiceSpec) -> Result<()> {
        anyhow::bail!("this build has no text-to-speech engine (feature `tts-sherpa` is off)")
    }
    fn is_loaded(&self) -> bool {
        false
    }
    fn unload(&mut self) {}
    fn synthesize(&mut self, _: &str, _: f32) -> Result<(Vec<f32>, u32)> {
        anyhow::bail!("this build has no text-to-speech engine (feature `tts-sherpa` is off)")
    }
}

fn new_engine() -> Box<dyn TtsEngine> {
    #[cfg(feature = "tts-sherpa")]
    {
        Box::new(sherpa::SherpaEngine::default())
    }
    #[cfg(not(feature = "tts-sherpa"))]
    {
        Box::new(NoTts)
    }
}

enum Cmd {
    /// One utterance: sentences arrive on `sentences` until its sender is dropped.
    Speak { voice: VoiceSpec, speed: f32, generation: u64, sentences: mpsc::Receiver<String> },
    /// Load the voice ahead of time, so the first sentence does not wait for it.
    Preload(VoiceSpec),
    Unload,
}

/// An utterance being spoken while its text still arrives. Each `say` is
/// synthesized as soon as the previous one is, and plays after it. Dropping the
/// stream ends the utterance once everything said has played.
pub struct SpeechStream {
    pub generation: u64,
    tx: mpsc::Sender<String>,
}

impl SpeechStream {
    pub fn say(&self, sentence: &str) {
        let _ = self.tx.send(sentence.to_string());
    }
}

/// How one utterance ended.
#[derive(Debug)]
pub enum SpeechEnd {
    Finished,
    /// Stopped by `stop()` or replaced by a newer utterance.
    Cancelled,
    Failed(String),
}

struct Shared {
    /// Bumped by every `speak` and `stop`. Work for an older value is abandoned.
    generation: AtomicU64,
    sink: Mutex<Option<Arc<Sink>>>,
    loaded: AtomicBool,
    last_used: Mutex<Instant>,
}

#[derive(Clone)]
pub struct TtsHandle {
    tx: mpsc::Sender<Cmd>,
    shared: Arc<Shared>,
}

impl TtsHandle {
    /// Start the worker. `on_end` is called once per `speak` with its generation.
    pub fn spawn(on_end: impl Fn(u64, SpeechEnd) + Send + 'static) -> Result<TtsHandle> {
        let (tx, rx) = mpsc::channel::<Cmd>();
        let shared = Arc::new(Shared {
            generation: AtomicU64::new(0),
            sink: Mutex::new(None),
            loaded: AtomicBool::new(false),
            last_used: Mutex::new(Instant::now()),
        });
        let worker_shared = shared.clone();
        std::thread::Builder::new()
            .name("jarvis-tts".into())
            .spawn(move || worker(rx, worker_shared, on_end))
            .context("start TTS thread")?;
        Ok(TtsHandle { tx, shared })
    }

    /// Speak `text`, replacing whatever is playing. Returns the utterance's generation.
    pub fn speak(&self, text: &str, voice: VoiceSpec, speed: f32) -> u64 {
        let stream = self.begin(voice, speed);
        let mut sentences = sanitize::sentences(text);
        if sentences.is_empty() {
            sentences.push(text.to_string());
        }
        for sentence in &sentences {
            stream.say(sentence);
        }
        stream.generation
    }

    /// Start an utterance whose sentences are added later, replacing whatever is playing.
    pub fn begin(&self, voice: VoiceSpec, speed: f32) -> SpeechStream {
        let generation = self.interrupt();
        let (tx, sentences) = mpsc::channel();
        let _ = self.tx.send(Cmd::Speak { voice, speed, generation, sentences });
        SpeechStream { generation, tx }
    }

    /// Stop playback at once and drop queued speech (barge-in).
    pub fn stop(&self) {
        self.interrupt();
    }

    fn interrupt(&self) -> u64 {
        let generation = self.shared.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if let Some(sink) = self.shared.sink.lock().take() {
            sink.stop();
        }
        generation
    }

    /// Load `voice` in the background if it is not loaded yet.
    pub fn preload(&self, voice: VoiceSpec) {
        let _ = self.tx.send(Cmd::Preload(voice));
    }

    /// Stop speaking and free the model (used by mute).
    pub fn unload(&self) {
        self.stop();
        let _ = self.tx.send(Cmd::Unload);
    }

    pub fn is_loaded(&self) -> bool {
        self.shared.loaded.load(Ordering::SeqCst)
    }

    /// Unload when the voice has not been used for `minutes` (0 = never).
    pub fn unload_if_idle(&self, minutes: u32) {
        if minutes == 0 || !self.is_loaded() {
            return;
        }
        if self.shared.last_used.lock().elapsed().as_secs() >= minutes as u64 * 60 {
            let _ = self.tx.send(Cmd::Unload);
        }
    }
}

fn worker(rx: mpsc::Receiver<Cmd>, shared: Arc<Shared>, on_end: impl Fn(u64, SpeechEnd)) {
    let mut engine = new_engine();
    let mut loaded_voice: Option<VoiceSpec> = None;
    let current = |generation: u64| shared.generation.load(Ordering::SeqCst) == generation;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            Cmd::Unload => {
                if engine.is_loaded() {
                    engine.unload();
                    tracing::info!("unloaded the TTS voice");
                }
                loaded_voice = None;
                shared.loaded.store(false, Ordering::SeqCst);
            }
            Cmd::Preload(voice) => {
                if let Err(e) = ensure_loaded(engine.as_mut(), &mut loaded_voice, &shared, &voice) {
                    tracing::warn!("could not preload the voice: {e:#}");
                }
                *shared.last_used.lock() = Instant::now();
            }
            Cmd::Speak { voice, speed, generation, sentences } => {
                if !current(generation) {
                    on_end(generation, SpeechEnd::Cancelled);
                    continue;
                }
                if let Err(e) = ensure_loaded(engine.as_mut(), &mut loaded_voice, &shared, &voice) {
                    on_end(generation, SpeechEnd::Failed(format!("{e:#}")));
                    continue;
                }
                let end = play(engine.as_mut(), &shared, &sentences, speed, generation);
                *shared.last_used.lock() = Instant::now();
                on_end(generation, end);
            }
        }
    }
}

fn ensure_loaded(
    engine: &mut dyn TtsEngine,
    loaded_voice: &mut Option<VoiceSpec>,
    shared: &Shared,
    voice: &VoiceSpec,
) -> Result<()> {
    if loaded_voice.as_ref() == Some(voice) && engine.is_loaded() {
        return Ok(());
    }
    let started = Instant::now();
    if let Err(e) = engine.load(voice) {
        *loaded_voice = None;
        shared.loaded.store(false, Ordering::SeqCst);
        return Err(e);
    }
    tracing::info!("loaded TTS voice {} in {:?}", voice.id, started.elapsed());
    *loaded_voice = Some(voice.clone());
    shared.loaded.store(true, Ordering::SeqCst);
    Ok(())
}

/// Synthesize each sentence as it arrives and queue it behind the one playing,
/// so the next renders while the current plays.
fn play(
    engine: &mut dyn TtsEngine,
    shared: &Shared,
    sentences: &mpsc::Receiver<String>,
    speed: f32,
    generation: u64,
) -> SpeechEnd {
    let current = || shared.generation.load(Ordering::SeqCst) == generation;
    let (_stream, handle) = match OutputStream::try_default() {
        Ok(pair) => pair,
        Err(e) => return SpeechEnd::Failed(format!("no audio output: {e}")),
    };
    let sink = match Sink::try_new(&handle) {
        Ok(sink) => Arc::new(sink),
        Err(e) => return SpeechEnd::Failed(format!("no audio output: {e}")),
    };
    *shared.sink.lock() = Some(sink.clone());
    // `stop()` may have run between the check in `worker` and publishing the sink.
    if !current() {
        return SpeechEnd::Cancelled;
    }

    let started = Instant::now();
    let mut first = true;
    loop {
        let sentence = match sentences.recv_timeout(std::time::Duration::from_millis(25)) {
            Ok(sentence) => sentence,
            // Waiting for the reply to continue; give up at once when interrupted.
            Err(mpsc::RecvTimeoutError::Timeout) if current() => continue,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                shared.sink.lock().take();
                return SpeechEnd::Cancelled;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        if !current() {
            return SpeechEnd::Cancelled;
        }
        let rendering = Instant::now();
        match engine.synthesize(&sentence, speed) {
            Ok((samples, rate)) if !samples.is_empty() => {
                let seconds = samples.len() as f32 / rate as f32;
                let took = rendering.elapsed().as_secs_f32();
                if first {
                    tracing::debug!("first audio {:?} after the utterance began", started.elapsed());
                    first = false;
                }
                tracing::debug!("synthesized {seconds:.2} s of speech in {took:.2} s (real-time factor {:.2})", took / seconds.max(0.01));
                sink.append(SamplesBuffer::new(1, rate, samples))
            }
            Ok(_) => {}
            Err(e) => {
                sink.stop();
                return SpeechEnd::Failed(format!("{e:#}"));
            }
        }
    }
    sink.sleep_until_end();
    let end = if current() { SpeechEnd::Finished } else { SpeechEnd::Cancelled };
    shared.sink.lock().take();
    end
}
