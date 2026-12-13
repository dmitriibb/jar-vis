<script lang="ts">
  // The Work window: the OpenCode sessions Jarvis manages, each one's live transcript, its permission requests
  // and a box to write to it directly. The list and the open session are polled; OpenCode is local, so it is cheap.
  import { onMount, tick } from "svelte";
  import { api, on } from "../lib/ipc";
  import type { PermissionReply, Snapshot, WorkDetail, WorkScope, WorkSession, WorkStatus } from "../lib/types";

  const POLL_MS = 2500;

  let snap = $state<Snapshot | null>(null);
  let scope = $state<WorkScope>("managed");
  /** The Jarvis chat whose sessions "This chat" shows; the panel's current chat unless the window was opened for another. */
  let chat = $state<string | null>(null);
  let selected = $state<string | null>(null);
  let sessions = $state<WorkSession[]>([]);
  let detail = $state<WorkDetail | null>(null);
  let listError = $state("");
  let detailError = $state("");
  let draft = $state("");
  let busy = $state(false);
  let note = $state("");
  let transcript: HTMLElement | undefined = $state();

  const currentChat = $derived(chat ?? snap?.session?.id ?? null);
  const order: Record<WorkStatus, number> = { "waiting for permission": 0, failed: 1, working: 2, idle: 3, stopped: 3 };
  const sorted = $derived(
    [...sessions].sort((a, b) => order[a.status] - order[b.status] || b.updated - a.updated),
  );
  const selectedSession = $derived(sessions.find((s) => s.id === selected) ?? null);

  function readHash() {
    const params = new URLSearchParams(location.hash.slice(1));
    const s = params.get("scope");
    if (s === "chat" || s === "managed" || s === "all") scope = s;
    chat = params.get("chat");
    selected = params.get("session");
  }

  async function refreshList() {
    try {
      sessions = await api.workList(scope, currentChat);
      listError = "";
      if (!selected && sorted.length) selected = sorted[0].id;
    } catch (e) {
      listError = String(e);
    }
  }

  async function refreshDetail() {
    if (!selected) {
      detail = null;
      return;
    }
    const id = selected;
    try {
      const d = await api.workRead(id);
      if (id !== selected) return;
      const grew = !detail || detail.id !== d.id || d.messages.length !== detail.messages.length;
      detail = d;
      detailError = "";
      if (grew) {
        await tick();
        transcript?.scrollTo({ top: transcript.scrollHeight });
      }
    } catch (e) {
      detailError = String(e);
    }
  }

  function markSeen(id: string) {
    const ids = (snap?.notifications ?? []).filter((n) => n.session === id && !n.read).map((n) => n.id);
    if (ids.length) api.notificationsRead(ids);
  }

  function select(id: string) {
    selected = id;
    detail = null;
    note = "";
    markSeen(id);
    refreshDetail();
  }

  function setScope(s: WorkScope) {
    scope = s;
    refreshList();
  }

  async function send() {
    const text = draft.trim();
    if (!text || !detail) return;
    busy = true;
    try {
      const r = await api.workSend(detail.id, text);
      draft = "";
      note = r.note;
      refreshDetail();
    } catch (e) {
      note = String(e);
    } finally {
      busy = false;
    }
  }

  async function act(fn: () => Promise<unknown>) {
    busy = true;
    try {
      const r = await fn();
      note = r && typeof r === "object" && "note" in r ? String((r as { note: string }).note) : "";
      await Promise.all([refreshList(), refreshDetail()]);
    } catch (e) {
      note = String(e);
    } finally {
      busy = false;
    }
  }

  function answer(request: string, reply: PermissionReply) {
    if (!detail) return;
    act(() => api.workPermission(detail!.id, detail!.folder, request, reply));
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      send();
    }
  }

  function place(folder: string): string {
    const parts = folder.replace(/[\\/]+$/, "").split(/[\\/]/);
    return parts.slice(-2).join("/");
  }

  function ago(ms: number): string {
    const minutes = Math.round((Date.now() - ms) / 60_000);
    if (minutes < 1) return "just now";
    if (minutes < 60) return `${minutes} min ago`;
    if (minutes < 60 * 24) return `${Math.round(minutes / 60)} h ago`;
    return new Date(ms).toLocaleDateString();
  }

  function time(ms: number): string {
    return new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  }

  const who: Record<string, string> = { user: "You", jarvis: "Jarvis", "work update": "Jar-vis", agent: "Agent" };

  onMount(() => {
    readHash();
    api.getSnapshot().then((s) => {
      snap = s;
      refreshList();
      if (selected) select(selected);
    });
    const unlisten = [
      on.snapshot((s) => (snap = s)),
      on.workFocus((f) => {
        scope = f.scope;
        chat = f.chat;
        if (f.session) select(f.session);
        refreshList();
      }),
    ];
    const timer = setInterval(() => {
      refreshList();
      refreshDetail();
    }, POLL_MS);
    return () => {
      clearInterval(timer);
      unlisten.forEach((p) => p.then((u) => u()));
    };
  });
</script>

<main>
  <header>
    <h1>Work</h1>
    <div class="tabs" role="tablist">
      <button class:on={scope === "chat"} disabled={!currentChat} title="Sessions the current Jarvis chat manages" onclick={() => setScope("chat")}>This chat</button>
      <button class:on={scope === "managed"} title="Sessions any Jarvis chat manages" onclick={() => setScope("managed")}>All managed</button>
      <button class:on={scope === "all"} title="Every recent OpenCode session" onclick={() => setScope("all")}>All sessions</button>
    </div>
    {#if listError}<span class="error" title={listError}>OpenCode is not answering</span>{/if}
  </header>

  <div class="body">
    <aside>
      {#if !sorted.length && !listError}
        <p class="hint">
          {#if scope === "all"}No OpenCode sessions yet.{:else}Nothing managed yet. Ask Jarvis to start a session, or watch one from “All sessions”.{/if}
        </p>
      {/if}
      {#each sorted as s (s.id)}
        <button class="card" class:current={s.id === selected} onclick={() => select(s.id)}>
          <span class="card-title">{s.title || "Untitled session"}</span>
          <span class="card-sub">{place(s.folder)}</span>
          <span class="card-sub">{s.agent ?? "default agent"}{s.model ? " · " + s.model.split("/").pop() : ""}</span>
          <span class="card-foot">
            <span class="chip {s.status.split(' ')[0]}">{s.status}</span>
            <span class="card-sub">{ago(s.updated)}</span>
          </span>
          {#if scope !== "chat" && s.managerTitle}<span class="card-sub manager">Jarvis chat: {s.managerTitle}</span>{/if}
        </button>
      {/each}
    </aside>

    <section>
      {#if !selected}
        <p class="hint center">Pick a session on the left.</p>
      {:else if !detail}
        <p class="hint center">{detailError || "Loading…"}</p>
      {:else}
        <div class="detail-head">
          <div class="detail-title">
            <h2>{detail.title || "Untitled session"}</h2>
            <span class="card-sub">{detail.folder} · {detail.agent ?? "default agent"}{detail.model ? " · " + detail.model : ""}</span>
          </div>
          <span class="chip {detail.status.split(' ')[0]}">{detail.status}</span>
        </div>
        <div class="actions">
          {#if detail.status === "working" || detail.status === "waiting for permission"}
            <button class="danger" disabled={busy} onclick={() => act(() => api.workStop(detail!.id))}>Stop</button>
          {/if}
          {#if detail.managerId}
            <button disabled={busy} title="Jarvis stops reporting this session" onclick={() => act(() => api.workWatch(detail!.id, detail!.managerId!, false))}>Unwatch</button>
          {:else if snap?.session}
            <button disabled={busy} title="The current Jarvis chat manages it and reports when Jarvis's turns finish" onclick={() => act(() => api.workWatch(detail!.id, snap!.session!.id, true))}>Watch from this chat</button>
          {/if}
          <button disabled={busy} title="Copies the session ID; paste it in OpenChamber" onclick={() => act(() => api.workOpenIn(detail!.id, detail!.folder, "openchamber"))}>Open in OpenChamber</button>
          <button disabled={busy} onclick={() => act(() => api.workOpenIn(detail!.id, detail!.folder, "copy"))}>Copy ID</button>
          {#if selectedSession?.managerTitle}<span class="card-sub">Managed by the Jarvis chat “{selectedSession.managerTitle}”</span>{/if}
        </div>

        {#each detail.pendingPermissions as p (p.id)}
          <div class="permission">
            <span><strong>Needs your permission:</strong> {p.title}</span>
            <div class="buttons">
              <button class="primary" disabled={busy} onclick={() => answer(p.id, "once")}>Allow once</button>
              <button disabled={busy} onclick={() => answer(p.id, "always")}>Always</button>
              <button class="danger" disabled={busy} onclick={() => answer(p.id, "reject")}>Reject</button>
            </div>
          </div>
        {/each}

        <div class="transcript" bind:this={transcript}>
          {#each detail.messages as m, i (m.time + ":" + i)}
            <div class="msg {m.from.replace(' ', '-')}">
              <span class="who">{who[m.from] ?? m.from} <span class="t">{time(m.time)}</span></span>
              {#if m.text}<p class="text">{m.text}</p>{/if}
              {#if m.tools}
                <ul class="tools">
                  {#each m.tools as t}<li>{t}</li>{/each}
                </ul>
              {/if}
              {#if m.error}<p class="error">{m.error}</p>{/if}
            </div>
          {/each}
          {#if detail.status === "working"}<p class="hint">Working…</p>{/if}
        </div>

        <form class="composer" onsubmit={(e) => (e.preventDefault(), send())}>
          <textarea
            rows="2"
            placeholder="Write to this session directly (Ctrl+Enter sends). Jarvis does not report turns you start."
            bind:value={draft}
            onkeydown={onKey}
          ></textarea>
          <button class="primary" type="submit" disabled={busy || !draft.trim()}>Send</button>
        </form>
        {#if note}<p class="note">{note}</p>{/if}
      {/if}
    </section>
  </div>
</main>

<style>
  main {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    user-select: text;
    -webkit-user-select: text;
  }
  header {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--border);
  }
  h1 {
    margin: 0;
    font-size: 16px;
  }
  .tabs {
    display: flex;
    gap: 4px;
  }
  .tabs button {
    padding: 4px 10px;
    border-radius: 6px;
  }
  .tabs button.on {
    border-color: var(--accent-dim);
    color: var(--accent);
  }
  .body {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 300px 1fr;
  }
  aside {
    border-right: 1px solid var(--border);
    overflow-y: auto;
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    text-align: left;
    padding: 8px 10px;
    border-radius: 8px;
    background: transparent;
    border-color: transparent;
  }
  .card:hover {
    background: var(--bg-raised);
  }
  .card.current {
    background: var(--bg-raised);
    border-color: var(--accent-dim);
  }
  .card-title {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }
  .card-sub {
    font-size: 11px;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }
  .card-foot {
    display: flex;
    gap: 8px;
    align-items: center;
    margin-top: 2px;
  }
  .manager {
    font-style: italic;
  }
  .chip {
    font-size: 10.5px;
    padding: 1px 7px;
    border-radius: 9px;
    border: 1px solid var(--border);
    color: var(--muted);
    white-space: nowrap;
  }
  .chip.working {
    color: var(--accent);
    border-color: var(--accent-dim);
  }
  .chip.waiting {
    color: var(--warn);
    border-color: var(--warn);
  }
  .chip.failed {
    color: var(--danger);
    border-color: var(--danger);
  }
  section {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    padding: 12px 16px;
    gap: 8px;
  }
  .detail-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }
  .detail-title {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  h2 {
    margin: 0;
    font-size: 15px;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .actions button,
  .permission button,
  .composer button {
    padding: 4px 10px;
    border-radius: 6px;
  }
  button.primary {
    border-color: var(--accent-dim);
    color: var(--accent);
  }
  button.danger {
    border-color: #7f3030;
    color: var(--danger);
  }
  .permission {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 10px;
    border: 1px solid var(--warn);
    border-radius: 8px;
    color: var(--warn);
  }
  .permission .buttons {
    display: flex;
    gap: 6px;
    flex: none;
  }
  .transcript {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 8px 2px;
    border-top: 1px solid var(--border);
  }
  .msg {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .who {
    font-size: 11px;
    font-weight: 600;
    color: var(--muted);
  }
  .msg.jarvis .who,
  .msg.work-update .who {
    color: var(--accent);
  }
  .msg.user .who {
    color: var(--warn);
  }
  .t {
    font-weight: 400;
    margin-left: 4px;
  }
  .text {
    margin: 0;
    white-space: pre-wrap;
    line-height: 1.45;
  }
  .tools {
    margin: 0;
    padding-left: 16px;
    font-family: ui-monospace, Consolas, monospace;
    font-size: 11.5px;
    color: var(--muted);
  }
  .composer {
    display: flex;
    gap: 8px;
    align-items: flex-end;
  }
  textarea {
    flex: 1;
    resize: vertical;
    font: inherit;
    color: var(--text);
    background: var(--bg-input);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 8px;
  }
  .hint {
    color: var(--muted);
    padding: 8px;
  }
  .hint.center {
    margin: auto;
  }
  .note {
    margin: 0;
    font-size: 11.5px;
    color: var(--muted);
  }
  .error {
    color: var(--danger);
    font-size: 11.5px;
    margin: 0;
  }
</style>
