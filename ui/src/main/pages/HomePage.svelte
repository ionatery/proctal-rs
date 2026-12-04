<script lang="ts">
  import { onMount } from 'svelte';
  import { listHistory, secretHas, type AppPreferences, type HistoryEntry } from '../../ipc';
  import { timeOf, dayKey } from '../history';

  let { prefs, navigate }: { prefs: AppPreferences; navigate: (id: 'practice' | 'connection' | 'history' | 'context') => void } = $props();

  let recent = $state<HistoryEntry[]>([]);
  let hasKey = $state<boolean | null>(null);
  const configured = $derived(prefs.endpoint.trim() !== '' && prefs.answer_model.trim() !== '' && hasKey === true);

  onMount(() => {
    void listHistory(null).then((h) => (recent = h.slice(0, 5)), () => {});
    void secretHas('api-key').then((v) => (hasKey = v));
  });
  const when = (ms: number) => (dayKey(ms) === dayKey(Date.now()) ? timeOf(ms) : new Date(ms).toLocaleDateString(undefined, { month: 'short', day: 'numeric' }));
</script>

<section class="card hero">
  <div>
    <h2>Practice</h2>
    <p class="lead">Answer realistic questions aloud, then get rubric scores and a model answer.</p>
  </div>
  <button class="btn" type="button" onclick={() => navigate('practice')}>Start practice</button>
</section>

<section class="card">
  <h2>Connection</h2>
  {#if hasKey === null}
    <p class="status">Checking…</p>
  {:else if configured}
    <p class="status" data-ok role="status">Connected to {prefs.provider === 'Azure' ? 'Azure OpenAI' : 'OpenAI'}.</p>
  {:else}
    <p class="status" role="status">Proctal isn’t connected yet. <button type="button" class="link" onclick={() => navigate('connection')}>Open Connection</button> to add your endpoint, model and key.</p>
  {/if}
</section>

<section class="card list">
  <div class="row"><h2 style="margin:0">Recent sessions</h2><button type="button" class="link" onclick={() => navigate('history')}>All history</button></div>
  {#each recent as e (e.id)}
    <div class="row item">
      <span class="chip" class:ember={e.kind === 'Practice'}>{e.kind}</span>
      <span class="q">{e.question}</span>
      <time>{when(e.at_ms)}</time>
    </div>
  {:else}
    <div class="row"><span class="status">No sessions yet. Start a practice session to see it here.</span></div>
  {/each}
</section>

<style>
  .hero { display: flex; align-items: center; justify-content: space-between; gap: var(--s4); }
  .hero h2 { margin-bottom: var(--s1); }
  .lead { margin: 0; text-wrap: pretty; }
  .item { justify-content: flex-start; }
  .q { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  time { color: var(--text-2); font-size: 12px; }
</style>
