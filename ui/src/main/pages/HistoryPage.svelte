<script lang="ts">
  import { onMount } from 'svelte';
  import { clearHistory, deleteHistory, listHistory, type AppPreferences, type HistoryEntry } from '../../ipc';
  import Markdown from '../../markdown/Markdown.svelte';
  import FeedbackView from '../../practice/FeedbackView.svelte';
  import Toggle from '../Toggle.svelte';
  import { groupByDay, timeOf } from '../history';

  let { prefs, patch }: { prefs: AppPreferences; patch: (c: Partial<AppPreferences>) => void } = $props();

  let entries = $state<HistoryEntry[]>([]);
  let loaded = $state(false);
  let query = $state('');
  let openId = $state<string | null>(null);
  let confirmClear = $state(false);
  let error = $state('');
  const groups = $derived(groupByDay(entries));
  const opened = $derived(entries.find((e) => e.id === openId) ?? null);

  async function load() {
    try {
      entries = await listHistory(query.trim() || null);
      error = '';
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      loaded = true;
    }
  }
  onMount(() => void load());

  let timer: ReturnType<typeof setTimeout> | undefined;
  function onSearch() {
    clearTimeout(timer);
    timer = setTimeout(load, 200);
  }
  async function remove(id: string) {
    await deleteHistory(id);
    openId = null;
    await load();
  }
  async function clearAll() {
    await clearHistory();
    confirmClear = false;
    openId = null;
    await load();
  }
</script>

{#if !prefs.save_history && entries.length === 0}
  <section class="card empty-state">
    <p><b>History is off.</b></p>
    <p>Turn it on to keep your answers and practice feedback on this computer. Nothing is sent anywhere.</p>
    <div style="width:100%;max-width:360px;text-align:start">
      <div class="card list" style="margin:0"><Toggle label="Save history" on={prefs.save_history} change={(v) => patch({ save_history: v })} /></div>
    </div>
  </section>
{:else if opened}
  <div class="actions">
    <button class="btn ghost" type="button" onclick={() => (openId = null)}>‹ All history</button>
    <button class="btn danger" type="button" onclick={() => remove(opened.id)}>Delete entry</button>
  </div>
  <section class="card">
    <h2>{opened.kind === 'Practice' ? 'Practice question' : 'Question'} · {new Date(opened.at_ms).toLocaleString()}</h2>
    <p class="selectable-text q">{opened.question}</p>
  </section>
  <section class="card">
    <h2>{opened.kind === 'Practice' ? 'Your answer' : 'Answer'}</h2>
    <div class="selectable">
      {#if opened.kind === 'Practice'}<p class="q">{opened.answer}</p>{:else}<Markdown text={opened.answer} />{/if}
    </div>
  </section>
  {#if opened.feedback}
    <section class="card selectable"><h2>Feedback</h2><FeedbackView feedback={opened.feedback} /></section>
  {/if}
{:else}
  <div class="actions">
    <input type="search" class="search" aria-label="Search history" placeholder="Search questions and answers" bind:value={query} oninput={onSearch} />
    {#if confirmClear}
      <span class="status">Delete all history? This can’t be undone.</span>
      <button class="btn danger" type="button" onclick={clearAll}>Clear all</button>
      <button class="btn ghost" type="button" onclick={() => (confirmClear = false)}>Cancel</button>
    {:else}
      <button class="btn ghost" type="button" disabled={entries.length === 0} onclick={() => (confirmClear = true)}>Clear all…</button>
    {/if}
  </div>
  {#if error}<p class="status" data-err role="alert">{error}</p>{/if}
  {#each groups as g (g.key)}
    <h2 class="day">{g.label}</h2>
    <section class="card list">
      {#each g.entries as e (e.id)}
        <div class="entry">
          <button type="button" class="open" onclick={() => (openId = e.id)}>
            <span class="chip" class:ember={e.kind === 'Practice'}>{e.kind}</span>
            <span class="qtext">{e.question}</span>
            <time>{timeOf(e.at_ms)}</time>
          </button>
          <button type="button" class="btn ghost del" aria-label="Delete entry: {e.question}" onclick={() => remove(e.id)}>Delete</button>
        </div>
      {/each}
    </section>
  {:else}
    {#if loaded}
      <section class="card empty-state"><p>{query.trim() ? 'No entries match your search.' : 'Nothing here yet. Answers and practice sessions appear after you use them.'}</p></section>
    {/if}
  {/each}
{/if}

<style>
  .search { flex: 1; min-width: 200px; }
  .day { margin: var(--s4) 0 var(--s2); }
  .entry { display: flex; align-items: center; gap: var(--s2); padding-inline-end: var(--s3); }
  .entry + .entry { border-top: var(--hair) solid var(--hairline); }
  .open { all: unset; box-sizing: border-box; flex: 1; min-width: 0; display: flex; align-items: center; gap: var(--s3); padding: var(--s3) var(--s4); cursor: default; }
  .open:hover { background: color-mix(in srgb, var(--text) 5%, transparent); }
  .open:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .qtext { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  time { color: var(--text-2); font-size: 12px; font-variant-numeric: tabular-nums; }
  .del { padding: 3px var(--s3); font-size: 12px; }
  .q { margin: 0; line-height: 1.5; text-wrap: pretty; }
</style>
