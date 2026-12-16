// These mirror the Rust serde structs in src-tauri/src (app.rs, backend/mod.rs,
// models/mod.rs, personas.rs). IPC structs are camelCase; `Config` keeps the
// snake_case keys of config.toml.

export type PetState =
  | "offline"
  | "idle"
  | "listening"
  | "transcribing"
  | "sending"
  | "working"
  | "permission"
  | "speaking"
  | "error";

export interface BackendInfo {
  version: string;
  url: string;
}

export interface SessionView {
  agent: string | null;
  id: string;
  title: string | null;
  directory: string;
  mode: "workspace" | "attached";
  project: string;
}

export interface Exchange {
  transcript: string;
  summary: string;
  details: string;
  pending: boolean;
  /** The prompt came from the scheduler. */
  scheduled: boolean;
  /** The prompt is a work update Jar-vis sent about a managed session. */
  workUpdate: boolean;
  error: string | null;
  time: number;
}

export interface PermissionRequest {
  id: string;
  session: string;
  kind: string;
  title: string;
  patterns: string[];
}

export type PermissionReply = "once" | "always" | "reject";

export interface Snapshot {
  state: PetState;
  detail: string | null;
  muted: boolean;
  backend: BackendInfo | null;
  session: SessionView | null;
  history: Exchange[];
  permission: PermissionRequest | null;
  queued: number;
  /** Scheduled prompts of every session, soonest first. */
  tasks: ScheduledTask[];
  /** Notifications about managed work sessions, newest first. */
  notifications: WorkNotification[];
  unread: number;
  /** The OpenCode agent Jar-vis talks to (`jarvis`). */
  personality: string;
  /** `provider/id` of the model the next turn runs on. */
  model: string | null;
  /** Its thinking level (opencode model variant), when one was chosen. */
  variant: string | null;
  pet: string;
  hotkey: string;
  hotkeyListening: boolean;
  sleepAfterMinutes: number;
  petMicButton: boolean;
  streamText: boolean;
  wizardDone: boolean;
}

export type WorkStatus = "working" | "waiting for permission" | "idle" | "failed" | "stopped";
export type WorkScope = "chat" | "managed" | "all";

/** A work session in the Work window's list. */
export interface WorkSession {
  id: string;
  title: string;
  folder: string;
  agent: string | null;
  model: string | null;
  status: WorkStatus;
  /** Milliseconds since the Unix epoch. */
  updated: number;
  created: number;
  managerId: string | null;
  managerTitle: string | null;
}

export interface WorkMessage {
  /** `user` typed it, `jarvis` sent it, `work update` came from Jar-vis, `agent` answered. */
  from: "user" | "jarvis" | "work update" | "agent";
  time: number;
  text?: string;
  tools?: string[];
  error?: string;
}

export interface WorkDetail {
  id: string;
  title: string;
  folder: string;
  agent: string | null;
  model: string | null;
  status: WorkStatus;
  managerId: string | null;
  pendingPermissions: { id: string; title: string }[];
  messages: WorkMessage[];
}

export interface WorkFocus {
  scope: WorkScope;
  chat: string | null;
  session: string | null;
}

/** One line of Jar-vis's own log (Settings → Logs). */
export interface LogEntry {
  time: string;
  level: "error" | "warn" | "info" | "debug" | "trace";
  source: string;
  text: string;
}

export interface WorkNotification {
  id: number;
  kind: "finished" | "failed" | "permission" | "decision";
  /** The work session it is about. */
  session: string;
  sessionTitle: string;
  /** The Jarvis chat that manages the session. */
  chat: string;
  text: string;
  /** Jarvis's short summary, once it answered the work update. */
  summary: string | null;
  request: string | null;
  time: number;
  read: boolean;
}

export interface ScheduledTask {
  id: string;
  session: { id: string; directory: string };
  sessionTitle: string | null;
  prompt: string;
  /** Milliseconds since the Unix epoch. */
  created: number;
  nextRun: number;
  /** Set for repeating tasks. */
  everyMinutes: number | null;
  runs: number;
  maxRuns: number | null;
  expires: number | null;
}

export interface Toast {
  level: "info" | "warn" | "error";
  text: string;
}

export interface Config {
  /** The Jar-vis data folder. Change it with `api.setDataDir`, not by saving the config. */
  data_dir: string;
  /** v1 home folder, kept only until it has been migrated. */
  home?: string;
  wizard_done: boolean;
  hotkey: { key: string; cancel_on_chord: boolean; suppress: boolean };
  audio: { input_device: string; tts_enabled: boolean };
  stt: {
    model: string;
    preload: boolean;
    unload_after_idle_minutes: number;
    min_seconds: number;
    max_seconds: number;
    vocabulary: string;
  };
  tts: { voice: string; speed: number; max_spoken_chars: number; unload_after_idle_minutes: number };
  opencode: {
    url: string;
    autostart: boolean;
    stop_on_exit: boolean;
    binary: string;
    username: string;
    password: string;
    workspace_dir: string;
    agent: string;
    model: string;
    variant: string;
  };
  persona: { pet: string };
  attach: { override_agent: string };
  openchamber: { url: string; app_path: string };
  commands: {
    wake_word: string;
    new_session: string[];
    stop: string[];
    mute: string[];
    unmute: string[];
    repeat: string[];
  };
  ui: {
    panel_auto_show: boolean;
    panel_auto_hide_seconds: number;
    stream_text: boolean;
    sleep_after_minutes: number;
    pet_mic_button: boolean;
  };
  models: { dir: string };
  memory: { enabled: boolean };
  /** Work sessions Jarvis manages: who answers their permission requests, and the lists Jarvis cannot override. */
  work: { permissions: "me" | "jarvis"; never_allow: string[]; always_ask: string[] };
  log: { level: string };
}

/** Long-term memory (Postgres + knowledge service in Docker). */
export type MemoryStatus =
  | { state: "off" }
  | { state: "noDocker"; detail: string }
  | { state: "noImage" }
  | { state: "starting"; detail: string }
  | { state: "running"; search: "hybrid" | "keyword" }
  | { state: "error"; detail: string };

/** A remembered fact, as Settings → Memory lists it. */
export interface Fact {
  key: string;
  text: string;
  tags: string[];
  updatedAt: string;
}

export interface Facts {
  facts: Fact[];
  /** All facts in memory; null for a search. */
  total: number | null;
}

export interface ModelStatus {
  id: string;
  kind: "stt" | "tts";
  engine: string;
  display: string;
  sizeMb: number;
  ramMbEst: number;
  license: string;
  installed: boolean;
  downloading: boolean;
}

export interface DownloadProgress {
  modelId: string;
  bytes: number;
  total: number;
  done: boolean;
  error: string | null;
}


export interface PetAnimation {
  /** A data URL. */
  src: string;
  frames?: number;
  fps?: number;
  loop?: boolean;
  micLevel?: boolean;
}

export interface PetSkin {
  name: string;
  size: number;
  states: Record<string, PetAnimation>;
}

export interface AgentModel {
  /** `provider/id`. */
  key: string;
  name: string;
  provider: string;
  /** Thinking levels the model offers, such as low, medium, high. Often empty. */
  variants: string[];
}

export interface ProjectRef {
  id: string;
  name: string;
  directory: string;
}

export interface SessionSummary {
  id: string;
  title: string | null;
  directory: string;
  agent: string | null;
  updated: number;
}

export interface ConnectionInfo {
  connected: boolean;
  info: BackendInfo | null;
  binary: string | null;
  error: string | null;
}

export interface WizardInfo {
  suggestedDataDir: string;
  suggestedProjectsDir: string;
  defaultHotkey: string;
  platform: string;
  accessibility: boolean;
  devBuild: boolean;
}

export type OpenTarget = "web" | "tui" | "openchamber" | "copy";
