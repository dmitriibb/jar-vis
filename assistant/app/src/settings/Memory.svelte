<script lang="ts">
  // Settings → Memory: what Jar-vis remembers, searchable, and forgetting single facts.
  import { api } from "../lib/ipc";
  import type { Fact, MemoryStatus } from "../lib/types";

  let { memory, enabled }: { memory: MemoryStatus; enabled: boolean } = $props();

  let facts = $state<Fact[]>([]);
  let total = $state<number | null>(null);
  let search = $state("");
  let loading = $state(false);
  let error = $state("");
  // The key waiting for "Forget for good?".
  let confirming = $state<string | null>(null);
  // The key being edited, with its draft text and tags ("team, billing").
  let editing = $state<string | null>(null);
  let draftText = $state("");
  let draftTags = $state("");
  let saving = $state(false);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;

  const running = $derived(memory.state === "running");

  async function load() {
    if (!running) return;
    loading = true;
    error = "";
    const query = search.trim();
    try {
      const result = await api.memoryFacts(query);
      // A slower, older search must not replace a newer one.
      if (query !== search.trim()) return;
      facts = result.facts;
      if (result.total !== null) total = result.total;
    } catch (e) {
      error = String(e);
      facts = [];
    } finally {
      loading = false;
    }
  }

  // Load when memory comes up, and again (after a pause) when the search changes.
  $effect(() => {
    if (!running) return;
    search;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(load, search.trim() ? 300 : 0);
  });

  async function forget(key: string) {
    confirming = null;
    error = "";
    try {
      await api.memoryForget(key);
      facts = facts.filter((f) => f.key !== key);
      if (total !== null) total = Math.max(0, total - 1);
    } catch (e) {
      error = String(e);
    }
  }

  function startEdit(f: Fact) {
    confirming = null;
    editing = f.key;
    draftText = f.text;
    draftTags = f.tags.join(", ");
    error = "";
  }

  const draftTagList = $derived(
    draftTags
      .split(",")
      .map((t) => t.trim())
      .filter(Boolean),
  );
  const draftProblem = $derived.by(() => {
    const text = draftText.trim();
    if (!text) return "The fact needs some text.";
    if (new TextEncoder().encode(text).length > 4000) return "At most 4000 characters.";
    if (draftTagList.length > 10) return "At most 10 tags.";
    if (draftTagList.some((t) => t.length > 50)) return "Tags are at most 50 characters.";
    return "";
  });

  async function save() {
    if (!editing || draftProblem || saving) return;
    saving = true;
    error = "";
    const key = editing;
    try {
      const updated = await api.memoryUpdate(key, draftText.trim(), draftTagList);
      facts = facts.map((f) => (f.key === key ? updated : f));
      editing = null;
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }

  function editorKey(e: KeyboardEvent) {
    if (e.key === "Escape") editing = null;
    if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) save();
  }

  function when(stamp: string): string {
    // Postgres writes "2026-12-12 09:00:00.5+00"; Date wants "T" and "+00:00".
    const date = new Date(stamp.replace(" ", "T").replace(/([+-]\d\d)$/, "$1:00"));
    if (Number.isNaN(date.getTime())) return stamp.slice(0, 10);
    // Calendar days, so last night is "yesterday" even under 24 hours ago.
    const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    const days = Math.round((midnight(new Date()) - midnight(date)) / 86_400_000);
    if (days < 1) return "today";
    if (days < 2) return "yesterday";
    if (days < 30) return `${days} days ago`;
    return date.toLocaleDateString();
  }
</script>

<h2>Memory</h2>
<p class="muted">
  Facts Jar-vis saved when you said "remember that…". Agents find them by meaning, so a reworded question still
  works. Lines in the notes folder are searched too; edit those as files.
</p>

{#if !enabled}
  <p class="muted">Memory is off. Turn it on in General.</p>
{:else if !running}
  <p class="muted">Memory is not running yet. Its status is in General.</p>
{:else}
  <div class="row">
    <input type="search" placeholder="Search by meaning or words" bind:value={search} />
    <button onclick={load} disabled={loading}>Refresh</button>
  </div>
  <p class="muted count">
    {#if search.trim()}
      {facts.length ? `Best ${facts.length === 1 ? "match" : `${facts.length} matches`}` : loading ? "" : "No matching facts."}
    {:else if total !== null}
      {total === 0 ? "Nothing remembered yet." : total === 1 ? "1 fact." : facts.length < total ? `${total} facts; the newest ${facts.length} are shown. Search to find older ones.` : `${total} facts, newest first.`}
    {/if}
  </p>
  {#if error}<p class="error">{error}</p>{/if}
  {#if facts.length}
    <div class="list">
      {#each facts as f (f.key)}
        {#if editing === f.key}
          <div class="item editor">
            <!-- svelte-ignore a11y_autofocus -->
            <textarea rows="3" bind:value={draftText} onkeydown={editorKey} autofocus></textarea>
            <input type="text" placeholder="Tags, separated by commas" bind:value={draftTags} onkeydown={editorKey} />
            <div class="editbar">
              <span class="mono">{f.key}</span>
              {#if draftProblem}<span class="error">{draftProblem}</span>{/if}
              <span class="spacer"></span>
              <button onclick={save} disabled={!!draftProblem || saving}>{saving ? "Saving…" : "Save"}</button>
              <button onclick={() => (editing = null)} disabled={saving}>Cancel</button>
            </div>
          </div>
        {:else}
        <div class="item">
          <div class="info">
            <div class="text">{f.text}</div>
            <div class="meta">
              {when(f.updatedAt)} · <span class="mono">{f.key}</span>
              {#each f.tags as t}<span class="tag">{t}</span>{/each}
            </div>
          </div>
          {#if confirming === f.key}
            <div class="confirm">
              <button class="danger" onclick={() => forget(f.key)}>Forget for good</button>
              <button onclick={() => (confirming = null)}>Keep</button>
            </div>
          {:else}
            <button onclick={() => startEdit(f)} disabled={editing !== null}>Edit</button>
            <button onclick={() => (confirming = f.key)} disabled={editing !== null}>Forget</button>
          {/if}
        </div>
        {/if}
      {/each}
    </div>
  {/if}
  <p class="muted small">
    Edit changes a fact in place (Ctrl+Enter saves, Esc cancels); telling Jar-vis the correction ("remember that
    standup is at ten now") does the same. Forgotten facts are gone from memory, but stay in the daily backups for a
    week.
  </p>
{/if}

<style>
  .row {
    display: flex;
    gap: 6px;
    margin: 8px 0 4px;
  }
  .row input {
    flex: 1;
    min-width: 0;
  }
  .muted {
    color: var(--muted);
    margin: 4px 0;
  }
  .count {
    min-height: 1.2em;
  }
  .small {
    font-size: 11.5px;
    margin-top: 10px;
  }
  .error {
    color: var(--danger);
  }
  .list {
    border: 1px solid var(--border);
    border-radius: 8px;
    max-height: 340px;
    overflow-y: auto;
    padding: 2px 8px;
  }
  .item {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 0;
    border-bottom: 1px solid var(--border);
  }
  .item:last-child {
    border-bottom: none;
  }
  .info {
    flex: 1;
    min-width: 0;
  }
  .text {
    user-select: text;
    -webkit-user-select: text;
    overflow-wrap: anywhere;
  }
  .meta {
    margin-top: 2px;
    font-size: 11px;
    color: var(--muted);
  }
  .mono {
    font-family: ui-monospace, monospace;
    user-select: text;
    -webkit-user-select: text;
  }
  .tag {
    margin-left: 5px;
    padding: 0 5px;
    border: 1px solid var(--border);
    border-radius: 6px;
  }
  .editor {
    flex-direction: column;
    align-items: stretch;
    gap: 6px;
  }
  .editor textarea {
    width: 100%;
    box-sizing: border-box;
    resize: vertical;
    font: inherit;
  }
  .editbar {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
  }
  .spacer {
    flex: 1;
  }
  .confirm {
    display: flex;
    gap: 4px;
  }
  .danger {
    color: var(--danger);
  }
</style>
