// Browser preview for UI work: `npm run dev`, then open /pet.html, /panel.html or
// /settings.html in a normal browser. Loaded only in dev builds outside Tauri.
// Drive it from the console, e.g. `jarvisMock.set({ state: "working", detail: "bash: npm test" })`.

import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { Config, ModelStatus, Snapshot } from "./types";

const now = Date.now();

const mockWork = [
  { id: "ses_w2", title: "fix the flaky retry test", folder: "C:/workspace/bug-123", agent: "build", model: "anthropic/claude-opus-5-5", status: "waiting for permission", updated: now - 30_000, created: now - 30_000 - 600_000, managerId: "ses_mock123", managerTitle: "Checking the build" },
  { id: "ses_w1", title: "read the retry docs", folder: "C:/workspace/bug-123", agent: "build", model: "openai/gpt-6-luna", status: "idle", updated: now - 120_000, created: now - 120_000 - 600_000, managerId: "ses_mock123", managerTitle: "Checking the build" },
  { id: "ses_w3", title: "deploy check for order-service", folder: "C:/workspace/order-service", agent: "build", model: "openai/gpt-6-luna", status: "working", updated: now - 10_000, created: now - 10_000 - 600_000, managerId: "ses_mock456", managerTitle: "investigating bug 123" },
  { id: "ses_w0", title: "my own refactoring", folder: "C:/workspace/billing-service", agent: "plan", model: null, status: "idle", updated: now - 7_200_000, created: now - 7_200_000 - 600_000, managerId: null, managerTitle: null },
];

let snapshot: Snapshot = {
  state: "idle",
  detail: null,
  muted: false,
  backend: { version: "2.0.26", url: "http://127.0.0.1:49374" },
  session: { id: "ses_mock123", title: "Checking the build", directory: "C:/workspace/demo/sessions", mode: "workspace", project: "sessions", agent: "build" },
  history: [
    { transcript: "what's two plus two", summary: "Four.", details: "", pending: false, scheduled: false, workUpdate: false, error: null, time: now - 300_000 },
    {
      transcript: 'Work update: "read the retry docs" in bug-123 finished.',
      summary: "The docs session finished: retries are configured per client, not globally. Next I am asking it to save that into retry-notes.md.",
      details: "",
      pending: false,
      scheduled: false,
      workUpdate: true,
      error: null,
      time: now - 120_000,
    },
    {
      transcript: "run the tests and tell me what failed",
      summary: "All 60 tests pass. Nothing failed.",
      details: "## Details\n\n- `cargo test --lib`: **60 passed**\n- Took 0.07 s\n\n```bash\ncargo test --lib\n```",
      pending: false,
      scheduled: true,
      workUpdate: false,
      error: null,
      time: now - 60_000,
    },
  ],
  permission: null,
  queued: 0,
  notifications: [
    { id: 3, kind: "permission", session: "ses_w2", sessionTitle: "fix the flaky retry test", chat: "ses_mock123", text: "bash: git push origin fix/retry", summary: null, request: "per_1", time: now - 30_000, read: false },
    { id: 2, kind: "finished", session: "ses_w1", sessionTitle: "read the retry docs", chat: "ses_mock123", text: "finished", summary: "Retries are configured per client, not globally.", request: null, time: now - 120_000, read: false },
    { id: 1, kind: "failed", session: "ses_w0", sessionTitle: "check the deployment", chat: "ses_mock456", text: "provider.transport: rate limited", summary: null, request: null, time: now - 3_600_000, read: true },
  ],
  unread: 2,
  tasks: [
    {
      id: "task_1",
      session: { id: "ses_mock123", directory: "C:/workspace/demo/sessions" },
      sessionTitle: "Checking the build",
      prompt: "Check whether the payment service is running and report its status.",
      created: now - 600_000,
      nextRun: now + 12 * 60_000,
      everyMinutes: 15,
      runs: 2,
      maxRuns: null,
      expires: now + 86_400_000,
    },
    {
      id: "task_2",
      session: { id: "ses_mock456", directory: "C:/workspace/demo/sessions" },
      sessionTitle: "Deploy watch",
      prompt: "Check if the deploy finished.",
      created: now - 60_000,
      nextRun: now + 58 * 60_000,
      everyMinutes: null,
      runs: 0,
      maxRuns: null,
      expires: null,
    },
  ],
  personality: "jarvis",
  model: "openai/gpt-6.1-sol",
  variant: "low",
  pet: "default",
  hotkey: "ControlRight",
  hotkeyListening: true,
  sleepAfterMinutes: 10,
  petMicButton: false,
  streamText: false,
  wizardDone: true,
};

let config: Config = {
  data_dir: "C:/workspace/jar-vis",
  wizard_done: true,
  hotkey: { key: "ControlRight", cancel_on_chord: true, suppress: false },
  audio: { input_device: "", tts_enabled: true },
  stt: { model: "parakeet-tdt-0.6b-v2-int8", preload: true, unload_after_idle_minutes: 0, min_seconds: 0.35, max_seconds: 120, vocabulary: "opencode, Tauri, Rust" },
  tts: { voice: "piper-en_US-lessac-medium", speed: 1, max_spoken_chars: 400, unload_after_idle_minutes: 30 },
  opencode: { url: "", autostart: true, stop_on_exit: false, binary: "", username: "opencode", password: "", workspace_dir: "C:/workspace", model: "", agent: "", variant: "" },
  persona: { pet: "default" },
  attach: { override_agent: "" },
  openchamber: { url: "", app_path: "" },
  commands: { wake_word: "jarvis", new_session: [], stop: [], mute: [], unmute: [], repeat: [] },
  ui: { panel_auto_show: true, panel_auto_hide_seconds: 0, stream_text: false, sleep_after_minutes: 10, pet_mic_button: false },
  models: { dir: "" },
  memory: { enabled: true },
  work: { permissions: "me", never_allow: ["git push --force*", "git push -f*", "git push *--force*", "rm -rf *", "Remove-Item * -Recurse*"], always_ask: ["external_directory"] },
  log: { level: "info" },
};

const model = (
  id: string,
  kind: "stt" | "tts",
  display: string,
  sizeMb: number,
  installed: boolean,
  engine = kind === "stt" ? "whisper" : "piper",
): ModelStatus => ({
  id,
  kind,
  engine,
  display,
  sizeMb,
  ramMbEst: sizeMb * 2,
  license: "MIT",
  installed,
  downloading: false,
});

const models = [
  model("parakeet-tdt-0.6b-v2-int8", "stt", "Parakeet TDT 0.6B (default: accurate, about 0.15 s per answer)", 482, true, "parakeet"),
  model("parakeet-tdt-110m-int8", "stt", "Parakeet TDT 110M (light and very fast)", 108, false, "parakeet"),
  model("base.en-q5_1", "stt", "Whisper base.en", 60, true),
  model("small.en-q5_1", "stt", "Whisper small.en", 190, false),
  model("piper-en_US-lessac-medium", "tts", "Lessac (US, default)", 67, true),
  model("piper-en_GB-alan-medium", "tts", "Alan (British)", 67, false),
];

function set(patch: Partial<Snapshot>) {
  snapshot = { ...snapshot, ...patch };
  emit("snapshot", snapshot);
}

export function install() {
  mockWindows("main");
  mockIPC(
    (cmd, payload) => {
      const args = (payload ?? {}) as Record<string, unknown>;
      switch (cmd) {
        case "get_snapshot":
          return snapshot;
        case "get_config":
          return config;
        case "save_config":
          config = { ...(args.config as Config), data_dir: config.data_dir };
          set({ petMicButton: config.ui.pet_mic_button });
          return config;
        case "set_data_dir":
          config = { ...config, data_dir: String(args.path), home: undefined };
          return config;
        case "pet_ptt_down":
          set({ state: "listening" });
          return;
        case "pet_ptt_up":
          set({ state: "transcribing" });
          return;
        case "set_muted":
          return set({ muted: args.muted as boolean });
        case "read_logs": {
          const logs = [
            { time: "2026-12-16T09:12:03.120000Z", level: "warn", source: "backend::opencode", text: "opencode event stream ended: error decoding response body" },
            { time: "2026-12-16T09:10:41.004000Z", level: "info", source: "memory", text: "memory: Running" },
            { time: "2026-12-15T18:02:11.500000Z", level: "error", source: "orchestrator", text: "Could not switch model: the model is not available\n  caused by: unknown provider" },
          ];
          return args.all ? logs : logs.filter((l) => l.level !== "info");
        }
        case "work_list": {
          const all = mockWork.filter((w) => args.scope === "all" || w.managerId);
          return { sessions: args.scope === "chat" ? all.filter((w) => w.managerId === args.chat) : all };
        }
        case "work_read": {
          const w = mockWork.find((x) => x.id === args.id);
          if (!w) {
            return {
              id: args.id, title: "Checking the build", folder: "C:/workspace", agent: "jarvis", model: "openai/gpt-6-luna", status: "idle", managerId: null, pendingPermissions: [],
              messages: [
                { from: "user", time: now - 700_000, text: "check how retries work, save it to a file, then have Opus fix the flaky test" },
                { from: "agent", time: now - 690_000, text: "Plan: 1. Luna reads the retry docs. 2. It saves retry-notes.md. 3. Opus fixes the flaky test. Starting step 1." },
                { from: "work update", time: now - 120_000, text: 'Work update: "read the retry docs" in bug-123 finished.' },
                { from: "agent", time: now - 110_000, text: "The docs session finished: retries are per client. Starting the Opus session to fix the test." },
              ],
            };
          }
          return {
            ...w,
            pendingPermissions: w.status === "waiting for permission" ? [{ id: "per_1", title: "bash: git push origin fix/retry" }] : [],
            messages: [
              { from: "jarvis", time: now - 600_000, text: "Read the retry documentation in docs/ and summarize how retries are configured." },
              { from: "agent", time: now - 590_000, tools: ["read: docs/retries.md", "grep: maxRetries"] },
              { from: "agent", time: now - 560_000, text: "Retries are configured per client in `ClientConfig.retry`, not globally. The default is 3 attempts with exponential backoff." },
              { from: "user", time: now - 300_000, text: "also check the billing client" },
              { from: "agent", time: now - 200_000, tools: ["bash: git push origin fix/retry"] },
            ],
          };
        }
        case "work_send":
        case "work_stop":
          return { note: "ok" };
        case "work_watch":
        case "work_permission":
        case "work_open_in":
        case "open_work":
          return;
        case "notifications_read": {
          const ids = args.ids as number[] | null;
          const notifications = snapshot.notifications.map((n) => (!ids || ids.includes(n.id) ? { ...n, read: true } : n));
          return set({ notifications, unread: notifications.filter((n) => !n.read).length });
        }
        case "open_notification": {
          const notifications = snapshot.notifications.map((n) => (n.id === args.id ? { ...n, read: true } : n));
          return set({ notifications, unread: notifications.filter((n) => !n.read).length });
        }
        case "clear_notifications":
          return set({ notifications: [], unread: 0 });
        case "cancel_task":
          return set({ tasks: snapshot.tasks.filter((t) => t.id !== args.id) });
        case "attach":
          return set({
            session: { ...snapshot.session!, id: String(args.sessionId), title: "Deploy watch" },
            history: [],
          });
        case "copy_text":
          console.debug("[mock] copied", args.text);
          return;
        case "list_session_agents": return ["build", "plan", "jarvis"];
        case "set_session_agent":
          if (snapshot.session) snapshot.session.agent = String(args.agent);
          set({ session: snapshot.session });
          return;
        case "list_agent_models":
          return [
            { key: "openai/gpt-6.1-sol", name: "GPT-6.1 Sol", provider: "openai", variants: ["none", "low", "medium", "high", "xhigh"] },
            { key: "openai/gpt-6-luna", name: "GPT-6 Luna", provider: "openai", variants: ["none", "low", "medium", "high", "xhigh", "max"] },
            { key: "openai/gpt-5.4-mini", name: "GPT-5.4 mini", provider: "openai", variants: [] },
            { key: "anthropic/claude-sonnet-5-5", name: "Claude Sonnet 5.5", provider: "anthropic", variants: ["high", "max"] },
          ];
        case "set_model":
          return set({ model: args.model as string, variant: (args.variant as string) || null });
        case "list_models":
          return models;
        case "list_input_devices":
          return ["Microphone (USB Audio)", "Headset (Bluetooth)"];
        case "list_pets":
          return ["default"];
        case "get_pet":
          return null;
        case "list_chats":
          return [
            { id: "ses_mock123", title: "Checking the build", directory: "C:/workspace", agent: "jarvis", updated: now - 60_000 },
            { id: "ses_mock456", title: "investigating bug 123", directory: "C:/workspace", agent: "jarvis", updated: now - 7_200_000 },
          ];
        case "wizard_info":
          return { suggestedDataDir: "C:/workspace/jar-vis", suggestedProjectsDir: "C:/workspace", defaultHotkey: "ControlRight", platform: "windows", accessibility: true, devBuild: true };
        case "connection_test":
          return { connected: true, info: snapshot.backend, binary: "C:/tools/opencode.cmd", error: null };
        case "send_text":
          set({
            state: "working",
            detail: "bash: npm test",
            history: [...snapshot.history, { transcript: String(args.text), summary: "", details: "", pending: true, scheduled: false, workUpdate: false, error: null, time: Date.now() }],
          });
          return;
        case "memory_status":
          return { state: "running", search: "hybrid" };
        case "restart_memory":
          return;
        case "memory_facts": {
          const all = [
            { key: "standup-time", text: "The daily standup is at 09:30.", tags: [], updatedAt: "2026-12-12 09:00:00+00" },
            { key: "billing-owner", text: "Team Atlas owns the billing-service.", tags: ["team"], updatedAt: "2026-11-02 14:00:00+00" },
          ];
          const q = String(args.query ?? "").toLowerCase();
          return q ? { facts: all.filter((f) => f.text.toLowerCase().includes(q)), total: null } : { facts: all, total: all.length };
        }
        case "memory_forget":
          return true;
        case "memory_update":
          return { key: args.key, text: String(args.text).trim(), tags: args.tags, updatedAt: new Date().toISOString() };
        default:
          console.debug("[mock] unhandled command", cmd, args);
          return null;
      }
    },
    { shouldMockEvents: true },
  );
  Object.assign(window, { jarvisMock: { set, get: () => snapshot } });
}
