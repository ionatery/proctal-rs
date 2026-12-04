<script lang="ts">
  import { startPractice, type PracticeMix } from '../../ipc';
  import type { EngineStore } from '../../state/engine.svelte';
  import Icon from '../../design/Icon.svelte';
  import FeedbackView from '../../practice/FeedbackView.svelte';
  import PracticeControls from '../../practice/PracticeControls.svelte';
  import Ring from '../../practice/Ring.svelte';

  /** Owned by App so a session survives navigating to another page and back. */
  let { store }: { store: EngineStore } = $props();

  const COUNTS = [3, 5, 8];
  const CATEGORIES = ['Behavioural', 'System design', 'Coding'] as const;
  let count = $state(3);
  let mix = $state<PracticeMix>({ Behavioural: 4, 'System design': 3, Coding: 3 });
  const totalWeight = $derived(Object.values(mix).reduce((a, b) => a + b, 0));
  const pct = (c: string) => (totalWeight > 0 ? Math.round(((mix[c] ?? 0) / totalWeight) * 100) : 0);
  let starting = $state(false);
  let error = $state('');

  async function start() {
    starting = true;
    error = '';
    store.feedback = null;
    try {
      await startPractice(count, $state.snapshot(mix));
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      starting = false;
    }
  }

  const avg = (s: { score: number }[]) => (s.length ? (s.reduce((a, r) => a + r.score, 0) / s.length).toFixed(1) : '0.0');
  const q = $derived(store.practiceQuestion);
  const step = $derived(store.practiceStep);
  const mine = $derived(store.captions.filter((c) => c.speaker === 'Candidate'));
  const stepText = $derived(
    step === 'Asking' ? 'Listen to the question.' : step === 'Answering' ? 'Answer aloud. Your words appear below.' : step === 'Scoring' ? 'Scoring your answer…' : step === 'Feedback' ? 'Here is how that went.' : '',
  );
</script>

{#if q}
  <section class="card live">
    <div class="top">
      <div class="qwrap">
        <span class="kicker">{q.category} · {q.index + 1} of {q.total}</span>
        <p class="question selectable-text">{q.text}</p>
      </div>
      {#if store.practiceTimer !== null && step === 'Answering'}<Ring remaining={store.practiceTimer} total={store.practiceTotal} />{/if}
    </div>
    <p class="status" role="status">{stepText}</p>
    {#if step === 'Answering' || mine.length}
      <div class="captions selectable-text" role="log" aria-label="Live captions of your answer" aria-live="off">
        {#each mine as c (c.id)}<p class:partial={!c.is_final}>{c.text}</p>
        {:else}<p class="placeholder">Waiting for you to start speaking…</p>{/each}
      </div>
    {/if}
    <PracticeControls {step} last={q.index + 1 >= q.total} />
  </section>
  {#if store.feedback}<section class="card"><h2>Feedback</h2><FeedbackView feedback={store.feedback} /></section>{/if}
{:else if store.feedback}
  <section class="card done" aria-label="Session complete">
    <span class="done-badge"><Icon name="check" size={26} /></span>
    <h2>Session complete</h2>
    <p>Last question averaged {avg(store.feedback.scores)} out of 5</p>
  </section>
  <section class="card"><h2>Last question feedback</h2><FeedbackView feedback={store.feedback} /></section>
  <div class="actions"><button class="btn" type="button" onclick={() => (store.feedback = null)}>Start another session</button><span class="status">Your answers are in History.</span></div>
{:else}
  <section class="card">
    <h2>Questions</h2>
    <div class="field" style="margin-top:0">
      <span id="count-l">How many questions</span>
      <div class="segmented" role="radiogroup" aria-labelledby="count-l">
        {#each COUNTS as n}<button type="button" role="radio" aria-checked={count === n} onclick={() => (count = n)}>{n}</button>{/each}
      </div>
    </div>
  </section>
  <section class="card">
    <h2>Category mix</h2>
    <div class="mix">
      {#each CATEGORIES as c}
        <label class="mixrow">
          <span>{c}</span>
          <input type="range" min="0" max="10" step="1" bind:value={mix[c]} aria-valuetext="{pct(c)} percent" />
          <span class="pct">{pct(c)}%</span>
        </label>
      {/each}
    </div>
    <small class="hint">Questions are drawn from your résumé and job description in these proportions.</small>
  </section>
  <div class="actions">
    <button class="btn" type="button" disabled={starting || totalWeight === 0} onclick={start}>{starting ? 'Starting…' : 'Start practice'}</button>
    {#if totalWeight === 0}<span class="status">Choose at least one category.</span>{/if}
    {#if error}<span class="status" data-err role="alert">{error}</span>{/if}
  </div>
{/if}

<style>
  .live { display: grid; gap: var(--s3); }
  .top { display: flex; align-items: center; gap: var(--s4); }
  .qwrap { flex: 1; min-width: 0; }
  .question { margin: 4px 0 0; font-size: 20px; line-height: 1.35; text-wrap: balance; }
  .captions { min-height: 4.5em; padding: var(--s3); border-radius: var(--r-control); background: var(--surface); border: var(--hair) solid var(--hairline); font-size: var(--answer-px); line-height: var(--answer-lh); }
  .captions p { margin: 0 0 var(--s1); }
  .partial { opacity: 0.7; transition: opacity var(--dur-2) var(--ease); }
  .placeholder { color: var(--text-2); }
  .mix { display: grid; gap: var(--s2); }
  .mixrow { display: grid; grid-template-columns: 8.5em 1fr 3em; align-items: center; gap: var(--s3); }
  .mixrow input { padding: 0; }
  .pct { text-align: end; font-variant-numeric: tabular-nums; color: var(--text-2); }
  .hint { display: block; margin-top: var(--s3); }
</style>
