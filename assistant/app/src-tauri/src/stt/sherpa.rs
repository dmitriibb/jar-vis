//! Speech to text through sherpa-onnx: offline Parakeet (NeMo TDT transducer)
//! and Moonshine models, and streaming Zipformer transducers, which decode while
//! the user is still speaking. sherpa-rs has no wrapper for the streaming
//! recognizer, so it is bound here through `sherpa_rs_sys`.

use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use sherpa_rs::moonshine::{MoonshineConfig, MoonshineRecognizer};
use sherpa_rs::sherpa_rs_sys as sys;
use sherpa_rs::transducer::{TransducerConfig, TransducerRecognizer};

use crate::audio::STT_SAMPLE_RATE;

/// Which kind of sherpa-onnx model a folder holds (the catalog's `engine`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// NVIDIA Parakeet TDT, decoded once the recording ends.
    Parakeet,
    /// Moonshine, decoded once the recording ends.
    Moonshine,
    /// A streaming Zipformer transducer: text while the user speaks.
    Streaming,
}

impl Kind {
    pub fn from_engine(engine: &str) -> Option<Kind> {
        match engine {
            "parakeet" => Some(Kind::Parakeet),
            "moonshine" => Some(Kind::Moonshine),
            "zipformer-streaming" => Some(Kind::Streaming),
            _ => None,
        }
    }
}

fn threads() -> i32 {
    let logical = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    (logical / 2).clamp(1, 4) as i32
}

/// The `.onnx` file in `dir` whose name starts with `prefix`, preferring int8.
fn model_file(dir: &Path, prefix: &str) -> Result<String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("cannot read {}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with(prefix) && name.ends_with(".onnx")
        })
        .collect();
    found.sort_by_key(|p| !p.to_string_lossy().contains("int8"));
    let path = found.into_iter().next().ok_or_else(|| anyhow!("no {prefix}*.onnx in {}", dir.display()))?;
    Ok(path.to_string_lossy().into_owned())
}

fn tokens(dir: &Path) -> Result<String> {
    let path = dir.join("tokens.txt");
    if !path.is_file() {
        bail!("tokens.txt is missing in {}", dir.display());
    }
    Ok(path.to_string_lossy().into_owned())
}

// ---- offline -------------------------------------------------------------------

pub enum Offline {
    Parakeet(TransducerRecognizer),
    Moonshine(MoonshineRecognizer),
}

// The recognizers are plain handles into sherpa-onnx, used from one thread at a time.
unsafe impl Send for Offline {}

impl Offline {
    pub fn load(dir: &Path, kind: Kind) -> Result<Offline> {
        Ok(match kind {
            Kind::Parakeet => Offline::Parakeet(
                TransducerRecognizer::new(TransducerConfig {
                    encoder: model_file(dir, "encoder")?,
                    decoder: model_file(dir, "decoder")?,
                    joiner: model_file(dir, "joiner")?,
                    tokens: tokens(dir)?,
                    model_type: "nemo_transducer".into(),
                    num_threads: threads(),
                    sample_rate: STT_SAMPLE_RATE as i32,
                    feature_dim: 80,
                    decoding_method: "greedy_search".into(),
                    provider: Some("cpu".into()),
                    ..Default::default()
                })
                .map_err(|e| anyhow!("cannot load the Parakeet model: {e}"))?,
            ),
            Kind::Moonshine => Offline::Moonshine(
                MoonshineRecognizer::new(MoonshineConfig {
                    preprocessor: model_file(dir, "preprocess")?,
                    encoder: model_file(dir, "encode")?,
                    uncached_decoder: model_file(dir, "uncached_decode")?,
                    cached_decoder: model_file(dir, "cached_decode")?,
                    tokens: tokens(dir)?,
                    provider: Some("cpu".into()),
                    num_threads: Some(threads()),
                    debug: false,
                })
                .map_err(|e| anyhow!("cannot load the Moonshine model: {e}"))?,
            ),
            Kind::Streaming => bail!("a streaming model is not an offline model"),
        })
    }

    pub fn transcribe(&mut self, pcm: &[f32]) -> String {
        match self {
            Offline::Parakeet(r) => r.transcribe(STT_SAMPLE_RATE, pcm),
            Offline::Moonshine(r) => r.transcribe(STT_SAMPLE_RATE, pcm).text,
        }
        .trim()
        .to_string()
    }
}

/// Parakeet or Moonshine behind the app's `SttEngine`: the folder's files say which.
#[derive(Default)]
pub struct SherpaEngine {
    model: Option<Offline>,
}

impl super::SttEngine for SherpaEngine {
    fn load(&mut self, model_path: &Path) -> Result<()> {
        let kind = if model_path.join("preprocess.onnx").is_file() { Kind::Moonshine } else { Kind::Parakeet };
        self.model = Some(Offline::load(model_path, kind)?);
        Ok(())
    }

    fn is_loaded(&self) -> bool {
        self.model.is_some()
    }

    fn unload(&mut self) {
        self.model = None;
    }

    /// The vocabulary is applied afterwards by `vocab::correct`; these models take no prompt.
    fn transcribe(&mut self, pcm_16k_mono: &[f32], _vocabulary: &str) -> Result<String> {
        let model = self.model.as_mut().ok_or_else(|| anyhow!("no speech model is loaded"))?;
        Ok(model.transcribe(pcm_16k_mono))
    }
}

// ---- streaming -----------------------------------------------------------------

/// A streaming Zipformer transducer recognizer.
pub struct Streaming {
    ptr: *const sys::SherpaOnnxOnlineRecognizer,
}

// sherpa-onnx recognizers may be used from any thread, one call at a time.
unsafe impl Send for Streaming {}

impl Drop for Streaming {
    fn drop(&mut self) {
        unsafe { sys::SherpaOnnxDestroyOnlineRecognizer(self.ptr) }
    }
}

impl Streaming {
    /// `hotwords`: use modified beam search, which hotwords need. Greedy search
    /// otherwise; NeMo streaming models support only greedy search.
    pub fn load(dir: &Path, hotwords: bool) -> Result<Streaming> {
        let c = |s: &str| CString::new(s).map_err(|_| anyhow!("path contains a NUL byte"));
        let encoder = c(&model_file(dir, "encoder")?)?;
        let decoder = c(&model_file(dir, "decoder")?)?;
        let joiner = c(&model_file(dir, "joiner")?)?;
        let tokens = c(&tokens(dir)?)?;
        let provider = c("cpu")?;
        let method = c(if hotwords { "modified_beam_search" } else { "greedy_search" })?;
        let empty = c("")?;
        // Zeroed, then the fields we use: the C API treats zero/NULL as "unset".
        let mut config: sys::SherpaOnnxOnlineRecognizerConfig = unsafe { std::mem::zeroed() };
        config.feat_config.sample_rate = STT_SAMPLE_RATE as i32;
        config.feat_config.feature_dim = 80;
        config.model_config.transducer.encoder = encoder.as_ptr();
        config.model_config.transducer.decoder = decoder.as_ptr();
        config.model_config.transducer.joiner = joiner.as_ptr();
        config.model_config.tokens = tokens.as_ptr();
        config.model_config.num_threads = threads();
        config.model_config.provider = provider.as_ptr();
        config.model_config.model_type = empty.as_ptr();
        config.model_config.modeling_unit = empty.as_ptr();
        config.model_config.bpe_vocab = empty.as_ptr();
        config.decoding_method = method.as_ptr();
        config.max_active_paths = 4;
        config.hotwords_file = empty.as_ptr();
        config.hotwords_score = 1.5;
        config.rule_fsts = empty.as_ptr();
        config.rule_fars = empty.as_ptr();
        let ptr = unsafe { sys::SherpaOnnxCreateOnlineRecognizer(&config) };
        if ptr.is_null() {
            bail!("cannot load the streaming model in {}", dir.display());
        }
        Ok(Streaming { ptr })
    }

    /// A new utterance. `hotwords`: one phrase per line, upper-case for BPE models.
    pub fn start(&self, hotwords: &str) -> Utterance<'_> {
        let ptr = match CString::new(hotwords.trim()) {
            Ok(h) if !hotwords.trim().is_empty() => unsafe {
                sys::SherpaOnnxCreateOnlineStreamWithHotwords(self.ptr, h.as_ptr())
            },
            _ => unsafe { sys::SherpaOnnxCreateOnlineStream(self.ptr) },
        };
        Utterance { recognizer: self, ptr }
    }
}

/// One utterance being decoded as audio arrives.
pub struct Utterance<'a> {
    recognizer: &'a Streaming,
    ptr: *const sys::SherpaOnnxOnlineStream,
}

impl Drop for Utterance<'_> {
    fn drop(&mut self) {
        unsafe { sys::SherpaOnnxDestroyOnlineStream(self.ptr) }
    }
}

impl Utterance<'_> {
    /// Add 16 kHz mono audio and decode what is ready.
    pub fn accept(&mut self, pcm: &[f32]) {
        unsafe {
            sys::SherpaOnnxOnlineStreamAcceptWaveform(self.ptr, STT_SAMPLE_RATE as i32, pcm.as_ptr(), pcm.len() as i32);
        }
        self.decode();
    }

    fn decode(&mut self) {
        let r = self.recognizer.ptr;
        unsafe {
            while sys::SherpaOnnxIsOnlineStreamReady(r, self.ptr) == 1 {
                sys::SherpaOnnxDecodeOnlineStream(r, self.ptr);
            }
        }
    }

    /// The text so far.
    pub fn text(&self) -> String {
        unsafe {
            let result = sys::SherpaOnnxGetOnlineStreamResult(self.recognizer.ptr, self.ptr);
            if result.is_null() {
                return String::new();
            }
            let text = if (*result).text.is_null() {
                String::new()
            } else {
                CStr::from_ptr((*result).text).to_string_lossy().into_owned()
            };
            sys::SherpaOnnxDestroyOnlineRecognizerResult(result);
            text.trim().to_string()
        }
    }

    /// No more audio: decode the tail and return the final text.
    pub fn finish(&mut self) -> String {
        // Silence flushes the last frames through the model (0.66 s, as in sherpa-onnx's examples).
        self.accept(&vec![0.0; STT_SAMPLE_RATE as usize * 66 / 100]);
        unsafe { sys::SherpaOnnxOnlineStreamInputFinished(self.ptr) };
        self.decode();
        self.text()
    }
}

/// Streaming models output upper-case words without punctuation; make them
/// read like the other engines' output.
pub fn tidy(text: &str) -> String {
    let lower = text.trim().to_lowercase();
    let mut chars = lower.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn engines_and_tidy() {
        use super::Kind;
        assert_eq!(Kind::from_engine("parakeet"), Some(Kind::Parakeet));
        assert_eq!(Kind::from_engine("zipformer-streaming"), Some(Kind::Streaming));
        assert_eq!(Kind::from_engine("whisper"), None);
        assert_eq!(super::tidy(" WHO OWNS THE BILLING SERVICE "), "Who owns the billing service");
    }
}
