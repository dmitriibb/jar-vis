<script lang="ts">
  // Settings → Logs: Jar-vis's own warnings and errors, for a manual check now and then.
  import { onMount } from "svelte";
  import { api } from "../lib/ipc";
  import type { LogEntry } from "../lib/types";

  let entries = $state<LogEntry[]>([]);
  let all = $state(false);
  let loading = $state(false);

  async function load() {
    loading = true;
    try {
      entries = await api.readLogs(all);
    } finally {
      loading = false;
    }
  }

  function when(time: string): string {
    const d = new Date(time);
    if (Number.isNaN(d.getTime())) return time;
    const today = new Date().toDateString() === d.toDateString();
    const clock = d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit" });
    return today ? clock : `${d.toLocaleDateString([], { month: "short", day: "numeric" })} ${clock}`;
  }

  onMount(load);
</script>

<h2>Logs</h2>
<p class="muted">What Jar-vis noted in the background over the last days. Newest first.</p>
<div class="row">
  <label class="check">
    <input type="checkbox" bind:checked={all} onchange={load} />
    Show everything, not only warnings and errors
  </label>
  <span class="spacer"></span>
  <button onclick={load} disabled={loading}>{loading ? "Loading…" : "Refresh"}</button>
  <button onclick={() => api.openPath("logs")}>Open logs folder</button>
</div>
{#if entries.length}
  <div class="list">
    {#each entries as e, i (i)}
      <div class="item {e.level}">
        <span class="level">{e.level}</span>
        <div class="info">
          <div class="text">{e.text}</div>
          <div class="meta">{when(e.time)}{e.source ? ` · ${e.source}` : ""}</div>
        </div>
      </div>
    {/each}
  </div>
{:else if !loading}
  <p class="muted">{all ? "The log is empty." : "No warnings or errors. All good."}</p>
{/if}

<style>
  .row {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 8px 0;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .spacer {
    flex: 1;
  }
  .muted {
    color: var(--muted);
    margin: 4px 0;
  }
  .list {
    border: 1px solid var(--border);
    border-radius: 8px;
    max-height: 420px;
    overflow-y: auto;
    padding: 2px 8px;
  }
  .item {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 7px 0;
    border-bottom: 1px solid var(--border);
  }
  .item:last-child {
    border-bottom: none;
  }
  .level {
    flex: none;
    width: 44px;
    margin-top: 1px;
    padding: 0 4px;
    border: 1px solid var(--border);
    border-radius: 6px;
    font-size: 10px;
    text-align: center;
    text-transform: uppercase;
    color: var(--muted);
  }
  .warn .level {
    color: var(--warn);
    border-color: #8a6a14;
  }
  .error .level {
    color: var(--danger);
    border-color: #7f3030;
  }
  .info {
    flex: 1;
    min-width: 0;
  }
  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    -webkit-user-select: text;
  }
  .meta {
    margin-top: 2px;
    font-size: 11px;
    color: var(--muted);
  }
</style>
