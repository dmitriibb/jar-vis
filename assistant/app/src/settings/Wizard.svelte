<script lang="ts">
  // First-run setup: folders, opencode, permissions, key, models, a test. After an
  // upgrade from v1, which had no data folder, only the folders are asked for.
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { api, keyLabel } from "../lib/ipc";
  import type { Config, ConnectionInfo, ModelStatus, Snapshot, WizardInfo } from "../lib/types";
  import KeyRecorder from "./KeyRecorder.svelte";
  import ModelList from "./ModelList.svelte";

  let { config = $bindable(), snap, ondone }: { config: Config; snap: Snapshot | null; ondone: () => void } = $props();

  const ALL_STEPS = ["Folders", "opencode", "Permissions", "Push-to-talk key", "Speech models", "Try it", "Done"];
  const upgrade = config.wizard_done && !config.data_dir;
  const STEPS = upgrade ? ["Folders", "Done"] : ALL_STEPS;

  let step = $state(0);
  // Choosing a data folder creates it, so the choice is only applied on Next.
  let dataDir = $state("");
  let projectsDir = $state("");
  let folderError = $state("");
  let applying = $state(false);
  let info = $state<WizardInfo | null>(null);
  let connection = $state<ConnectionInfo | null>(null);
  let checking = $state(false);
  let models = $state<ModelStatus[]>([]);

  const isMac = $derived(info?.platform === "macos");
  const installed = (id: string) => models.some((m) => m.id === id && m.installed);
  const defaultsReady = $derived(installed(config.stt.model) && (!config.audio.tts_enabled || installed(config.tts.voice)));
  const last = $derived(snap?.history.at(-1));

  onMount(async () => {
    info = await api.wizardInfo();
    dataDir = config.data_dir || info.suggestedDataDir;
    projectsDir = config.opencode.workspace_dir || info.suggestedProjectsDir;
    if (!config.hotkey.key) config.hotkey.key = info.defaultHotkey;
    refreshModels();
  });

  async function refreshModels() {
    models = await api.listModels();
  }

  async function checkOpencode() {
    checking = true;
    connection = await api.connectionTest().catch((e) => ({ connected: false, info: null, binary: null, error: String(e) }));
    checking = false;
  }

  async function recheckPermissions() {
    info = await api.wizardInfo();
  }

  function downloadDefaults() {
    if (!installed(config.stt.model)) api.downloadModel(config.stt.model).catch(() => {});
    if (config.audio.tts_enabled && !installed(config.tts.voice)) api.downloadModel(config.tts.voice).catch(() => {});
  }

  async function browseFolder(apply: (path: string) => void) {
    const picked = await open({ directory: true, multiple: false });
    if (typeof picked === "string") apply(picked);
  }

  /** Create or adopt the data folder, and set the projects folder. */
  async function applyFolders(): Promise<boolean> {
    folderError = "";
    applying = true;
    try {
      if (dataDir.trim() !== config.data_dir) {
        const applied = await api.setDataDir(dataDir.trim(), "use");
        config.data_dir = applied.data_dir;
        config.home = applied.home;
      }
      config.opencode.workspace_dir = projectsDir.trim();
      return true;
    } catch (e) {
      folderError = String(e);
      return false;
    } finally {
      applying = false;
    }
  }

  async function go(next: number) {
    if (STEPS[step] === "Folders" && next > step && !(await applyFolders())) return;
    step = next;
    if (STEPS[next] === "opencode" && !connection) checkOpencode();
    if (STEPS[next] === "Permissions") recheckPermissions();
    if (STEPS[next] === "Speech models") refreshModels();
  }

  async function finish() {
    if (!config.data_dir && dataDir.trim() && !(await applyFolders())) {
      step = 0;
      return;
    }
    config.wizard_done = true;
    // Give the auto-save in Settings a moment to land before the window closes.
    await new Promise((r) => setTimeout(r, 700));
    ondone();
    getCurrentWindow().close();
  }
</script>

<main>
  <aside>
    <h1>Welcome to Jar-vis</h1>
    <ol>
      {#each STEPS as name, i (name)}
        <li class:current={i === step} class:done={i < step}>{name}</li>
      {/each}
    </ol>
  </aside>

  <section>
    {#if STEPS[step] === "Folders"}
      <h2>Choose your folders</h2>
      {#if upgrade}
        <p>This version keeps Jar-vis's own files in a data folder of their own. Speech models and notes from the old home folder are copied over.</p>
      {/if}
      <h3>Data folder</h3>
      <p class="muted">
        Where Jar-vis keeps its notes, speech models, your personality overrides and, later, its memory. It is created
        if it does not exist, and can be moved later in Settings. It must be outside the Jar-vis source code.
      </p>
      <div class="inline">
        <input type="text" bind:value={dataDir} />
        <button onclick={() => browseFolder((p) => (dataDir = p))}>Browse…</button>
      </div>
      <h3>Projects folder</h3>
      <p class="muted">New voice sessions start here, usually the folder where your repositories are cloned.</p>
      <div class="inline">
        <input type="text" bind:value={projectsDir} />
        <button onclick={() => browseFolder((p) => (projectsDir = p))}>Browse…</button>
      </div>
      {#if folderError}<p class="error">{folderError}</p>{/if}
    {:else if STEPS[step] === "opencode"}
      <h2>Connect to opencode</h2>
      <p>
        Jar-vis is a voice front-end for opencode and uses its background service, the same one the opencode TUI
        uses. opencode must be installed and signed in to a model provider.
      </p>
      <div class="box">
        {#if checking}
          Checking…
        {:else if connection?.connected}
          <span class="ok">✔ Connected to opencode {connection.info?.version}</span>
          <div class="muted">{connection.info?.url}</div>
        {:else if connection}
          <span class="error">✘ {connection.error}</span>
          <div class="muted">
            {#if connection.binary}
              Found opencode at {connection.binary}.
            {:else}
              opencode was not found. Install it from opencode.ai, or set its path under Settings → OpenCode.
            {/if}
          </div>
        {/if}
        <div><button onclick={checkOpencode} disabled={checking}>Check again</button></div>
      </div>
      <p class="muted">
        If answers fail with an authentication error later, run <code>opencode auth login</code> in a terminal.
      </p>
    {:else if STEPS[step] === "Permissions"}
      <h2>Permissions</h2>
      <div class="box">
        <strong>Microphone</strong>
        <div class="muted">
          {#if isMac}
            macOS asks for microphone access the first time you start recording. Choose Allow.
          {:else}
            Windows must allow desktop apps to use the microphone (Settings → Privacy & security → Microphone).
          {/if}
        </div>
      </div>
      {#if isMac}
        <div class="box">
          <strong>Accessibility</strong>
          {#if info?.accessibility}
            <div class="ok">✔ Granted</div>
          {:else}
            <div class="muted">
              Needed for the global push-to-talk key. You can use secondary-click hold on the pet without it.
              To enable the key, add Jar-vis under Privacy & Security → Accessibility, then restart Jar-vis.
            </div>
            <div class="inline">
              <button onclick={() => api.openAccessibilitySettings()}>Open System Settings</button>
              <button onclick={recheckPermissions}>Check again</button>
            </div>
          {/if}
        </div>
      {:else}
        <p class="muted">
          No other permission is needed on Windows. Note that the key is not seen while a window running as
          administrator has focus.
        </p>
      {/if}
    {:else if STEPS[step] === "Push-to-talk key"}
      <h2>Choose your push-to-talk key</h2>
      <p>Hold this one key to talk and release it to send. A key you rarely use otherwise works best.</p>
      <KeyRecorder bind:value={config.hotkey.key} />
      {#if snap && !snap.hotkeyListening}
        <p class="muted">The global key listener is off. You can continue setup and hold a secondary click on the pet to talk.</p>
      {/if}
    {:else if STEPS[step] === "Speech models"}
      <h2>Download the speech models</h2>
      <p>Both run on this machine. The defaults are about 130 MB together; you can switch to bigger ones any time.</p>
      <div class="inline">
        <button class="primary" disabled={defaultsReady} onclick={downloadDefaults}>
          {defaultsReady ? "Defaults are installed" : "Download the defaults"}
        </button>
        <label class="check">
          <input type="checkbox" bind:checked={config.audio.tts_enabled} />
          Speak answers aloud
        </label>
      </div>
      <h3>Speech recognition</h3>
      <ModelList kind="stt" bind:selected={config.stt.model} onchange={refreshModels} />
      {#if config.audio.tts_enabled}
        <h3>Voice</h3>
        <ModelList kind="tts" bind:selected={config.tts.voice} onchange={refreshModels} />
      {/if}
    {:else if STEPS[step] === "Try it"}
      <h2>Try it</h2>
      <p>Hold <strong>{keyLabel(config.hotkey.key)}</strong> or hold a secondary click on the pet, say <em>“hello”</em>, and release.</p>
      <div class="box">
        <div>State: <strong>{snap?.state ?? "…"}</strong>{snap?.detail ? ` — ${snap.detail}` : ""}</div>
        {#if last}
          <div class="muted">You said: {last.transcript}</div>
          {#if last.pending}
            <div class="muted">Waiting for the answer…</div>
          {:else if last.error}
            <div class="error">{last.error}</div>
          {:else}
            <div class="ok">{last.summary}</div>
          {/if}
        {:else}
          <div class="muted">Nothing heard yet.</div>
        {/if}
      </div>
      {#if !defaultsReady}
        <p class="error">The selected speech model is not downloaded yet. Go back one step.</p>
      {/if}
    {:else}
      <h2>All set</h2>
      <p>
        Jar-vis lives in the corner of your screen and in the tray. Click the pet for the panel, hold a secondary click
        to talk, or briefly secondary-click for the menu. Say “start new session” to begin a fresh conversation.
      </p>
      <p class="muted">Everything here can be changed later under Settings in the tray menu.</p>
    {/if}

    <footer>
      <button disabled={step === 0} onclick={() => go(step - 1)}>Back</button>
      <div class="spacer"></div>
      {#if step < STEPS.length - 1}
        <button class="ghost" onclick={finish}>Skip setup</button>
        <button class="primary" disabled={applying || (STEPS[step] === "Folders" && (!dataDir.trim() || !projectsDir.trim()))} onclick={() => go(step + 1)}>Next</button>
      {:else}
        <button class="primary" onclick={finish}>Finish</button>
      {/if}
    </footer>
  </section>
</main>

<style>
  :global(html),
  :global(body) {
    background: var(--bg);
  }
  main {
    height: 100%;
    display: flex;
  }
  aside {
    width: 190px;
    padding: 18px 14px;
    background: var(--bg-raised);
    border-right: 1px solid var(--border);
  }
  h1 {
    font-size: 15px;
    margin: 0 0 14px;
  }
  ol {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    color: var(--muted);
  }
  li.current {
    color: var(--accent);
    font-weight: 600;
  }
  li.done {
    color: var(--text);
  }
  section {
    flex: 1;
    display: flex;
    flex-direction: column;
    padding: 18px 24px 14px;
    overflow-y: auto;
  }
  h2 {
    margin: 0 0 8px;
    font-size: 17px;
  }
  h3 {
    margin: 14px 0 4px;
    font-size: 13px;
  }
  p {
    line-height: 1.5;
    margin: 6px 0;
  }
  .inline {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 8px 0;
  }
  .inline input[type="text"] {
    flex: 1;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    cursor: pointer;
  }
  .box {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    margin: 8px 0;
    background: var(--bg-input);
    border: 1px solid var(--border);
    border-radius: 8px;
  }
  .muted {
    color: var(--muted);
  }
  .ok {
    color: var(--accent);
  }
  .error {
    color: var(--danger);
  }
  code {
    font-family: "Cascadia Code", Consolas, Menlo, monospace;
    font-size: 12px;
  }
  footer {
    display: flex;
    gap: 8px;
    margin-top: auto;
    padding-top: 14px;
  }
  .spacer {
    flex: 1;
  }
</style>
