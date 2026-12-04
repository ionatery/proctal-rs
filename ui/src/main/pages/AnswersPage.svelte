<script lang="ts">
  import type { AppPreferences } from '../../ipc';
  import Toggle from '../Toggle.svelte';

  let { prefs, patch }: { prefs: AppPreferences; patch: (c: Partial<AppPreferences>) => void } = $props();

  const structures = [
    ['Concise', 'Concise'],
    ['Structured', 'Structured'],
    ['CodeFirst', 'Code first'],
    ['Star', 'STAR'],
  ] as const;
  const LANGUAGES = ['python', 'javascript', 'typescript', 'java', 'c++', 'c#', 'go', 'rust', 'kotlin', 'swift', 'sql'];
  const languages = $derived(LANGUAGES.includes(prefs.coding_language) ? LANGUAGES : [prefs.coding_language, ...LANGUAGES]);

  // svelte-ignore state_referenced_locally
  let instructions = $state(prefs.custom_instructions);
  const dirty = $derived(instructions !== prefs.custom_instructions);
  let saved = $state(false);
  function saveInstructions() {
    patch({ custom_instructions: instructions });
    saved = true;
    setTimeout(() => (saved = false), 2000);
  }
</script>

<section class="card">
  <h2>Structure</h2>
  <div class="segmented" role="radiogroup" aria-label="Response structure">
    {#each structures as [value, label]}
      <button type="button" role="radio" aria-checked={prefs.response_structure === value} onclick={() => patch({ response_structure: value })}>{label}</button>
    {/each}
  </div>
</section>

<section class="card">
  <h2>Code</h2>
  <label class="field" style="margin-top:0">
    <span>Coding language</span>
    <select value={prefs.coding_language} onchange={(e) => patch({ coding_language: e.currentTarget.value })}>
      {#each languages as l}<option value={l}>{l}</option>{/each}
    </select>
    <small>Answers to coding questions use this language.</small>
  </label>
</section>

<section class="card">
  <h2>Custom instructions</h2>
  <form class="stack" onsubmit={(e) => (e.preventDefault(), saveInstructions())}>
    <textarea rows="5" aria-label="Custom instructions" bind:value={instructions} placeholder="For example: keep answers under 90 seconds spoken, and mention trade-offs."></textarea>
    <div class="inline">
      <button class="btn" type="submit" disabled={!dirty}>Save instructions</button>
      {#if saved}<span class="status" role="status" data-ok>Saved.</span>{/if}
    </div>
  </form>
</section>

<section class="card">
  <h2>Answer text size</h2>
  <div class="inline">
    <input type="range" min="13" max="24" step="1" aria-label="Answer text size" value={prefs.answer_font_px} oninput={(e) => patch({ answer_font_px: Number(e.currentTarget.value) })} style="flex:1;padding:0" />
    <span class="status" aria-live="polite">{prefs.answer_font_px} px</span>
  </div>
</section>

<section class="card list">
  <Toggle label="Answer automatically" hint="Answer as soon as a question ends." on={prefs.auto_answer} change={(v) => patch({ auto_answer: v })} />
  <Toggle label="Show captions" hint="Live captions in the overlay." on={prefs.show_captions} change={(v) => patch({ show_captions: v })} />
  <Toggle label="Save history" hint="Keep answers on this computer." on={prefs.save_history} change={(v) => patch({ save_history: v })} />
</section>
