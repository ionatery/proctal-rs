<script lang="ts">
  import { onMount } from 'svelte';
  import { deleteDocument, importDocument, listDocuments, saveDocument, type ContextDocument } from '../../ipc';
  import DocCard from '../DocCard.svelte';

  let docs = $state<ContextDocument[]>([]);
  let loaded = $state(false);
  let error = $state('');
  let importing = $state(false);
  let pasting = $state(false);
  let openId = $state<string | null>(null);
  let fileInput: HTMLInputElement | undefined = $state();

  const reload = async () => (docs = await listDocuments());
  onMount(() => void reload().catch((e) => (error = String(e))).finally(() => (loaded = true)));

  async function onFiles(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const files = [...(input.files ?? [])];
    input.value = '';
    importing = true;
    error = '';
    try {
      for (const f of files) {
        // The UI never parses: raw bytes go to Rust, which extracts the text.
        const d = await importDocument(f.name, new Uint8Array(await f.arrayBuffer()));
        openId = d.id;
      }
      await reload();
    } catch (err) {
      error = err instanceof Error ? err.message : String(err);
    } finally {
      importing = false;
    }
  }

  const blank = (): ContextDocument => ({ id: '', title: '', kind: 'Notes', text: '', imported_at: 0 });
  async function save(d: ContextDocument) {
    const saved = await saveDocument(d);
    pasting = false;
    openId = d.id ? null : saved.id;
    await reload();
  }
  async function remove(id: string) {
    await deleteDocument(id);
    await reload();
  }
</script>

<div class="actions">
  <input bind:this={fileInput} class="sr-only" type="file" multiple accept=".pdf,.docx,.txt,.md,.rtf" aria-label="Import documents" tabindex="-1" onchange={onFiles} />
  <button class="btn" type="button" disabled={importing} onclick={() => fileInput?.click()}>{importing ? 'Importing…' : 'Import file'}</button>
  <button class="btn ghost" type="button" disabled={pasting} onclick={() => (pasting = true)}>Paste text</button>
  <span class="status">PDF, Word, text or Markdown, up to 10 MB. Text is read on this computer.</span>
</div>
{#if error}<p class="status" data-err role="alert">{error}</p>{/if}

{#if pasting}
  <DocCard doc={blank()} isNew onsave={save} oncancel={() => (pasting = false)} />
{/if}

{#each docs as d (d.id + (openId === d.id ? '*' : ''))}
  <DocCard doc={d} open={openId === d.id} onsave={save} ondelete={() => remove(d.id)} />
{:else}
  {#if loaded && !pasting}
    <section class="card empty-state">
      <p>No documents yet. Add your résumé and the job description so practice questions are grounded in them.</p>
    </section>
  {/if}
{/each}
