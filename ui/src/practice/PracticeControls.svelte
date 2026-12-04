<script lang="ts">
  import type { PracticeStep } from '../bindings/PracticeStep';
  import { perform } from '../ipc';

  /** Submit / Next / End for the live practice flow. `pill` styles for the overlay, `btn` for the main window. */
  let { step, last = false, pill = false }: { step: PracticeStep | null; last?: boolean; pill?: boolean } = $props();
  const cls = $derived(pill ? 'pill' : 'btn ghost');
  const primary = $derived(pill ? 'pill primary' : 'btn');
</script>

<div class="controls" role="group" aria-label="Practice controls">
  {#if step === 'Answering'}
    <button type="button" class={primary} onclick={() => perform({ kind: 'SubmitPracticeAnswer' })}>Submit answer</button>
  {:else if step === 'Scoring'}
    <button type="button" class={primary} disabled>Scoring…</button>
  {:else if step === 'Feedback'}
    <button type="button" class={primary} onclick={() => perform({ kind: 'NextQuestion' })}>{last ? 'Finish' : 'Next question'}</button>
  {/if}
  <button type="button" class={cls} onclick={() => perform({ kind: 'EndPractice' })}>End session</button>
</div>

<style>
  .controls { display: flex; flex-wrap: wrap; gap: var(--s2); align-items: center; padding: 0 var(--s1); }
</style>
