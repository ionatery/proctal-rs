<script lang="ts">
  import type { ContextDocument } from '../bindings/ContextDocument';
  import type { DocKind } from '../bindings/DocKind';

  let {
    doc,
    open = false,
    isNew = false,
    onsave,
    ondelete,
    oncancel,
  }: {
    doc: ContextDocument;
    open?: boolean;
    isNew?: boolean;
    onsave: (d: ContextDocument) => Promise<void>;
    ondelete?: () => Promise<void>;
    oncancel?: () => void;
  } = $props();

  const KINDS: [DocKind, string][] = [
    ['Resume', 'Résumé'],
    ['JobDescription', 'Job description'],
    ['Notes', 'Notes'],
  ];
  const kindLabel = (k: DocKind) => KINDS.find(([v]) => v === k)![1];

  // svelte-ignore state_referenced_locally
  let draft = $state({ title: doc.title, kind: doc.kind, text: doc.text });
  // svelte-ignore state_referenced_locally
  let expanded = $state(open || isNew);
  let busy = $state(false);
  let confirming = $state(false);
  let error = $state('');
  const dirty = $derived(isNew || draft.title !== doc.title || draft.kind !== doc.kind || draft.text !== doc.text);
  const valid = $derived(draft.text.trim().length > 0);
  const uid = $props.id();

  async function run(fn: () => Promise<void>) {
    busy = true;
    error = '';
    try {
      await fn();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }
  const save = () => run(() => onsave({ ...doc, title: draft.title.trim() || kindLabel(draft.kind), kind: draft.kind, text: draft.text }));
  const del = () => run(async () => ondelete?.());
</script>

<section class="card doc" aria-label={doc.title || 'New document'}>
  {#if !isNew}
    <button type="button" class="head" aria-expanded={expanded} aria-controls="{uid}-body" onclick={() => (expanded = !expanded)}>
      <span class="chip">{kindLabel(doc.kind)}</span>
      <span class="title">{doc.title}</span>
      <span class="meta">{doc.text.length.toLocaleString()} characters</span>
      <span class="chev" class:open={expanded} aria-hidden="true">›</span>
    </button>
  {:else}
    <h2>Paste text</h2>
  {/if}
  {#if expanded}
    <form id="{uid}-body" class="stack body" onsubmit={(e) => (e.preventDefault(), save())}>
      <div class="grid">
        <label class="field" style="margin-top:0">
          <span>Title</span>
          <input bind:value={draft.title} placeholder="Name this document" />
        </label>
        <div class="field" style="margin-top:0">
          <span id="{uid}-k">Type</span>
          <div class="segmented" role="radiogroup" aria-labelledby="{uid}-k">
            {#each KINDS as [v, l]}
              <button type="button" role="radio" aria-checked={draft.kind === v} onclick={() => (draft.kind = v)}>{l}</button>
            {/each}
          </div>
        </div>
      </div>
      <textarea rows="9" aria-label="Document text" bind:value={draft.text} placeholder="Paste or type the text here."></textarea>
      <div class="inline wrap">
        <button class="btn" type="submit" disabled={!dirty || !valid || busy}>{isNew ? 'Add document' : 'Save'}</button>
        {#if isNew}
          <button class="btn ghost" type="button" onclick={oncancel}>Cancel</button>
        {:else if confirming}
          <span class="status">Delete this document?</span>
          <button class="btn danger" type="button" disabled={busy} onclick={del}>Delete</button>
          <button class="btn ghost" type="button" onclick={() => (confirming = false)}>Keep</button>
        {:else}
          <button class="btn ghost" type="button" onclick={() => (confirming = true)}>Delete…</button>
        {/if}
        {#if error}<span class="status" data-err role="alert">{error}</span>{/if}
      </div>
    </form>
  {/if}
</section>

<style>
  .doc { padding: 0; overflow: hidden; }
  .doc :global(h2) { padding: var(--s4) var(--s4) 0; }
  .head { all: unset; box-sizing: border-box; display: flex; align-items: center; gap: var(--s3); width: 100%; padding: var(--s3) var(--s4); cursor: default; }
  .head:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
  .title { flex: 1; min-width: 0; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { color: var(--text-2); font-size: 12px; }
  .chev { color: var(--text-2); transition: transform var(--dur-morph) var(--ease-spring); }
  .chev.open { transform: rotate(90deg); }
  .body { padding: 0 var(--s4) var(--s4); }
  .wrap { flex-wrap: wrap; }
</style>
