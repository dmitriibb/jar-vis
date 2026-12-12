//! Speech-to-text bake-off: word error rate and the delay from key release to
//! final text, on 30 work-style prompts spoken by the installed Piper voices
//! (and, optionally, your own recordings).
//!
//! ```text
//! JARVIS_MODELS_DIR=<data folder>/models \
//! STT_BENCH=whisper:base.en-q5_1,whisper:small.en-q5_1,parakeet:<dir>,moonshine:<dir>,streaming:<dir> \
//! cargo run --release --example stt_bench
//! ```
//!
//! - Whisper models are catalog ids; the others are folders under `models/stt`.
//! - `STT_BENCH_VOICES`: Piper voices that speak the prompts (default: every installed Piper voice).
//! - `STT_BENCH_RECORDINGS`: a folder of `01.wav` … `30.wav` (16-bit mono) of you reading the prompts.
//! - `STT_BENCH_HOTWORDS`: turns hotwords on for streaming models (the vocabulary plus these terms, comma-separated).
//! - `STT_BENCH_LONG`: for Parakeet and Moonshine, also decode six prompts as one long recording,
//!   whole and split at pauses the way the app does while the key is held.
//!   `STT_BENCH_NOISE` (for example 0.02) adds room noise to those recordings.
//!
//! Offline engines decode the whole clip after release, so their delay is the
//! decode time. Streaming engines get the audio in 100 ms chunks as if live;
//! their delay is the time to finish after the last chunk, and their real-time
//! factor shows whether decoding keeps up while the key is held.

use std::path::{Path, PathBuf};
use std::time::Instant;

use jar_vis_lib::audio::resample;
use jar_vis_lib::models::{ModelKind, ModelManager};
use jar_vis_lib::stt::segment;
use jar_vis_lib::stt::sherpa::{self, Kind};
use jar_vis_lib::stt::SttService;
use jar_vis_lib::tts::sherpa::SherpaEngine;
use jar_vis_lib::tts::TtsEngine;

const PROMPTS: [&str; 30] = [
    "Who owns the billing service?",
    "Check in Confluence who maintains the payments gateway.",
    "What team is responsible for the checkout API?",
    "Find the runbook for the Kafka consumer lag alert.",
    "Which repository deploys the order service to staging?",
    "Remember that team Atlas owns the invoice worker.",
    "What did we decide about the Postgres upgrade?",
    "Open the Grafana dashboard for the search cluster.",
    "Is the GitHub Actions pipeline for the mobile app green?",
    "Summarize the last three commits in the Jarvis repository.",
    "Who is on call for the identity platform this week?",
    "Search the code owners file for the notification service.",
    "How do I roll back the Terraform change in production?",
    "What Kubernetes namespace does the pricing engine run in?",
    "Note that the Redis cache needs a larger instance.",
    "List the open pull requests for the web frontend.",
    "Where is the feature flag for the new onboarding flow?",
    "Check whether the staging database was refreshed on Monday.",
    "What is the latency budget for the recommendations API?",
    "Forget what you know about the old reporting service.",
    "Start a new session and explain the build failure.",
    "Which team should I ask about the storage bucket policy?",
    "Compare the error rate before and after the last deploy.",
    "Find the Slack channel for the data platform team.",
    "Does the auth service use OpenID Connect?",
    "Who reviewed the migration script for the ledger database?",
    "What is the timeout for the webhook retries?",
    "Show me the Docker Compose file for the local stack.",
    "Explain the difference between the queue worker and the scheduler.",
    "Schedule a check of the payment service in one hour.",
];

const VOCABULARY: &str = "opencode, Jarvis, Confluence, Kafka, Grafana, Kubernetes, Terraform, Postgres, Redis";

fn normalize(text: &str) -> Vec<String> {
    let cleaned: String = text
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' })
        .collect();
    cleaned.split_whitespace().map(str::to_string).collect()
}

/// Join neighbouring words of `words` that form a word of `other`, so a
/// spelling split ("run book", "front end", "time out") is not an error.
fn join_splits(words: Vec<String>, other: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        if i + 1 < words.len() && other.contains(&format!("{}{}", words[i], words[i + 1])) {
            out.push(format!("{}{}", words[i], words[i + 1]));
            i += 2;
        } else {
            out.push(words[i].clone());
            i += 1;
        }
    }
    out
}

/// Word-level edit distance.
fn errors(reference: &[String], hypothesis: &[String]) -> usize {
    let mut prev: Vec<usize> = (0..=hypothesis.len()).collect();
    for (i, r) in reference.iter().enumerate() {
        let mut row = vec![i + 1];
        for (j, h) in hypothesis.iter().enumerate() {
            let cost = if r == h { 0 } else { 1 };
            row.push((prev[j] + cost).min(prev[j + 1] + 1).min(row[j] + 1));
        }
        prev = row;
    }
    prev[hypothesis.len()]
}

struct Clip {
    prompt: usize,
    source: String,
    pcm: Vec<f32>,
}

fn read_wav(path: &Path) -> Option<Vec<f32>> {
    let bytes = std::fs::read(path).ok()?;
    let rate = u32::from_le_bytes(bytes.get(24..28)?.try_into().ok()?);
    let data = bytes.windows(4).position(|w| w == b"data")? + 8;
    let samples: Vec<f32> =
        bytes[data..].chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect();
    resample::to_16k(&samples, rate).ok()
}

fn clips(models: &ModelManager) -> Vec<Clip> {
    let mut out = Vec::new();
    let wanted: Option<Vec<String>> =
        std::env::var("STT_BENCH_VOICES").ok().map(|v| v.split(',').map(|s| s.trim().to_string()).collect());
    let voices: Vec<String> = models
        .list()
        .into_iter()
        .filter(|m| m.kind == ModelKind::Tts && m.installed && m.engine == "piper")
        .map(|m| m.id)
        .filter(|id| wanted.as_ref().map_or(true, |w| w.contains(id)))
        .collect();
    for id in voices {
        let voice = models.voice(&id).expect("voice");
        let mut tts = SherpaEngine::default();
        tts.load(&voice).expect("load voice");
        for (i, prompt) in PROMPTS.iter().enumerate() {
            let (samples, rate) = tts.synthesize(prompt, 1.0).expect("synthesize");
            let mut pcm = vec![0.0; 4800];
            pcm.extend(resample::to_16k(&samples, rate).expect("resample"));
            pcm.extend(vec![0.0; 4800]);
            out.push(Clip { prompt: i, source: id.clone(), pcm });
        }
    }
    if let Ok(dir) = std::env::var("STT_BENCH_RECORDINGS") {
        for i in 0..PROMPTS.len() {
            if let Some(pcm) = read_wav(&PathBuf::from(&dir).join(format!("{:02}.wav", i + 1))) {
                out.push(Clip { prompt: i, source: "recording".into(), pcm });
            }
        }
    }
    out
}

enum Engine {
    Whisper(SttService, PathBuf),
    Offline(sherpa::Offline),
    Streaming(sherpa::Streaming, String),
}

/// Off unless STT_BENCH_HOTWORDS is set: hotwords need a model with a BPE vocabulary.
fn hotwords() -> String {
    let Ok(extra) = std::env::var("STT_BENCH_HOTWORDS") else { return String::new() };
    let mut words: Vec<String> = VOCABULARY.split(',').map(|w| w.trim().to_uppercase()).collect();
    words.extend(extra.split(',').map(|w| w.trim().to_uppercase()).filter(|w| !w.is_empty()));
    words.join("\n")
}

fn main() {
    let dir = PathBuf::from(std::env::var("JARVIS_MODELS_DIR").expect("set JARVIS_MODELS_DIR to the data folder's models"));
    let specs = std::env::var("STT_BENCH").unwrap_or_else(|_| "whisper:base.en-q5_1".into());
    let models = ModelManager::new(dir.clone());
    let started = Instant::now();
    let clips = clips(&models);
    let seconds: f32 = clips.iter().map(|c| c.pcm.len() as f32 / 16000.0).sum();
    println!("{} clips, {seconds:.0} s of audio, prepared in {:?}\n", clips.len(), started.elapsed());
    println!("{:<34} {:>6} {:>9} {:>9} {:>9} {:>6}", "engine", "WER", "delay ms", "p90 ms", "load ms", "RTF");

    for spec in specs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (kind, name) = spec.split_once(':').expect("engine:model");
        let path = dir.join("stt").join(name);
        let loading = Instant::now();
        let mut engine = match kind {
            "whisper" => {
                let service = SttService::default();
                let model = models.stt_path(name).expect("whisper model");
                service.ensure_loaded(&model).expect("load whisper");
                Engine::Whisper(service, model)
            }
            "parakeet" => Engine::Offline(sherpa::Offline::load(&path, Kind::Parakeet).expect("load parakeet")),
            "moonshine" => Engine::Offline(sherpa::Offline::load(&path, Kind::Moonshine).expect("load moonshine")),
            "streaming" => {
                let hot = hotwords();
                Engine::Streaming(sherpa::Streaming::load(&path, !hot.is_empty()).expect("load streaming"), hot)
            }
            other => panic!("unknown engine kind {other}"),
        };
        let load = loading.elapsed().as_millis();

        let (mut errs, mut words) = (0, 0);
        let mut delays: Vec<f32> = Vec::new();
        let (mut work, mut audio) = (0.0f32, 0.0f32);
        let mut worst: Vec<(usize, String, String)> = Vec::new();
        for clip in &clips {
            let duration = clip.pcm.len() as f32 / 16000.0;
            let (text, delay, busy) = match &mut engine {
                Engine::Whisper(service, model) => {
                    let t = Instant::now();
                    let text = service.transcribe(model, &clip.pcm, VOCABULARY).unwrap_or_default();
                    let d = t.elapsed().as_secs_f32();
                    (text, d, d)
                }
                Engine::Offline(offline) => {
                    let t = Instant::now();
                    let text = offline.transcribe(&clip.pcm);
                    let d = t.elapsed().as_secs_f32();
                    (text, d, d)
                }
                Engine::Streaming(streaming, hot) => {
                    let mut utterance = streaming.start(hot);
                    let t = Instant::now();
                    for chunk in clip.pcm.chunks(1600) {
                        utterance.accept(chunk);
                    }
                    let fed = t.elapsed().as_secs_f32();
                    let f = Instant::now();
                    let text = sherpa::tidy(&utterance.finish());
                    let d = f.elapsed().as_secs_f32();
                    (text, d, fed + d)
                }
            };
            let hypothesis = normalize(&text);
            let reference = join_splits(normalize(PROMPTS[clip.prompt]), &hypothesis);
            let hypothesis = join_splits(hypothesis, &reference);
            let e = errors(&reference, &hypothesis);
            if e > 0 {
                worst.push((e, PROMPTS[clip.prompt].to_string(), format!("{text}  [{}]", clip.source)));
            }
            errs += e;
            words += reference.len();
            delays.push(delay * 1000.0);
            work += busy;
            audio += duration;
        }
        delays.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = delays.iter().sum::<f32>() / delays.len() as f32;
        let p90 = delays[(delays.len() * 9 / 10).min(delays.len() - 1)];
        println!(
            "{spec:<34} {:>5.1}% {mean:>9.0} {p90:>9.0} {load:>9} {:>6.2}",
            100.0 * errs as f32 / words as f32,
            work / audio
        );
        worst.sort_by_key(|w| std::cmp::Reverse(w.0));
        for (e, want, got) in worst.iter().take(4) {
            println!("    {e} err: \"{want}\" -> \"{got}\"");
        }
        if let (Ok(_), Engine::Offline(offline)) = (std::env::var("STT_BENCH_LONG"), &mut engine) {
            long_utterances(offline, &clips);
        }
    }
}

/// How the app decodes long requests: six prompts in one recording, decoded
/// whole after release, or settled at pauses while the key is held (checked
/// every 0.6 s, as the app does) so only the rest is left after release.
fn long_utterances(offline: &mut sherpa::Offline, clips: &[Clip]) {
    let groups: Vec<&[Clip]> = clips.chunks(6).filter(|g| g.len() == 6 && g.iter().all(|c| c.source == g[0].source)).collect();
    let (mut full_errs, mut split_errs, mut words) = (0, 0, 0);
    let (mut full_delay, mut split_delay, mut seconds, mut segments) = (0.0f32, 0.0f32, 0.0f32, 0);
    for group in &groups {
        let mut pcm: Vec<f32> = group.iter().flat_map(|c| c.pcm.iter().copied()).collect();
        // Room noise, so pauses are not digital silence.
        let noise: f32 = std::env::var("STT_BENCH_NOISE").ok().and_then(|n| n.parse().ok()).unwrap_or(0.0);
        let mut seed = 0x2545_f491u32;
        for s in pcm.iter_mut() {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            *s += noise * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0);
        }
        let reference: Vec<String> = group.iter().flat_map(|c| normalize(PROMPTS[c.prompt])).collect();
        seconds += pcm.len() as f32 / 16000.0;

        let t = Instant::now();
        let full = offline.transcribe(&pcm);
        full_delay += t.elapsed().as_secs_f32();

        let (mut until, mut parts) = (0, Vec::new());
        let mut end = 9600;
        while end < pcm.len() {
            if let Some(cut) = segment::find_pause(&pcm[until..end], 16000) {
                parts.push(offline.transcribe(&pcm[until..until + cut]));
                until += cut;
            }
            end += 9600;
        }
        let t = Instant::now();
        parts.push(offline.transcribe(&pcm[until..]));
        split_delay += t.elapsed().as_secs_f32();
        segments += parts.len();
        let split = segment::join(parts.iter().map(String::as_str));

        for (text, errs) in [(&full, &mut full_errs), (&split, &mut split_errs)] {
            let hypothesis = normalize(text);
            let reference = join_splits(reference.clone(), &hypothesis);
            *errs += errors(&reference, &join_splits(hypothesis, &reference));
        }
        words += reference.len();
    }
    let n = groups.len().max(1) as f32;
    println!(
        "    long: {} recordings of {:.0} s; whole: WER {:.1}%, {:.0} ms after release; at pauses ({:.1} parts): WER {:.1}%, {:.0} ms",
        groups.len(),
        seconds / n,
        100.0 * full_errs as f32 / words.max(1) as f32,
        1000.0 * full_delay / n,
        segments as f32 / n,
        100.0 * split_errs as f32 / words.max(1) as f32,
        1000.0 * split_delay / n,
    );
}
