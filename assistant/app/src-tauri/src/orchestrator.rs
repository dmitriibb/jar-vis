//! The state machine. One task owns all turn state and is fed by a channel of
//! [`Event`]s (hotkey, UI commands, transcripts) plus the backend event stream.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use tauri::Emitter;
use tokio::sync::{broadcast, mpsc};

use crate::app::{now_ms, App, Exchange, SessionView, Snapshot, ToastLevel, MAX_HISTORY};
use crate::audio::capture::Recorder;
use crate::audio::level::{rms, SILENCE_RMS};
use crate::audio::resample;
use crate::backend::opencode::client::is_not_found;
use crate::backend::{
    AgentBackend, BackendEvent, ModelRef, PermissionReply, PermissionRequest, SessionOpts, SessionRef, SessionSummary,
    TranscriptItem,
};
use crate::chats;
use crate::notify::{self, Kind, Notification};
use crate::commands::{self, Command};
use crate::config::Config;
use crate::hotkey::HotkeyEvent;
use crate::schedule::{self, Schedule, Task};
use crate::state::LastAnswer;
use crate::tts::{sanitize, SpeechEnd};
use crate::{personas, reply, stt, windows};

const ERROR_SECONDS: u64 = 6;

pub enum Event {
    Hotkey(HotkeyEvent),
    PetPttDown(PetPttSource),
    PetPttUp(PetPttSource),
    /// Recognized speech, or text typed into the panel (`typed`).
    Transcript { text: String, typed: bool },
    /// What has been recognized so far while the key is held.
    LiveText { recording: u64, text: String },
    SttFailed(String),
    SpeechEnded { generation: u64, end: SpeechEnd },
    ClearError(u64),
    NewSession,
    /// A new session in a folder outside the workspace, attached to.
    NewSessionIn(PathBuf),
    Abort,
    ReplyPermission { id: String, reply: PermissionReply },
    SetMuted(bool),
    /// Choose the model, as `provider/id`, and its thinking level ("" = default).
    SetModel(String, String),
    SetAgent(String),
    Attach(SessionRef),
    Detach,
    ReplayLast,
    CancelTask(String),
    /// The config was saved. Carries the previous one to find what changed.
    ConfigChanged(Box<Config>),
    ResyncPersonas,
    /// A model was installed or removed.
    ModelsChanged,
    /// Something outside the orchestrator changed what the windows show.
    Refresh,
    /// Mark notifications read; None marks all.
    NotificationsRead(Option<Vec<u64>>),
    /// Open a notification: mark it read and switch to the Jarvis chat it belongs to.
    OpenNotification(u64),
    ClearNotifications,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetPttSource {
    Secondary,
    MicButton,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PttSource {
    Hotkey,
    Pet(PetPttSource),
}

/// A short-lived state shown on top of the turn state.
#[derive(Debug, Clone, PartialEq)]
enum Overlay {
    None,
    Listening,
    Transcribing,
    Sending,
    Error(String),
}

/// A prompt on its way to the current session.
struct Outgoing {
    /// What the panel shows.
    text: String,
    /// What is sent, when it differs from `text`.
    wire: Option<String>,
    scheduled: bool,
    /// Message metadata the model does not see.
    metadata: Option<serde_json::Value>,
    /// The work session a work update is about.
    work: Option<String>,
    /// Shown as an update from Jar-vis (a work update or a permission request), not as the user's words.
    update: bool,
}

impl Outgoing {
    fn user(text: String) -> Self {
        Self { text, wire: None, scheduled: false, metadata: None, work: None, update: false }
    }
}

/// Speech decoded while the key is still held: the recording up to `until`
/// (samples at the device rate) is final, and `parts` is its text.
#[derive(Default)]
struct Settled {
    until: usize,
    parts: Vec<String>,
    /// The key was released: the final decode owns the rest.
    closed: bool,
}

pub struct Orchestrator {
    app: Arc<App>,
    rx: mpsc::UnboundedReceiver<Event>,
    connected: bool,
    overlay: Overlay,
    error_generation: u64,
    recorder: Option<Recorder>,
    /// Counts recordings, so live text from an earlier one is ignored.
    recording: u64,
    /// Recognized so far in the current recording, shown while listening.
    live_text: Option<String>,
    /// The part of the current recording already decoded for good.
    settled: Option<Arc<parking_lot::Mutex<Settled>>>,
    ptt_source: Option<PttSource>,
    /// A turn is running in the current session.
    turn_active: bool,
    /// The running turn was started by Jar-vis, so its answer is shown and spoken.
    own_turn: bool,
    /// The running turn answers a scheduled prompt, so it may not schedule more.
    own_scheduled: bool,
    tool_line: Option<String>,
    permission: Option<PermissionRequest>,
    /// Generation of the utterance being spoken.
    speaking: Option<u64>,
    /// The spoken intro of the running turn, sentence by sentence as it streams in.
    intro: Option<reply::IntroStream>,
    /// The utterance those sentences go to, open while the intro streams.
    voice_stream: Option<crate::tts::SpeechStream>,
    /// When the running turn was sent, for the speech timing log.
    turn_sent: Option<std::time::Instant>,
    queue: VecDeque<Outgoing>,
    schedule: Schedule,
    /// Scheduled prompts running in sessions other than the current one: id -> title.
    background: HashMap<String, String>,
    /// Of those, the Jarvis chats answering a work update or a permission request: chat id -> the work session
    /// whose notification gets the answer as its summary (None for a permission request).
    background_work: HashMap<String, Option<String>>,
    /// Permission requests handed to Jarvis to decide: request id -> (work session, its title, managing chat).
    forwarded: HashMap<String, (String, String, String)>,
    /// The work session the running turn's work update is about.
    own_work: Option<String>,
    notes: notify::Store,
    history: Vec<Exchange>,
    session: Option<SessionSummary>,
    /// The persisted session was confirmed to still exist during this run.
    session_verified: bool,
    /// Sessions where the Jarvis skill has been requested during this run.
    voice_sessions: HashSet<String>,
    /// opencode's own default model, shown when nothing else was chosen.
    default_model: Option<String>,
}

impl Orchestrator {
    pub fn new(app: Arc<App>, rx: mpsc::UnboundedReceiver<Event>) -> Self {
        Self {
            app,
            rx,
            connected: false,
            overlay: Overlay::None,
            error_generation: 0,
            recorder: None,
            recording: 0,
            live_text: None,
            settled: None,
            ptt_source: None,
            turn_active: false,
            own_turn: false,
            own_scheduled: false,
            tool_line: None,
            permission: None,
            speaking: None,
            intro: None,
            voice_stream: None,
            turn_sent: None,
            queue: VecDeque::new(),
            schedule: Schedule::load(),
            background: HashMap::new(),
            background_work: HashMap::new(),
            forwarded: HashMap::new(),
            own_work: None,
            notes: notify::Store::load(),
            history: Vec::new(),
            session: None,
            session_verified: false,
            voice_sessions: HashSet::new(),
            default_model: None,
        }
    }

    pub async fn run(mut self) {
        let mut backend_rx = self.app.backend.subscribe();
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        let mut schedule_tick = tokio::time::interval(Duration::from_secs(10));
        self.preload_stt();
        self.publish();
        loop {
            tokio::select! {
                event = self.rx.recv() => match event {
                    Some(event) => self.handle(event).await,
                    None => break,
                },
                event = backend_rx.recv() => match event {
                    Ok(event) => self.on_backend(event).await,
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!("missed {n} backend events, resyncing");
                        self.resync().await;
                        self.publish();
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                _ = tick.tick() => self.on_tick(),
                _ = schedule_tick.tick() => self.run_due().await,
            }
        }
    }

    fn cfg(&self) -> Config {
        self.app.config.read().clone()
    }

    fn backend(&self) -> &dyn AgentBackend {
        self.app.backend.as_ref()
    }

    fn current(&self) -> Option<SessionRef> {
        self.app.state.lock().current_session.clone()
    }

    fn is_current(&self, session: &str) -> bool {
        self.current().is_some_and(|c| c.id == session)
    }

    // ---- publishing -----------------------------------------------------

    fn phase(&self) -> (&'static str, Option<String>) {
        match &self.overlay {
            Overlay::Listening => ("listening", self.live_text.clone()),
            Overlay::Transcribing => ("transcribing", None),
            Overlay::Sending => ("sending", None),
            Overlay::Error(message) => ("error", Some(message.clone())),
            Overlay::None => {
                if !self.connected {
                    ("offline", Some("opencode is not running".to_string()))
                } else if let Some(p) = &self.permission {
                    ("permission", Some(p.title.clone()))
                } else if self.turn_active {
                    ("working", self.tool_line.clone())
                } else if self.speaking.is_some() {
                    ("speaking", None)
                } else {
                    ("idle", None)
                }
            }
        }
    }

    fn session_view(&self) -> Option<SessionView> {
        let state = self.app.state.lock();
        let current = state.current_session.as_ref()?;
        let title = self
            .session
            .as_ref()
            .filter(|s| s.id == current.id)
            .and_then(|s| s.title.as_deref())
            .map(crate::backend::display_title)
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        Some(SessionView {
            agent: self.session.as_ref().filter(|s| s.id == current.id).and_then(|s| s.agent.clone()),
            id: current.id.clone(),
            title,
            directory: current.directory.to_string_lossy().into_owned(),
            mode: if state.attached { "attached" } else { "workspace" }.to_string(),
            project: current
                .directory
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        })
    }

    /// The model (`provider/id`) and thinking level the next turn runs on: the
    /// session's own, else the configured ones (workspace sessions only), else
    /// opencode's default model.
    fn model_choice(&self) -> (Option<String>, Option<String>) {
        let state = self.app.state.lock();
        let current = state.current_session.as_ref();
        let of_session = self
            .session
            .as_ref()
            .filter(|s| current.is_some_and(|c| c.id == s.id))
            .and_then(|s| s.model.clone());
        if let Some(m) = of_session {
            return (Some(m.key()), m.variant);
        }
        let cfg = self.app.config.read();
        if !state.attached && !cfg.opencode.model.is_empty() {
            let variant = Some(cfg.opencode.variant.clone()).filter(|v| !v.is_empty());
            return (Some(cfg.opencode.model.clone()), variant);
        }
        (self.default_model.clone(), None)
    }

    /// The model new Jar-vis sessions start with, from the config.
    fn configured_model(&self) -> Option<ModelRef> {
        let cfg = self.app.config.read();
        ModelRef::parse(&cfg.opencode.model).map(|m| m.with_variant(&cfg.opencode.variant))
    }

    /// Recompute what the windows show and push it to them.
    fn publish(&self) {
        let (model, variant) = self.model_choice();
        let cfg = self.app.config.read();
        let (state, detail) = self.phase();
        let snapshot = Snapshot {
            state: state.to_string(),
            detail,
            muted: !cfg.audio.tts_enabled,
            backend: self.backend().info(),
            session: self.session_view(),
            history: self.history.clone(),
            permission: self.permission.clone(),
            queued: self.queue.len(),
            tasks: self.schedule.tasks(),
            notifications: self.notes.items(),
            unread: self.notes.unread(),
            personality: cfg.persona.active.clone(),
            model,
            variant,
            pet: cfg.persona.pet.clone(),
            hotkey: cfg.hotkey.key.clone(),
            hotkey_listening: self.app.hotkey.is_listening(),
            sleep_after_minutes: cfg.ui.sleep_after_minutes,
            pet_mic_button: cfg.ui.pet_mic_button,
            stream_text: cfg.ui.stream_text,
            wizard_done: cfg.wizard_done,
        };
        drop(cfg);
        windows::set_tray_status(&self.app, &snapshot);
        let _ = self.app.handle.emit("snapshot", &snapshot);
        *self.app.snapshot.write() = snapshot;
    }

    fn fail(&mut self, message: impl Into<String>) {
        let message = message.into();
        tracing::error!("{message}");
        self.error_generation += 1;
        self.overlay = Overlay::Error(message);
        let generation = self.error_generation;
        let tx = self.app.tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(ERROR_SECONDS)).await;
            let _ = tx.send(Event::ClearError(generation));
        });
    }

    // ---- events ---------------------------------------------------------

    async fn handle(&mut self, event: Event) {
        match event {
            Event::Hotkey(HotkeyEvent::Down) => {
                tracing::info!("push-to-talk key down");
                self.ptt_down(PttSource::Hotkey)
            }
            Event::Hotkey(HotkeyEvent::Up) => {
                tracing::info!("push-to-talk key up");
                self.ptt_up(PttSource::Hotkey)
            }
            Event::Hotkey(HotkeyEvent::Chord) => self.ptt_chord(),
            Event::PetPttDown(source) => self.ptt_down(PttSource::Pet(source)),
            Event::PetPttUp(source) => self.ptt_up(PttSource::Pet(source)),
            Event::Transcript { text, typed } => self.on_transcript(text, typed).await,
            Event::LiveText { recording, text } => {
                if self.overlay == Overlay::Listening && recording == self.recording {
                    self.live_text = Some(text).filter(|t| !t.trim().is_empty());
                }
            }
            Event::SttFailed(message) => {
                self.overlay = Overlay::None;
                self.fail(message);
            }
            Event::SpeechEnded { generation, end } => {
                if let SpeechEnd::Failed(message) = &end {
                    self.app.toast(ToastLevel::Warn, format!("Could not speak: {message}"));
                }
                if self.speaking == Some(generation) {
                    self.speaking = None;
                }
            }
            Event::ClearError(generation) => {
                if generation == self.error_generation && matches!(self.overlay, Overlay::Error(_)) {
                    self.overlay = Overlay::None;
                }
            }
            Event::NewSession => {
                if let Err(e) = self.new_session().await {
                    self.fail(format!("Could not start a session: {e:#}"));
                }
            }
            Event::NewSessionIn(dir) => {
                if let Err(e) = self.new_session_in(&dir).await {
                    self.fail(format!("Could not start a session: {e:#}"));
                }
            }
            Event::Abort => self.abort().await,
            Event::ReplyPermission { id, reply } => self.reply_permission(Some(id), reply).await,
            Event::SetMuted(muted) => self.set_muted(muted),
            Event::SetModel(key, variant) => self.set_model(&key, &variant).await,
            Event::SetAgent(agent) => {
                if let Err(e) = self.set_agent(&agent).await {
                    self.app.toast(ToastLevel::Error, format!("Could not switch agent: {e:#}"));
                }
            },
            Event::Attach(session) => self.attach(session).await,
            Event::Detach => self.detach().await,
            Event::ReplayLast => self.replay_last(),
            Event::CancelTask(id) => {
                if self.schedule.cancel(&id) {
                    tracing::info!("cancelled scheduled task {id}");
                }
            }
            Event::ConfigChanged(old) => self.on_config_changed(*old).await,
            Event::ResyncPersonas => self.sync_personas(true).await,
            Event::ModelsChanged => self.preload_stt(),
            Event::Refresh => {}
            Event::NotificationsRead(ids) => self.notes.mark_read(ids.as_deref()),
            Event::OpenNotification(id) => self.open_notification(id).await,
            Event::ClearNotifications => self.notes.clear(),
        }
        self.publish();
    }

    fn on_tick(&mut self) {
        let cfg = self.app.config.read();
        self.app.stt.unload_if_idle(cfg.stt.unload_after_idle_minutes);
        self.app.tts.unload_if_idle(cfg.tts.unload_after_idle_minutes);
    }

    // ---- push-to-talk ---------------------------------------------------

    fn ptt_down(&mut self, source: PttSource) {
        // Offline there is nobody to talk to; while a clip is in flight, wait for it.
        if !self.connected || matches!(self.overlay, Overlay::Listening | Overlay::Transcribing | Overlay::Sending) {
            return;
        }
        // Barge-in: stop talking the moment the user wants to speak.
        self.silence();
        let cfg = self.cfg();
        let handle = self.app.handle.clone();
        let started = Recorder::start(&cfg.audio.input_device, cfg.stt.max_seconds, move |level| {
            let _ = handle.emit("mic-level", level);
        });
        match started {
            Ok(recorder) => {
                self.recording += 1;
                self.live_text = None;
                self.settled = self.start_live_text(&recorder);
                self.recorder = Some(recorder);
                self.ptt_source = Some(source);
                self.overlay = Overlay::Listening;
            }
            Err(e) => self.fail(format!("Microphone: {e:#}")),
        }
    }

    fn ptt_chord(&mut self) {
        if self.overlay == Overlay::Listening
            && self.ptt_source == Some(PttSource::Hotkey)
            && self.app.config.read().hotkey.cancel_on_chord
        {
            if let Some(recorder) = self.recorder.take() {
                recorder.cancel();
            }
            if let Some(settled) = self.settled.take() {
                settled.lock().closed = true;
            }
            self.live_text = None;
            self.ptt_source = None;
            self.overlay = Overlay::None;
        }
    }

    fn ptt_up(&mut self, source: PttSource) {
        if self.overlay != Overlay::Listening || self.ptt_source != Some(source) {
            return;
        }
        self.ptt_source = None;
        self.overlay = Overlay::None;
        self.live_text = None;
        let settled = self.settled.take();
        let Some(recorder) = self.recorder.take() else { return };
        let captured = match recorder.finish() {
            Ok(c) => c,
            Err(e) => return self.fail(format!("Microphone: {e:#}")),
        };
        let cfg = self.cfg();
        // A tap is ignored quietly. A real hold that recorded nothing is worth a hint.
        if captured.seconds() < cfg.stt.min_seconds {
            tracing::info!("ignored a {:.2}s tap", captured.seconds());
            return;
        }
        let level = rms(&captured.samples);
        if level < SILENCE_RMS {
            tracing::info!("discarded {:.1}s of silence (level {level:.5})", captured.seconds());
            self.app.toast(ToastLevel::Warn, "I heard only silence. Check the microphone in Settings → Voice input.");
            return;
        }
        let model = match self.app.models.stt_path(&cfg.stt.model) {
            Ok(path) => path,
            Err(e) => return self.fail(format!("{e:#}")),
        };
        self.overlay = Overlay::Transcribing;
        let stt = self.app.stt.clone();
        let tx = self.app.tx.clone();
        let started = std::time::Instant::now();
        tokio::task::spawn_blocking(move || {
            let terms = stt::vocab::terms(&cfg.stt.vocabulary, &cfg.workspace_dir());
            // Wait for a segment being decoded right now, then keep what is settled.
            let (until, mut parts) = settled
                .map(|settled| {
                    let mut settled = settled.lock();
                    settled.closed = true;
                    (settled.until, std::mem::take(&mut settled.parts))
                })
                .unwrap_or_default();
            // Only the audio after the last settled pause is left to decode.
            let rest = &captured.samples[until.min(captured.samples.len())..];
            let result = if rest.len() < captured.sample_rate as usize / 5 {
                Ok(String::new())
            } else {
                resample::to_16k(rest, captured.sample_rate)
                    .and_then(|pcm| stt.transcribe(&model, &pcm, &cfg.stt.vocabulary))
            };
            let result = result.map(|tail| {
                parts.push(tail);
                stt::vocab::correct(&stt::segment::join(parts.iter().map(String::as_str)), &terms)
            });
            tracing::info!(
                "transcribed {:.1} s of speech ({:.1} s of it while held) {:.2} s after release",
                captured.seconds(),
                until as f32 / captured.sample_rate.max(1) as f32,
                started.elapsed().as_secs_f32()
            );
            let _ = tx.send(match result {
                Ok(text) => Event::Transcript { text, typed: false },
                Err(e) => Event::SttFailed(format!("Transcription failed: {e:#}")),
            });
        });
    }

    /// Every 0.6 s while the key is held, for models fast enough to do it:
    /// settle the speech up to the latest pause for good, and re-decode the
    /// rest to show live text. Stops by itself when the recording ends.
    fn start_live_text(&self, recorder: &Recorder) -> Option<Arc<parking_lot::Mutex<Settled>>> {
        let cfg = self.cfg();
        let model = self.app.models.stt_path(&cfg.stt.model).ok()?;
        if !stt::supports_live_text(&model) {
            return None;
        }
        let settled = Arc::new(parking_lot::Mutex::new(Settled::default()));
        let shared = settled.clone();
        let tap = recorder.tap();
        let recording = self.recording;
        let app = self.app.clone();
        tokio::spawn(async move {
            let terms = stt::vocab::terms(&cfg.stt.vocabulary, &cfg.workspace_dir());
            let mut decoded = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(600)).await;
                let samples = tap.snapshot();
                // The recording ended (the tap is emptied) or nothing new arrived.
                if samples.len() <= decoded || app.snapshot.read().state != "listening" {
                    if samples.is_empty() || app.snapshot.read().state != "listening" {
                        break;
                    }
                    continue;
                }
                decoded = samples.len();
                if (samples.len() as u32) < tap.sample_rate / 2 {
                    continue;
                }
                let stt = app.stt.clone();
                let (model, terms, rate) = (model.clone(), terms.clone(), tap.sample_rate);
                let settled = shared.clone();
                let text = tokio::task::spawn_blocking(move || {
                    let (until, mut parts) = {
                        let mut settled = settled.lock();
                        if settled.closed {
                            return None;
                        }
                        let rest = &samples[settled.until..];
                        if let Some(cut) = stt::segment::find_pause(rest, rate) {
                            // Decoded once, kept for good: the final decode skips it.
                            let pcm = resample::to_16k(&rest[..cut], rate).ok()?;
                            let text = stt.transcribe(&model, &pcm, "").ok()?;
                            settled.parts.push(text);
                            settled.until += cut;
                        }
                        (settled.until, settled.parts.clone())
                    };
                    let rest = &samples[until..];
                    if rest.len() >= rate as usize / 2 {
                        let pcm = resample::to_16k(rest, rate).ok()?;
                        parts.push(stt.try_transcribe(&model, &pcm, "")?);
                    }
                    Some(stt::vocab::correct(&stt::segment::join(parts.iter().map(String::as_str)), &terms))
                })
                .await
                .ok()
                .flatten();
                if let Some(text) = text {
                    app.send(Event::LiveText { recording, text });
                }
            }
        });
        Some(settled)
    }

    fn preload_stt(&self) {
        let cfg = self.cfg();
        if !cfg.stt.preload {
            return;
        }
        if let Ok(model) = self.app.models.stt_path(&cfg.stt.model) {
            let stt = self.app.stt.clone();
            let app = self.app.clone();
            tokio::task::spawn_blocking(move || {
                if let Err(e) = stt.ensure_loaded(&model) {
                    app.toast(ToastLevel::Warn, format!("Could not load the speech model: {e:#}"));
                }
            });
        }
    }

    // ---- transcripts and commands -----------------------------------------

    async fn on_transcript(&mut self, text: String, typed: bool) {
        if self.overlay == Overlay::Transcribing {
            self.overlay = Overlay::None;
        }
        let text = if typed { Some(text.trim().to_string()).filter(|t| !t.is_empty()) } else { stt::filter::clean(&text) };
        let Some(text) = text else {
            tracing::info!("dropped an empty or hallucinated transcript");
            self.app.toast(ToastLevel::Info, "I didn't catch that.");
            return;
        };
        tracing::info!("heard: {text}");
        let command = commands::parse(&text, &self.app.config.read().commands, self.permission.is_some());
        match command {
            Command::NewSession { rest } => match self.new_session().await {
                Ok(()) if rest.is_empty() => self.speak("New session started."),
                Ok(()) => self.submit(rest).await,
                Err(e) => self.fail(format!("Could not start a session: {e:#}")),
            },
            Command::Stop => self.abort().await,
            Command::Mute => self.set_muted(true),
            Command::Unmute => {
                self.set_muted(false);
                self.speak("Unmuted.");
            }
            Command::Repeat => self.replay_last(),
            Command::Permission(reply) => self.reply_permission(None, reply).await,
            Command::Prompt(prompt) => self.submit(prompt).await,
        }
    }

    /// Send a prompt now, or queue it behind the running turn.
    async fn submit(&mut self, text: String) {
        if !self.connected {
            return self.fail("opencode is not running");
        }
        if self.turn_active {
            self.queue.push_back(Outgoing::user(text));
            self.app.toast(ToastLevel::Info, "Queued — I will send it when the current task is done.");
            return;
        }
        self.send_now(Outgoing::user(text)).await;
    }

    async fn send_now(&mut self, item: Outgoing) {
        self.overlay = Overlay::Sending;
        self.publish();
        match self.deliver(&item).await {
            Ok(()) => {
                self.overlay = Overlay::None;
                self.turn_active = true;
                self.own_turn = true;
                self.own_scheduled = item.scheduled;
                self.own_work = item.work.clone();
                self.intro = None;
                self.voice_stream = None;
                self.turn_sent = Some(std::time::Instant::now());
                self.tool_line = None;
                // Load the voice while the model thinks, not when the first sentence arrives.
                if self.cfg().audio.tts_enabled {
                    if let Some((voice, _)) = self.voice() {
                        self.app.tts.preload(voice);
                    }
                }
                self.history.push(Exchange {
                    transcript: item.text,
                    pending: true,
                    scheduled: item.scheduled,
                    work_update: item.update,
                    time: now_ms(),
                    ..Default::default()
                });
                if self.history.len() > MAX_HISTORY {
                    let extra = self.history.len() - MAX_HISTORY;
                    self.history.drain(..extra);
                }
            }
            Err(e) => {
                self.overlay = Overlay::None;
                self.fail(format!("Could not send: {e:#}"));
            }
        }
    }

    async fn deliver(&mut self, item: &Outgoing) -> Result<()> {
        let session = self.ensure_session().await?;
        let attached = self.app.state.lock().attached;
        let body = item.wire.as_deref().unwrap_or(&item.text);
        let wire = self.voice_prompt(&session, body);
        let metadata = item.metadata.as_ref();
        match self.backend().send_prompt_with(&session, &wire, metadata, None).await {
            // The session was deleted elsewhere. A prompt from the user starts
            // over in a new one; a scheduled prompt belongs to the old one.
            Err(e) if is_not_found(&e) && !attached && !item.scheduled => {
                let session = self.create_workspace_session().await?;
                let wire = self.voice_prompt(&session, body);
                let result = self.backend().send_prompt_with(&session, &wire, metadata, None).await;
                if result.is_ok() { self.voice_sessions.insert(session.id.clone()); }
                result
            }
            other => {
                if other.is_ok() { self.voice_sessions.insert(session.id.clone()); }
                other
            },
        }
    }

    fn voice_prompt(&self, session: &SessionRef, body: &str) -> String {
        let cfg = self.cfg();
        // A Jar-vis personality carries the voice and scheduling rules in its own
        // prompt. Asking it to load a skill as well made it skip the real work
        // (a "note that…" got a "Noted" with no note written).
        let own_agent = !self.app.state.lock().attached
            && self
                .session
                .as_ref()
                .filter(|s| s.id == session.id)
                .and_then(|s| s.agent.clone())
                .is_some_and(|agent| personas::list(&cfg).iter().any(|p| p.name == agent));
        if own_agent {
            return format!("{}{body}", personas::own_agent_prefix());
        }
        let first = !self.voice_sessions.contains(&session.id);
        format!("{}{body}", personas::session_prefix(&cfg, first))
    }

    async fn set_agent(&mut self, agent: &str) -> Result<()> {
        if self.turn_active { return Err(anyhow!("Wait for the current turn to finish before switching agents")); }
        let dir = self.current().map(|s| s.directory).unwrap_or_else(|| self.cfg().workspace_dir());
        if !self.backend().list_agents(&dir).await?.iter().any(|a| a == agent) {
            return Err(anyhow!("This agent is not available as a primary agent in this project"));
        }
        let session = self.ensure_session().await?;
        self.backend().set_agent(&session, agent).await?;
        if let Some(info) = &mut self.session { info.agent = Some(agent.to_string()); }
        self.voice_sessions.remove(&session.id);
        if !self.app.state.lock().attached {
            let mut cfg = self.cfg();
            cfg.opencode.agent = agent.to_string();
            crate::ipc::apply_config(&self.app, cfg)?;
        }
        Ok(())
    }

    // ---- scheduled prompts --------------------------------------------------

    /// Send the prompts that have come due to their sessions.
    async fn run_due(&mut self) {
        if !self.connected {
            // They stay due and fire once opencode is back.
            return;
        }
        let due = self.schedule.take_due(now_ms());
        if due.is_empty() {
            return;
        }
        for task in due {
            self.fire(task).await;
        }
        self.publish();
    }

    async fn fire(&mut self, task: Task) {
        tracing::info!("scheduled task {} is due in session {}", task.id, task.session.id);
        let wire = schedule::wire_prompt(&task, now_ms());
        if self.is_current(&task.session.id) {
            let item = Outgoing { text: task.prompt.clone(), wire: Some(wire), scheduled: true, metadata: None, work: None, update: false };
            if self.turn_active {
                self.queue.push_back(item);
            } else {
                self.send_now(item).await;
            }
            return;
        }
        // Another session: run it in the background and report when it is done.
        let title = task.session_title.clone().unwrap_or_else(|| "another session".to_string());
        let wire = self.voice_prompt(&task.session, &wire);
        match self.backend().send_prompt(&task.session, &wire).await {
            Ok(()) => {
                self.voice_sessions.insert(task.session.id.clone());
                self.app.toast(ToastLevel::Info, format!("Running a scheduled task in \"{title}\"."));
                self.background.insert(task.session.id.clone(), title);
            }
            Err(e) if is_not_found(&e) => {
                let dropped = self.schedule.remove_session(&task.session.id);
                self.app.toast(
                    ToastLevel::Warn,
                    format!("The session \"{title}\" no longer exists. Dropped its scheduled task{}.", if dropped > 0 { "s" } else { "" }),
                );
            }
            Err(e) => self.app.toast(ToastLevel::Error, format!("A scheduled task in \"{title}\" could not be sent: {e:#}")),
        }
    }

    /// Store the tasks an answer asked for. Returns a spoken note about failures.
    fn schedule_requests(&mut self, requests: Vec<Result<schedule::Directive, String>>) {
        let Some(session) = self.current() else { return };
        let title = self.session.as_ref().filter(|s| s.id == session.id).and_then(|s| s.title.clone());
        for request in requests {
            let added = request
                .map_err(|e| anyhow!("the request was not valid JSON ({e})"))
                .and_then(|d| schedule::task_from(&d, &session, title.clone(), now_ms()))
                .and_then(|task| {
                    let note = format!("Scheduled {}: {}", describe_when(&task), task.prompt);
                    self.schedule.add(task).map(|_| note)
                });
            match added {
                Ok(note) => self.app.toast(ToastLevel::Info, note),
                Err(e) => self.app.toast(ToastLevel::Error, format!("Could not schedule that: {e:#}")),
            }
        }
    }

    /// Rebuild the panel history of the current session from opencode.
    async fn reload_history(&mut self) {
        let Some(session) = self.current() else { return };
        match self.backend().transcript(&session).await {
            Ok(items) => {
                self.history = exchanges_from(&items, self.cfg().tts.max_spoken_chars);
                // A turn that is still running has no answer yet.
                if self.turn_active {
                    if let Some(last) = self.history.last_mut().filter(|e| e.summary.is_empty()) {
                        last.pending = true;
                    }
                }
            }
            Err(e) => tracing::warn!("could not load the session history: {e:#}"),
        }
    }

    // ---- sessions ---------------------------------------------------------

    async fn ensure_session(&mut self) -> Result<SessionRef> {
        if let Some(current) = self.current().filter(|c| self.in_workspace_or_attached(c)) {
            if self.session_verified {
                return Ok(current);
            }
            if let Some(info) = self.backend().get_session(&current.id).await? {
                self.session = Some(info);
                self.session_verified = true;
                return Ok(current);
            }
            tracing::info!("session {} no longer exists", current.id);
        }
        self.create_workspace_session().await
    }

    /// A session of our own that lives outside the projects folder is left over
    /// from an older folder (v1 `sessions/`, or before the folder was changed):
    /// the next turn starts a new one instead of continuing there.
    fn in_workspace_or_attached(&self, session: &SessionRef) -> bool {
        if self.app.state.lock().attached || same_dir(&session.directory, &self.cfg().workspace_dir()) {
            return true;
        }
        tracing::info!(
            "session {} is in {}, outside the projects folder: starting a new one",
            session.id,
            session.directory.display()
        );
        false
    }

    async fn create_workspace_session(&mut self) -> Result<SessionRef> {
        let cfg = self.cfg();
        let dir = cfg.workspace_dir();
        let agents = self.backend().list_agents(&dir).await.unwrap_or_default();
        let preferred = if cfg.opencode.agent.is_empty() { &cfg.persona.active } else { &cfg.opencode.agent };
        let agent = Some(preferred.clone()).filter(|a| agents.contains(a));
        if agent.is_none() {
            self.app.toast(
                ToastLevel::Warn,
                format!("opencode does not know the \"{}\" personality yet, using its default agent", preferred),
            );
        }
        let model = self.configured_model();
        let opts = SessionOpts { agent, model, metadata: Some(crate::backend::chat_metadata()) };
        let info = self.backend().create_session(&dir, &opts).await?;
        let session = info.as_ref();
        tracing::info!("created session {} in {}", session.id, session.directory.display());
        self.app.update_state(|s| {
            s.current_session = Some(session.clone());
            s.workspace_session = Some(session.clone());
            s.attached = false;
        });
        self.session = Some(info);
        self.session_verified = true;
        self.reset_turn_state();
        self.history.clear();
        Ok(session)
    }

    fn reset_turn_state(&mut self) {
        self.turn_active = false;
        self.own_turn = false;
        self.own_scheduled = false;
        self.own_work = None;
        self.tool_line = None;
        self.permission = None;
        self.queue.clear();
    }

    async fn new_session(&mut self) -> Result<()> {
        if !self.connected {
            return Err(anyhow!("opencode is not running"));
        }
        self.create_workspace_session().await.map(|_| ())
    }

    /// Like attaching: the folder's project keeps opencode's default agent.
    async fn new_session_in(&mut self, dir: &Path) -> Result<()> {
        if !self.connected {
            return Err(anyhow!("opencode is not running"));
        }
        let model = self.configured_model();
        let opts = SessionOpts { agent: None, model, metadata: Some(crate::backend::chat_metadata()) };
        let info = self.backend().create_session(dir, &opts).await?;
        self.attach(info.as_ref()).await;
        Ok(())
    }

    async fn attach(&mut self, session: SessionRef) {
        let workspace = self.cfg().workspace_dir();
        let attached = !same_dir(&session.directory, &workspace);
        self.app.update_state(|s| {
            if !s.attached {
                s.workspace_session = s.current_session.clone();
            }
            s.current_session = Some(session.clone());
            s.attached = attached;
        });
        self.session = None;
        self.session_verified = false;
        self.reset_turn_state();
        self.history.clear();
        // From here on its events are handled as the current session's.
        self.background.remove(&session.id);
        self.resync().await;
        self.reload_history().await;
        if attached {
            let override_agent = self.cfg().attach.override_agent;
            if !override_agent.trim().is_empty() {
                if let Err(e) = self.backend().set_agent(&session, override_agent.trim()).await {
                    self.app.toast(ToastLevel::Warn, format!("Could not set the agent: {e:#}"));
                }
            }
        }
    }

    async fn detach(&mut self) {
        self.app.update_state(|s| {
            s.current_session = s.workspace_session.clone();
            s.attached = false;
        });
        self.session = None;
        self.session_verified = false;
        self.reset_turn_state();
        self.history.clear();
        if let Some(current) = self.current() {
            self.background.remove(&current.id);
        }
        self.resync().await;
        self.reload_history().await;
    }

    /// Bring turn state in line with the backend, after connecting or switching session.
    async fn resync(&mut self) {
        let Some(current) = self.current() else { return };
        if !self.connected {
            return;
        }
        match self.backend().get_session(&current.id).await {
            Ok(Some(info)) => {
                self.session = Some(info);
                self.session_verified = true;
            }
            Ok(None) => {
                // Gone. The next prompt creates a fresh workspace session.
                self.app.update_state(|s| {
                    if s.workspace_session.as_ref() == Some(&current) {
                        s.workspace_session = None;
                    }
                    s.current_session = if s.attached { s.workspace_session.clone() } else { None };
                    s.attached = false;
                });
                self.session = None;
                self.session_verified = false;
                self.reset_turn_state();
                return;
            }
            Err(e) => {
                tracing::warn!("could not read the session: {e:#}");
                return;
            }
        }
        let busy = self.backend().is_busy(&current).await.unwrap_or(false);
        self.permission = self.backend().pending_permissions(&current).await.ok().and_then(|mut p| p.pop());
        if self.turn_active && !busy {
            // The turn ended while we were not listening.
            self.finish_turn(false).await;
        } else {
            self.turn_active = busy;
        }
    }

    // ---- backend events -----------------------------------------------------

    async fn on_backend(&mut self, event: BackendEvent) {
        match event {
            BackendEvent::Connected => {
                self.connected = true;
                let workspace = self.cfg().workspace_dir();
                self.default_model = self.backend().default_model(&workspace).await.ok().flatten().map(|m| m.key());
                self.sync_personas(false).await;
                let backend = self.app.backend.clone();
                tokio::spawn(async move { chats::mark_old_chats(backend.as_ref()).await });
                self.resync().await;
                if self.history.is_empty() {
                    self.reload_history().await;
                }
            }
            // Scheduled prompts running in a session that is not on screen.
            BackendEvent::SessionIdle { session, interrupted } if !self.is_current(&session) && self.background.contains_key(&session) => {
                let title = self.background.remove(&session).unwrap_or_default();
                if !interrupted {
                    self.report_background(&session, &title).await;
                }
            }
            BackendEvent::SessionError { session, message } if !self.is_current(&session) && self.background.contains_key(&session) => {
                let title = self.background.remove(&session).unwrap_or_default();
                self.app.toast(ToastLevel::Error, format!("The scheduled task in \"{title}\" failed: {message}"));
                self.speak(&format!("A scheduled task in {title} failed."));
            }
            BackendEvent::PermissionAsked(request) if !self.is_current(&request.session) && self.background.contains_key(&request.session) => {
                let title = self.background.get(&request.session).cloned().unwrap_or_default();
                self.app.toast(
                    ToastLevel::Warn,
                    format!("The scheduled task in \"{title}\" needs your permission ({}). Switch to that session to answer.", request.title),
                );
                self.speak(&format!("A scheduled task in {title} needs your permission."));
            }
            BackendEvent::Disconnected => {
                self.connected = false;
            }
            BackendEvent::SessionRenamed { session, title } => {
                if let Some(s) = self.session.as_mut().filter(|s| s.id == session) {
                    s.title = Some(title.clone());
                    self.schedule.set_title(&session, crate::backend::display_title(&title));
                }
                let backend = self.app.backend.clone();
                tokio::spawn(async move { chats::prefix_if_chat(backend.as_ref(), &session, &title).await });
            }
            BackendEvent::SessionBusy { session } if self.is_current(&session) => {
                self.turn_active = true;
            }
            BackendEvent::ToolRunning { session, tool, title } if self.is_current(&session) => {
                self.tool_line = Some(match title {
                    Some(title) => format!("{tool}: {title}"),
                    None => tool,
                });
            }
            BackendEvent::TextDelta { session, text } if self.is_current(&session) => {
                if self.own_turn {
                    self.stream_intro(&text);
                }
                if self.app.config.read().ui.stream_text {
                    let _ = self.app.handle.emit("progress", text);
                }
                return;
            }
            BackendEvent::PermissionAsked(request) if self.is_current(&request.session) => {
                let announcement = format!("I need your permission. {}", request.title);
                match self.voice_stream.take() {
                    // Finish the sentence being spoken, then ask.
                    Some(stream) => {
                        let spoken = sanitize::for_speech(&announcement, self.cfg().tts.max_spoken_chars);
                        stream.say(&spoken);
                        if let Some(intro) = &mut self.intro {
                            intro.stop();
                        }
                    }
                    None => self.speak(&announcement),
                }
                self.permission = Some(request);
                windows::show_panel(&self.app);
            }
            BackendEvent::PermissionReplied { session, id } if self.is_current(&session) => {
                if self.permission.as_ref().is_some_and(|p| p.id == id) {
                    self.permission = None;
                }
            }
            BackendEvent::SessionIdle { session, interrupted } if self.is_current(&session) => {
                self.finish_turn(interrupted).await;
            }
            BackendEvent::SessionError { session, message } if self.is_current(&session) => {
                self.intro = None;
                self.voice_stream = None;
                self.turn_active = false;
                self.tool_line = None;
                self.permission = None;
                if self.own_turn {
                    self.own_turn = false;
                    self.own_scheduled = false;
                    if let Some(last) = self.history.last_mut().filter(|e| e.pending) {
                        last.pending = false;
                        last.error = Some(message.clone());
                    }
                    self.fail(message);
                    if self.app.config.read().ui.panel_auto_show {
                        windows::show_panel(&self.app);
                    }
                }
                self.flush_queue().await;
            }
            // Work sessions that a Jarvis chat manages.
            BackendEvent::SessionIdle { session, interrupted: false } if !self.is_current(&session) => {
                self.on_work_done(&session, None).await;
            }
            BackendEvent::SessionError { session, message } if !self.is_current(&session) => {
                self.on_work_done(&session, Some(message)).await;
            }
            BackendEvent::PermissionAsked(request) if !self.is_current(&request.session) => {
                self.on_work_permission(request).await;
            }
            BackendEvent::PermissionReplied { id, .. } => self.on_permission_replied(&id),
            _ => return,
        }
        self.publish();
    }

    // ---- managed work sessions ------------------------------------------------

    /// The managing chat and the latest turn of a work session, when Jarvis started that turn. Turns the user
    /// started (in OpenChamber, say) are theirs to follow, so they return None.
    async fn jarvis_turn(&self, id: &str) -> Option<(SessionSummary, String, crate::backend::TurnInfo)> {
        let info = self.backend().get_session(id).await.ok().flatten()?;
        if info.is_jarvis_chat() {
            return None;
        }
        let chat = info.metadata.pointer("/jarvis/managedBy").and_then(serde_json::Value::as_str)?.to_string();
        let turn = match self.backend().turn_info(id).await {
            Ok(turn) => turn,
            Err(e) => {
                tracing::warn!("could not read the latest turn of {id}: {e:#}");
                return None;
            }
        };
        turn.from.is_some().then_some((info, chat, turn))
    }

    /// A managed session finished or failed a turn Jarvis gave it: notify, and tell the managing chat.
    async fn on_work_done(&mut self, id: &str, error: Option<String>) {
        let Some((info, chat, turn)) = self.jarvis_turn(id).await else { return };
        let title = info.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "a work session".to_string());
        let folder = info.directory.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let error = error.or_else(|| turn.error.clone());
        tracing::info!("managed session {id} {} ; telling chat {chat}", if error.is_some() { "failed" } else { "finished" });
        self.notes.add(Notification {
            id: 0,
            kind: if error.is_some() { Kind::Failed } else { Kind::Finished },
            session: id.to_string(),
            session_title: title.clone(),
            chat: chat.clone(),
            text: error.clone().unwrap_or_else(|| "finished".to_string()),
            summary: None,
            request: None,
            time: now_ms(),
            read: false,
        });
        let text = crate::work::update_text(id, &title, &folder, &turn, error.as_deref());
        let metadata = serde_json::json!({ "jarvis": { "workUpdate": true, "session": id } });
        self.send_work_update(&chat, text, metadata, Some(id)).await;
    }

    /// Hand a Jarvis chat a message from Jar-vis: a work update (`work` is the session whose notification gets
    /// Jarvis's answer) or a permission request (`work` None).
    async fn send_work_update(&mut self, chat: &str, text: String, metadata: serde_json::Value, work: Option<&str>) {
        if self.is_current(chat) {
            let headline = crate::work::update_headline(&text).unwrap_or("Work update").to_string();
            let item = Outgoing {
                text: headline,
                wire: Some(text),
                scheduled: false,
                metadata: Some(metadata),
                work: work.map(str::to_string),
                update: true,
            };
            if self.turn_active {
                self.queue.push_back(item);
            } else {
                self.send_now(item).await;
            }
            return;
        }
        // Another chat: OpenCode holds the message until that chat is free; report its answer when it comes.
        let Ok(Some(info)) = self.backend().get_session(chat).await else {
            tracing::warn!("the managing chat {chat} is gone; the update stays a notification");
            return;
        };
        let cfg = self.cfg();
        let own_agent = info.agent.as_ref().is_some_and(|a| personas::list(&cfg).iter().any(|p| &p.name == a));
        let wire = if own_agent {
            format!("{}{text}", personas::own_agent_prefix())
        } else {
            format!("{}{text}", personas::session_prefix(&cfg, !self.voice_sessions.contains(chat)))
        };
        match self.backend().send_prompt_with(&info.as_ref(), &wire, Some(&metadata), Some("queue")).await {
            Ok(()) => {
                self.voice_sessions.insert(chat.to_string());
                let title = info.title.as_deref().map(crate::backend::display_title).unwrap_or("another chat").to_string();
                self.background.insert(chat.to_string(), title);
                self.background_work.insert(chat.to_string(), work.map(str::to_string));
            }
            Err(e) => self.app.toast(ToastLevel::Error, format!("Could not tell Jarvis that a session finished: {e:#}")),
        }
    }

    /// A managed session asks for a permission during a turn Jarvis gave it. Depending on Settings → Work and the
    /// user's lists: rejected at once (never allow), the user's to answer (always ask, or the user decides), or
    /// handed to the managing Jarvis chat to decide.
    async fn on_work_permission(&mut self, request: PermissionRequest) {
        let Some((info, chat, _)) = self.jarvis_turn(&request.session).await else { return };
        let title = info.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "a work session".to_string());
        let rules = self.cfg().work;
        let rule = crate::work::permission_rule(&request, &rules);
        let note = |kind: Kind, text: String, request: Option<String>| Notification {
            id: 0,
            kind,
            session: info.id.clone(),
            session_title: title.clone(),
            chat: chat.clone(),
            text,
            summary: None,
            request,
            time: now_ms(),
            read: false,
        };
        match (rules.jarvis_decides(), rule) {
            (true, crate::work::Rule::NeverAllow(pattern)) => {
                if let Err(e) = self.backend().reply_permission(&info.as_ref(), &request.id, PermissionReply::Reject).await {
                    tracing::warn!("could not reject {}: {e:#}", request.id);
                    return;
                }
                tracing::info!("rejected {} in {} by the never-allow rule {pattern}", request.id, info.id);
                self.notes.add(note(Kind::Decision, format!("Rejected automatically (never allow: {pattern}): {}", request.title), None));
                self.speak(&format!("I rejected a request in {title}. It is on your never allow list."));
            }
            (true, crate::work::Rule::Free) => {
                let folder = info.directory.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let text = crate::work::permission_text(&info.id, &title, &folder, &request);
                let metadata = serde_json::json!({ "jarvis": { "permissionRequest": request.id, "session": info.id } });
                self.forwarded.insert(request.id.clone(), (info.id.clone(), title.clone(), chat.clone()));
                self.send_work_update(&chat, text, metadata, None).await;
            }
            (jarvis, rule) => {
                let why = match (&rule, jarvis) {
                    (crate::work::Rule::AlwaysAsk(p), true) => format!(" (always ask: {p})"),
                    _ => String::new(),
                };
                self.notes.add(note(Kind::Permission, format!("{}{why}", request.title), Some(request.id.clone())));
                self.speak(&format!("The session {title} needs your permission."));
            }
        }
    }

    /// A permission request was answered. If Jarvis decided it, show its decision and reason.
    fn on_permission_replied(&mut self, id: &str) {
        self.notes.resolve_permission(id);
        let Some((session, title, chat)) = self.forwarded.remove(id) else { return };
        let Some(d) = crate::work::find_decision(&crate::work::decisions_path(), id) else { return };
        let verb = if d.decision == "allow" { "Jarvis allowed" } else { "Jarvis rejected" };
        self.notes.add(Notification {
            id: 0,
            kind: Kind::Decision,
            session,
            session_title: title,
            chat,
            text: format!("{verb} a request: {}", d.reason),
            summary: None,
            request: None,
            time: now_ms(),
            read: false,
        });
    }

    /// Open the Work window at the notification's session.
    async fn open_notification(&mut self, id: u64) {
        self.notes.mark_read(Some(&[id]));
        let Some(n) = self.notes.items().into_iter().find(|n| n.id == id) else { return };
        windows::open_work(&self.app.handle, "managed", Some(&n.chat), Some(&n.session));
    }

    /// Speak and show the result of a scheduled prompt that ran in another session.
    async fn report_background(&mut self, session_id: &str, title: &str) {
        let Ok(Some(info)) = self.backend().get_session(session_id).await else { return };
        let work = self.background_work.remove(session_id);
        match self.backend().last_assistant_text(&info.as_ref()).await {
            // Jarvis answered a work update or a permission request in a chat that is not on screen.
            Ok(text) if work.is_some() => {
                let work = work.flatten();
                let answer = reply::split(&text, self.cfg().tts.max_spoken_chars);
                if let Some(work) = &work {
                    self.notes.set_summary(work, &answer.summary);
                }
                self.speak(&answer.summary);
            }
            Ok(text) => {
                // Answers to scheduled prompts may not schedule more.
                let (text, _) = schedule::extract(&text);
                let answer = reply::split(&text, self.cfg().tts.max_spoken_chars);
                self.app.toast(ToastLevel::Info, format!("Scheduled task in \"{title}\": {}", answer.summary));
                self.speak(&format!("Scheduled task in {title}. {}", answer.summary));
            }
            Err(e) => self.app.toast(ToastLevel::Error, format!("The scheduled task in \"{title}\" gave no answer: {e:#}")),
        }
    }

    async fn finish_turn(&mut self, interrupted: bool) {
        let own = self.own_turn;
        let scheduled = self.own_scheduled;
        let work = self.own_work.take();
        self.turn_active = false;
        self.own_turn = false;
        self.own_scheduled = false;
        self.tool_line = None;
        self.permission = None;
        let Some(session) = self.current() else { return };

        if own {
            if interrupted {
                if let Some(last) = self.history.last_mut().filter(|e| e.pending) {
                    last.pending = false;
                    last.summary = "Stopped.".to_string();
                }
            } else {
                match self.backend().last_assistant_text(&session).await {
                    Ok(text) => {
                        self.show_answer(&text, scheduled);
                        if let (Some(work), Some(last)) = (&work, self.history.last()) {
                            self.notes.set_summary(work, &last.summary);
                        }
                    }
                    Err(e) => {
                        if let Some(last) = self.history.last_mut().filter(|e| e.pending) {
                            last.pending = false;
                            last.error = Some(format!("{e:#}"));
                        }
                        self.fail(format!("{e:#}"));
                    }
                }
            }
            // opencode names the session after the first turn.
            if let Ok(Some(info)) = self.backend().get_session(&session.id).await {
                if let Some(title) = &info.title {
                    self.schedule.set_title(&info.id, crate::backend::display_title(title));
                }
                self.session = Some(info);
            }
        } else {
            // A turn driven from another client: show it, but do not speak it.
            self.reload_history().await;
        }
        if let Some(sent) = self.turn_sent.take().filter(|_| own) {
            tracing::info!("turn finished {:.1} s after sending", sent.elapsed().as_secs_f32());
        }
        // Whatever was said plays to its end; nothing more is added.
        self.intro = None;
        self.voice_stream = None;
        self.flush_queue().await;
    }

    /// `scheduled` answers may not schedule further prompts, which would let a
    /// task multiply itself.
    fn show_answer(&mut self, text: &str, scheduled: bool) {
        let cfg = self.cfg();
        let (text, requests) = schedule::extract(text);
        if !scheduled {
            self.schedule_requests(requests);
        }
        let text = if text.is_empty() { "Scheduled.".to_string() } else { text };
        let answer = reply::split(&text, cfg.tts.max_spoken_chars);
        match self.history.last_mut().filter(|e| e.pending) {
            Some(last) => {
                last.pending = false;
                last.summary = answer.summary.clone();
                last.details = answer.details.clone();
            }
            None => self.history.push(Exchange {
                summary: answer.summary.clone(),
                details: answer.details.clone(),
                time: now_ms(),
                ..Default::default()
            }),
        }
        self.app.update_state(|s| {
            s.last_answer = Some(LastAnswer { summary: answer.summary.clone(), details: answer.details.clone() })
        });
        if cfg.ui.panel_auto_show {
            windows::show_panel(&self.app);
        }
        // The intro was spoken while it streamed in; otherwise speak it now.
        let streamed = self.intro.as_ref().is_some_and(|i| i.spoke());
        self.intro = None;
        self.voice_stream = None;
        if !streamed {
            self.speak(&answer.summary);
        }
    }

    async fn flush_queue(&mut self) {
        if self.turn_active || !self.connected {
            return;
        }
        if let Some(next) = self.queue.pop_front() {
            self.send_now(next).await;
        }
    }

    async fn abort(&mut self) {
        self.silence();
        self.queue.clear();
        if !self.turn_active {
            return;
        }
        if let Some(session) = self.current() {
            if let Err(e) = self.backend().abort(&session).await {
                self.fail(format!("Could not stop: {e:#}"));
            }
        }
    }

    async fn reply_permission(&mut self, id: Option<String>, reply: PermissionReply) {
        let Some(request) = self.permission.clone() else { return };
        if id.is_some_and(|id| id != request.id) {
            return;
        }
        let Some(session) = self.current() else { return };
        self.silence();
        match self.backend().reply_permission(&session, &request.id, reply).await {
            Ok(()) => self.permission = None,
            Err(e) if is_not_found(&e) => self.permission = None,
            Err(e) => self.fail(format!("Could not answer the permission request: {e:#}")),
        }
    }

    // ---- speech -------------------------------------------------------------

    /// Stop speaking now, and speak nothing more of the running turn's intro.
    fn silence(&mut self) {
        self.app.tts.stop();
        self.speaking = None;
        self.voice_stream = None;
        if let Some(intro) = &mut self.intro {
            intro.stop();
        }
    }

    /// Speak the intro's sentences as they complete, while the turn runs.
    fn stream_intro(&mut self, delta: &str) {
        let max_chars = self.cfg().tts.max_spoken_chars;
        if !self.cfg().audio.tts_enabled {
            return;
        }
        let sentences = self.intro.get_or_insert_with(|| reply::IntroStream::new(max_chars)).push(delta);
        for sentence in sentences {
            let spoken = sanitize::for_speech(&sentence, max_chars);
            if spoken.is_empty() {
                continue;
            }
            if self.voice_stream.is_none() {
                let Some((voice, speed)) = self.voice() else { return };
                let stream = self.app.tts.begin(voice, speed);
                if let Some(sent) = self.turn_sent {
                    tracing::info!("speaking the intro {:.1} s after sending, while the answer streams", sent.elapsed().as_secs_f32());
                }
                self.speaking = Some(stream.generation);
                self.voice_stream = Some(stream);
            }
            if let Some(stream) = &self.voice_stream {
                stream.say(&spoken);
            }
        }
    }

    /// The active personality's voice when installed, else the configured one, and the speed.
    fn voice(&self) -> Option<(crate::tts::VoiceSpec, f32)> {
        let cfg = self.cfg();
        let personality = personas::find(&cfg, &cfg.persona.active);
        let preferred = personality.as_ref().and_then(|p| p.voice.clone());
        let voice = preferred
            .and_then(|id| self.app.models.voice(&id).ok())
            .map(Ok)
            .unwrap_or_else(|| self.app.models.voice(&cfg.tts.voice));
        let voice = match voice {
            Ok(voice) => voice,
            Err(e) => {
                tracing::warn!("not speaking: {e:#}");
                return None;
            }
        };
        let speed = cfg.tts.speed * personality.and_then(|p| p.speed).unwrap_or(1.0);
        Some((voice, speed.clamp(0.5, 2.0)))
    }

    fn speak(&mut self, text: &str) {
        let cfg = self.cfg();
        if !cfg.audio.tts_enabled {
            return;
        }
        let spoken = sanitize::for_speech(text, cfg.tts.max_spoken_chars);
        if spoken.is_empty() {
            return;
        }
        // This replaces a streaming intro, so stop adding to it.
        self.voice_stream = None;
        if let Some(intro) = &mut self.intro {
            intro.stop();
        }
        let Some((voice, speed)) = self.voice() else { return };
        self.speaking = Some(self.app.tts.speak(&spoken, voice, speed));
    }

    fn replay_last(&mut self) {
        let last = self.app.state.lock().last_answer.clone();
        match last {
            Some(answer) if !answer.summary.is_empty() => self.speak(&answer.summary),
            _ => self.speak("There is nothing to repeat yet."),
        }
    }

    fn set_muted(&mut self, muted: bool) {
        {
            let mut cfg = self.app.config.write();
            if cfg.audio.tts_enabled == !muted {
                return;
            }
            cfg.audio.tts_enabled = !muted;
            if let Err(e) = crate::config::save(&cfg) {
                tracing::warn!("could not save config: {e:#}");
            }
            // An open Settings window must not write the old value back.
            let _ = self.app.handle.emit("config-changed", &*cfg);
        }
        if muted {
            // Muting frees the voice model as well as silencing it.
            self.silence();
            self.app.tts.unload();
        }
        windows::rebuild_tray_menu(&self.app);
    }

    /// Switch the current session to another model or thinking level. In the
    /// workspace the choice is also remembered for new sessions; an attached
    /// session is only switched.
    async fn set_model(&mut self, key: &str, variant: &str) {
        let Some(model) = ModelRef::parse(key) else {
            return self.app.toast(ToastLevel::Warn, format!("\"{key}\" is not a model"));
        };
        let model = model.with_variant(variant);
        let attached = self.app.state.lock().attached;
        if !attached {
            let mut cfg = self.app.config.write();
            cfg.opencode.model = model.key();
            cfg.opencode.variant = model.variant.clone().unwrap_or_default();
            if let Err(e) = crate::config::save(&cfg) {
                tracing::warn!("could not save config: {e:#}");
            }
            let _ = self.app.handle.emit("config-changed", &*cfg);
        }
        if let (Some(session), true) = (self.current(), self.connected) {
            match self.backend().set_model(&session, &model).await {
                Ok(()) => {
                    if let Ok(Some(info)) = self.backend().get_session(&session.id).await {
                        self.session = Some(info);
                    }
                }
                Err(e) => self.app.toast(ToastLevel::Error, format!("Could not switch model: {e:#}")),
            }
        }
        tracing::info!("model set to {} ({})", model.key(), model.variant.as_deref().unwrap_or("default thinking"));
    }

    // ---- config and personas ------------------------------------------------

    async fn sync_personas(&mut self, force_reload: bool) {
        let cfg = self.cfg();
        if !cfg.has_data_dir() {
            return;
        }
        let target = crate::backend::opencode::server::opencode_config_dir();
        let report = match tokio::task::spawn_blocking({
            let cfg = cfg.clone();
            move || personas::ensure_data_dir(&cfg.data_dir()).and_then(|_| personas::sync(&cfg, &target))
        })
        .await
        {
            Ok(Ok(report)) => report,
            Ok(Err(e)) => return self.app.toast(ToastLevel::Warn, format!("Could not sync personalities: {e:#}")),
            Err(e) => return tracing::error!("persona sync task failed: {e}"),
        };
        for warning in &report.warnings {
            self.app.toast(ToastLevel::Warn, warning.clone());
        }
        if !self.connected {
            return;
        }
        // opencode caches agents and skills per directory. Reload the projects folder
        // and the current session's folder when files changed, or when the active
        // personality is not registered there yet. Other folders pick the change up
        // when opencode next loads them.
        let mut dirs = vec![cfg.workspace_dir()];
        if let Some(current) = self.current() {
            if !dirs.iter().any(|d| same_dir(d, &current.directory)) {
                dirs.push(current.directory);
            }
        }
        for dir in dirs {
            let known = self.backend().list_agents(&dir).await.unwrap_or_default();
            let missing = report.agents.iter().any(|a| !known.contains(a));
            if !(report.changed || missing || force_reload) {
                continue;
            }
            let busy_here = self.turn_active && self.current().is_some_and(|s| same_dir(&s.directory, &dir));
            if busy_here {
                tracing::info!("skipping the opencode reload of {} while a turn is running", dir.display());
                continue;
            }
            match self.backend().reload(&dir).await {
                Ok(()) => tracing::info!("asked opencode to reload {}", dir.display()),
                Err(e) => tracing::warn!("could not reload opencode config: {e:#}"),
            }
        }
        windows::rebuild_tray_menu(&self.app);
    }

    async fn on_config_changed(&mut self, old: Config) {
        let cfg = self.cfg();
        if cfg.hotkey.key != old.hotkey.key && !self.app.hotkey.set_key(&cfg.hotkey.key) {
            self.app.toast(ToastLevel::Warn, format!("\"{}\" is not a known key", cfg.hotkey.key));
        }
        self.app.models.set_dir(cfg.models_dir());
        self.app.backend.reconfigure(cfg.opencode.clone());

        if !cfg.audio.tts_enabled && old.audio.tts_enabled {
            self.silence();
            self.app.tts.unload();
        }
        if cfg.stt.model != old.stt.model || cfg.models.dir != old.models.dir {
            self.app.stt.unload();
            self.preload_stt();
        }
        if cfg.data_dir != old.data_dir || cfg.opencode.workspace_dir != old.opencode.workspace_dir
            || cfg.memory.enabled != old.memory.enabled
        {
            // Also adds or removes the memory MCP server in opencode.
            self.sync_personas(true).await;
        }
        if cfg.memory.enabled != old.memory.enabled {
            self.app.memory_wake.notify_one();
        }
        if cfg.persona.active != old.persona.active {
            // The running session switches agent too, unless it belongs to another project.
            let attached = self.app.state.lock().attached;
            if let (Some(session), false, true) = (self.current(), attached, self.connected) {
                match self.backend().set_agent(&session, &cfg.persona.active).await {
                    Err(e) => self.app.toast(ToastLevel::Warn, format!("Could not switch personality: {e:#}")),
                    Ok(()) => {
                        if let Some(info) = &mut self.session { info.agent = Some(cfg.persona.active.clone()); }
                        self.voice_sessions.remove(&session.id);
                    }
                }
            }
        }
        windows::rebuild_tray_menu(&self.app);
    }
}

/// "in 60 minutes", "every 15 minutes", for the confirmation toast.
fn describe_when(task: &Task) -> String {
    let minutes = ((task.next_run - task.created) as f64 / 60_000.0).round().max(1.0) as i64;
    let delay = if minutes == 1 { "1 minute".to_string() } else { format!("{minutes} minutes") };
    match task.every_minutes {
        Some(every) => format!("every {} min, first in {delay}", every.round() as i64),
        None => format!("in {delay}"),
    }
}

/// Pair user messages with the answer that followed them. A turn can produce
/// several agent messages; the last one before the next user message wins.
pub fn exchanges_from(items: &[TranscriptItem], max_spoken_chars: usize) -> Vec<Exchange> {
    let mut out: Vec<Exchange> = Vec::new();
    for item in items {
        if item.user {
            let (text, scheduled) = schedule::display_text(&item.text);
            let (text, work_update) = match crate::work::update_headline(&text) {
                Some(headline) => (headline.to_string(), true),
                None => (text, false),
            };
            out.push(Exchange { transcript: text, scheduled, work_update, time: item.time, ..Default::default() });
        } else {
            let (text, _) = schedule::extract(&item.text);
            if text.is_empty() {
                continue;
            }
            let answer = reply::split(&text, max_spoken_chars);
            if out.is_empty() {
                out.push(Exchange { time: item.time, ..Default::default() });
            }
            let last = out.last_mut().expect("just ensured");
            last.summary = answer.summary;
            last.details = answer.details;
        }
    }
    if out.len() > MAX_HISTORY {
        out.drain(..out.len() - MAX_HISTORY);
    }
    out
}

/// Compare two directories ignoring separators, case (on Windows) and trailing slashes.
pub fn same_dir(a: &std::path::Path, b: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| {
        let s = p.to_string_lossy().replace('\\', "/");
        let s = s.trim_end_matches('/').to_string();
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s
        }
    };
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::{exchanges_from, same_dir};
    use crate::backend::TranscriptItem;
    use std::path::Path;

    #[test]
    fn work_updates_show_their_headline_in_history() {
        let turn = crate::backend::TurnInfo { from: Some("ses_chat".into()), reply: Some("Saved docs.md.".into()), error: None };
        let update = crate::work::update_text("ses_w", "read the docs", "bug-123", &turn, None);
        let wire = format!("{}{update}", crate::personas::own_agent_prefix());
        let items = vec![
            TranscriptItem { user: true, text: wire, time: 1 },
            TranscriptItem { user: false, text: "The docs session finished: retries are per client.".into(), time: 2 },
            TranscriptItem { user: true, text: "thanks".into(), time: 3 },
        ];
        let history = exchanges_from(&items, 200);
        assert_eq!(history[0].transcript, "Work update: \"read the docs\" in bug-123 finished.");
        assert!(history[0].work_update);
        assert_eq!(history[0].summary, "The docs session finished: retries are per client.");
        assert!(!history[1].work_update);
    }

    #[test]
    fn history_is_rebuilt_from_a_transcript() {
        let item = |user: bool, text: &str, time: i64| TranscriptItem { user, text: text.to_string(), time };
        let items = vec![
            item(true, "what is two plus two", 1),
            item(false, "Let me think.", 2),
            item(false, "Four.\n---\nBecause 2 + 2 = 4.", 3),
            item(true, "[scheduled task: the user is not typing this now.]\n\nCheck the service", 4),
            item(false, "It is running.\n\n```jarvis-schedule\n{\"prompt\":\"x\",\"in_minutes\":5}\n```", 5),
            item(true, "still there?", 6),
        ];
        let history = exchanges_from(&items, 400);
        assert_eq!(history.len(), 3);
        assert_eq!((history[0].transcript.as_str(), history[0].summary.as_str()), ("what is two plus two", "Four."));
        assert_eq!(history[0].details, "Because 2 + 2 = 4.");
        assert!(!history[0].scheduled);
        assert_eq!((history[1].transcript.as_str(), history[1].summary.as_str()), ("Check the service", "It is running."));
        assert!(history[1].scheduled);
        assert_eq!((history[2].transcript.as_str(), history[2].summary.as_str()), ("still there?", ""));
    }

    #[test]
    fn same_dir_ignores_separators() {
        assert!(same_dir(Path::new("C:/workspace/demo/sessions"), Path::new("C:\\workspace\\demo\\sessions\\")));
        assert!(!same_dir(Path::new("/a/b"), Path::new("/a/c")));
    }
}
