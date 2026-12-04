<script lang="ts">
  import type { PracticeFeedback } from '../bindings/PracticeFeedback';
  import Markdown from '../markdown/Markdown.svelte';
  import './practice.css';

  let { feedback }: { feedback: PracticeFeedback } = $props();
</script>

<div class="feedback" data-testid="feedback">
  <ul class="scores" aria-label="Rubric scores">
    {#each feedback.scores as s, i (s.criterion)}
      <li style:--i={i} style:--v={s.score / 5} title={s.note}>
        <span class="crit">{s.criterion}</span>
        <span class="bar" role="img" aria-label="{s.criterion}: {s.score} out of 5"><i></i></span>
        <span class="num">{s.score}<small>/5</small></span>
      </li>
    {/each}
  </ul>
  {#if feedback.worked.length}
    <h3 class="worked">What worked</h3>
    <ul class="points">{#each feedback.worked as w, i}<li style:--i={i}>{w}</li>{/each}</ul>
  {/if}
  {#if feedback.improve.length}
    <h3 class="improve">Improve</h3>
    <ul class="points improve">{#each feedback.improve as w, i}<li style:--i={i}>{w}</li>{/each}</ul>
  {/if}
  <h3>Model answer</h3>
  <Markdown text={feedback.model_answer} />
</div>
