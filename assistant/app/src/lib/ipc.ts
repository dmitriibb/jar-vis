// Typed wrappers around the Tauri commands in src-tauri/src/ipc.rs.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AgentModel,
  Config,
  ConnectionInfo,
  DownloadProgress,
  Fact,
  Facts,
  MemoryStatus,
  ModelStatus,
  OpenTarget,
  PermissionReply,
  Personality,
  PetSkin,
  SessionSummary,
  Snapshot,
  Toast,
  WizardInfo,
  WorkDetail,
  WorkFocus,
  WorkScope,
  WorkSession,
} from "./types";

export const api = {
  getSnapshot: () => invoke<Snapshot>("get_snapshot"),
  getConfig: () => invoke<Config>("get_config"),
  saveConfig: (config: Config) => invoke<Config>("save_config", { config }),
  resetConfig: () => invoke<Config>("reset_config"),
  /** `use` switches to the folder; `move` copies the current data folder there first. */
  setDataDir: (path: string, mode: "use" | "move") => invoke<Config>("set_data_dir", { path, mode }),
  setPersonality: (name: string) => invoke<void>("set_personality", { name }),
  setMuted: (muted: boolean) => invoke<void>("set_muted", { muted }),
  listAgentModels: () => invoke<AgentModel[]>("list_agent_models"),
  listSessionAgents: () => invoke<string[]>("list_session_agents"),
  setSessionAgent: (agent: string) => invoke<void>("set_session_agent", { agent }),
  setModel: (model: string, variant: string | null = null) => invoke<void>("set_model", { model, variant }),

  sendText: (text: string) => invoke<void>("send_text", { text }),
  petPttDown: (source: "secondary" | "mic_button") => invoke<void>("pet_ptt_down", { source }),
  petPttUp: (source: "secondary" | "mic_button") => invoke<void>("pet_ptt_up", { source }),
  newSession: (directory: string | null = null) => invoke<void>("new_session", { directory }),
  abort: () => invoke<void>("abort"),
  replyPermission: (id: string, reply: PermissionReply) => invoke<void>("reply_permission", { id, reply }),
  replayLast: () => invoke<void>("replay_last"),
  cancelTask: (id: string) => invoke<void>("cancel_task", { id }),
  /** Mark notifications read; no ids marks all. */
  notificationsRead: (ids: number[] | null = null) => invoke<void>("notifications_read", { ids }),
  openNotification: (id: number) => invoke<void>("open_notification", { id }),
  clearNotifications: () => invoke<void>("clear_notifications"),

  /** Jarvis chats of every folder, titles without the "jarvis - " prefix. */
  listChats: () => invoke<SessionSummary[]>("list_chats"),
  attach: (sessionId: string, directory: string) => invoke<void>("attach", { sessionId, directory }),
  detach: () => invoke<void>("detach"),
  openSessionIn: (target: OpenTarget) => invoke<void>("open_session_in", { target }),

  listModels: () => invoke<ModelStatus[]>("list_models"),
  downloadModel: (id: string) => invoke<void>("download_model", { id }),
  cancelDownload: (id: string) => invoke<void>("cancel_download", { id }),
  deleteModel: (id: string) => invoke<void>("delete_model", { id }),
  previewVoice: (id: string) => invoke<void>("preview_voice", { id }),

  startHotkeyCapture: () => invoke<string>("start_hotkey_capture"),
  cancelHotkeyCapture: () => invoke<void>("cancel_hotkey_capture"),
  listInputDevices: () => invoke<string[]>("list_input_devices"),

  listPersonalities: () => invoke<Personality[]>("list_personalities"),
  listPets: () => invoke<string[]>("list_pets"),
  getPet: (name: string) => invoke<PetSkin | null>("get_pet", { name }),
  resyncPersonas: () => invoke<void>("resync_personas"),

  togglePanel: () => invoke<void>("toggle_panel"),
  hidePanel: () => invoke<void>("hide_panel"),
  panelFocus: (focus: boolean) => invoke<void>("panel_focus", { focus }),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  petMenu: () => invoke<void>("pet_menu"),
  openSettings: (tab?: string) => invoke<void>("open_settings", { tab }),
  openPath: (what: "logs" | "config" | "data" | "memory") => invoke<void>("open_path", { what }),
  memoryStatus: () => invoke<MemoryStatus>("memory_status"),
  restartMemory: () => invoke<void>("restart_memory"),
  memoryFacts: (query: string) => invoke<Facts>("memory_facts", { query }),
  memoryForget: (key: string) => invoke<boolean>("memory_forget", { key }),
  memoryUpdate: (key: string, text: string, tags: string[]) => invoke<Fact>("memory_update", { key, text, tags }),

  connectionTest: () => invoke<ConnectionInfo>("connection_test"),
  wizardInfo: () => invoke<WizardInfo>("wizard_info"),

  /** Work sessions: those `chat` manages, all managed ones, or all recent ones. */
  workList: (scope: WorkScope, chat: string | null = null) =>
    invoke<{ sessions: WorkSession[] }>("work_list", { scope, chat }).then((r) => r.sessions),
  workRead: (id: string) => invoke<WorkDetail>("work_read", { id }),
  workSend: (id: string, text: string) => invoke<{ note: string }>("work_send", { id, text }),
  workStop: (id: string) => invoke<{ note: string }>("work_stop", { id }),
  workWatch: (id: string, chat: string, on: boolean) => invoke<void>("work_watch", { id, chat, on }),
  workPermission: (session: string, directory: string, request: string, reply: PermissionReply) =>
    invoke<void>("work_permission", { session, directory, request, reply }),
  workOpenIn: (id: string, directory: string, target: OpenTarget) => invoke<void>("work_open_in", { id, directory, target }),
  openWork: (scope: WorkScope, chat: string | null = null, session: string | null = null) =>
    invoke<void>("open_work", { scope, chat, session }),
  openAccessibilitySettings: () => invoke<void>("open_accessibility_settings"),
};

export const on = {
  snapshot: (cb: (s: Snapshot) => void): Promise<UnlistenFn> => listen<Snapshot>("snapshot", (e) => cb(e.payload)),
  micLevel: (cb: (rms: number) => void): Promise<UnlistenFn> => listen<number>("mic-level", (e) => cb(e.payload)),
  progress: (cb: (text: string) => void): Promise<UnlistenFn> => listen<string>("progress", (e) => cb(e.payload)),
  toast: (cb: (t: Toast) => void): Promise<UnlistenFn> => listen<Toast>("toast", (e) => cb(e.payload)),
  download: (cb: (p: DownloadProgress) => void): Promise<UnlistenFn> =>
    listen<DownloadProgress>("download-progress", (e) => cb(e.payload)),
  configChanged: (cb: (c: Config) => void): Promise<UnlistenFn> => listen<Config>("config-changed", (e) => cb(e.payload)),
  memoryStatus: (cb: (s: MemoryStatus) => void): Promise<UnlistenFn> => listen<MemoryStatus>("memory-status", (e) => cb(e.payload)),
  settingsTab: (cb: (tab: string) => void): Promise<UnlistenFn> => listen<string>("settings-tab", (e) => cb(e.payload)),
  workFocus: (cb: (f: WorkFocus) => void): Promise<UnlistenFn> => listen<WorkFocus>("work-focus", (e) => cb(e.payload)),
};

const KEY_LABELS: Record<string, string> = {
  ControlRight: "Right Ctrl",
  ControlLeft: "Left Ctrl",
  MetaRight: "Right ⌘ / Win",
  MetaLeft: "Left ⌘ / Win",
  ShiftRight: "Right Shift",
  ShiftLeft: "Left Shift",
  Alt: "Left Alt",
  AltGr: "Right Alt (AltGr)",
  Return: "Enter",
  BackQuote: "Backquote",
};

/** Human label for an rdev key name, e.g. `ControlRight` -> `Right Ctrl`. */
export function keyLabel(name: string): string {
  if (!name) return "not set";
  if (KEY_LABELS[name]) return KEY_LABELS[name];
  return name.replace(/^Key([A-Z])$/, "$1").replace(/^Num(\d)$/, "$1").replace(/^Kp/, "Numpad ");
}

/** Keys that type characters on some layouts and so make poor push-to-talk keys. */
export function isRiskyKey(name: string): boolean {
  return name === "AltGr" || name === "Alt" || /^Key[A-Z]$/.test(name) || /^Num\d$/.test(name) || name === "Space";
}
