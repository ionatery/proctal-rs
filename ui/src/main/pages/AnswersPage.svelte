<script lang="ts">
  import { ANSWER_PX, CAPTION_PX, UI_SCALE } from '../../design/appearance';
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

  // The scale slider shows the dragged value at once but only applies on release (the zoom would move the slider under the pointer).
  // svelte-ignore state_referenced_locally
  let scale = $state<number>(prefs.ui_scale_pct);
  $effect(() => {
    scale = prefs.ui_scale_pct;
  });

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

<section class="card" aria-labelledby="textsize-h">
  <h2 id="textsize-h">Text size</h2>
  <div class="sizes">
    <label for="sz-answer">Answers</label>
    <input id="sz-answer" type="range" min={ANSWER_PX.min} max={ANSWER_PX.max} step="1" value={prefs.answer_font_px} aria-valuetext="{prefs.answer_font_px} pixels" oninput={(e) => patch({ answer_font_px: Number(e.currentTarget.value) })} />
    <span class="status tnum" aria-hidden="true">{prefs.answer_font_px} px</span>

    <label for="sz-caption">Captions</label>
    <input id="sz-caption" type="range" min={CAPTION_PX.min} max={CAPTION_PX.max} step="1" value={prefs.caption_font_px} aria-valuetext="{prefs.caption_font_px} pixels" oninput={(e) => patch({ caption_font_px: Number(e.currentTarget.value) })} />
    <span class="status tnum" aria-hidden="true">{prefs.caption_font_px} px</span>

    <label for="sz-scale">Whole interface</label>
    <input
      id="sz-scale"
      type="range"
      min={UI_SCALE.min}
      max={UI_SCALE.max}
      step="5"
      value={scale}
      aria-valuetext="{scale} percent"
      oninput={(e) => (scale = Number(e.currentTarget.value))}
      onchange={() => patch({ ui_scale_pct: scale })}
    />
    <span class="status tnum" aria-hidden="true">{scale}%</span>
  </div>
  <div class="preview" aria-label="Preview">
    <p class="pv-answer" style:font-size="{prefs.answer_font_px}px">Answer text looks like this: a clear first sentence, then the detail.</p>
    <p class="pv-caption" style:font-size="{prefs.caption_font_px}px"><b>Interviewer</b> Caption text looks like this while you listen.</p>
  </div>
  <small class="hint">Answer and caption sizes change in the overlay as you drag. The interface scale applies when you let go, to both windows. In the overlay you can also use A− / A+ in the More menu, or <kbd>[</kbd> and <kbd>]</kbd> in adjust mode.</small>
</section>

<section class="card list">
  <Toggle label="Answer automatically" hint="Answer as soon as a question ends." on={prefs.auto_answer} change={(v) => patch({ auto_answer: v })} />
  <Toggle label="Show captions" hint="Live captions in the overlay." on={prefs.show_captions} change={(v) => patch({ show_captions: v })} />
  <Toggle label="Suggest follow-up questions" hint="After each answer, show likely follow-ups you can click." on={prefs.suggest_follow_ups} change={(v) => patch({ suggest_follow_ups: v })} />
  <Toggle label="Understand spoken maths" hint="Turn phrases like “x squared over two” in captions into formulas." on={prefs.spoken_math} change={(v) => patch({ spoken_math: v })} />
  <Toggle label="Save history" hint="Keep answers on this computer." on={prefs.save_history} change={(v) => patch({ save_history: v })} />
</section>

<style>
  .sizes { display: grid; grid-template-columns: 9em 1fr 3.5em; align-items: center; gap: var(--s3); }
  .sizes input { padding: 0; min-width: 0; }
  .sizes .status { text-align: end; }
  .preview { margin-top: var(--s4); padding: var(--s3); border-radius: var(--r-control); background: var(--surface); border: var(--hair) solid var(--hairline); display: grid; gap: var(--s2); }
  .preview p { margin: 0; line-height: var(--answer-lh); }
  .pv-caption b { color: var(--text-2); margin-inline-end: 6px; }
  kbd { font: inherit; font-weight: 600; }
</style>
