<script lang="ts">
  import type { AppPreferences } from '../../ipc';
  import { toast } from '../toast.svelte';
  import Toggle from '../Toggle.svelte';

  let { prefs, patch }: { prefs: AppPreferences; patch: (c: Partial<AppPreferences>) => void } = $props();

  const structures = [
    ['Concise', 'Concise'],
    ['Structured', 'Structured'],
    ['CodeFirst', 'Code first'],
    ['Star', 'STAR'],
  ] as const;
  // Stored values are matched case-insensitively ("Python" from an older save is the same as "python"), so no duplicate option appears.
  const LANGUAGES = [['python', 'Python'], ['javascript', 'JavaScript'], ['typescript', 'TypeScript'], ['java', 'Java'], ['c++', 'C++'], ['c#', 'C#'], ['go', 'Go'], ['rust', 'Rust'], ['kotlin', 'Kotlin'], ['swift', 'Swift'], ['sql', 'SQL']] as const;
  const stored = $derived(prefs.coding_language.trim().toLowerCase());
  const languages = $derived(LANGUAGES.some(([id]) => id === stored) ? LANGUAGES : [[prefs.coding_language, prefs.coding_language] as const, ...LANGUAGES]);
  const selected = $derived(LANGUAGES.some(([id]) => id === stored) ? stored : prefs.coding_language);

  // svelte-ignore state_referenced_locally
  let instructions = $state(prefs.custom_instructions);
  const dirty = $derived(instructions !== prefs.custom_instructions);
  function saveInstructions() {
    patch({ custom_instructions: instructions });
    toast('Instructions saved');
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
    <select value={selected} onchange={(e) => patch({ coding_language: e.currentTarget.value })}>
      {#each languages as [id, label] (id)}<option value={id} selected={id === selected}>{label}</option>{/each}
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
  <Toggle label="Suggest follow-up questions" hint="After each answer, show likely follow-ups you can click." on={prefs.suggest_follow_ups} change={(v) => patch({ suggest_follow_ups: v })} />
  <Toggle label="Understand spoken maths" hint="Turn phrases like “x squared over two” in captions into formulas." on={prefs.spoken_math} change={(v) => patch({ spoken_math: v })} />
  <Toggle label="Save history" hint="Keep answers on this computer." on={prefs.save_history} change={(v) => patch({ save_history: v })} />
</section>
