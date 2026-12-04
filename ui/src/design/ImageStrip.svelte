<script lang="ts">
  import type { Component } from 'svelte';
  import type { AttachmentThumb } from '../bindings/AttachmentThumb';
  import { MAX_IMAGES, perform, reorderImages } from '../ipc';

  let { images, label = 'Attached images', onerror = () => {} }: { images: AttachmentThumb[]; label?: string; onerror?: (message: string) => void } = $props();

  // The viewer (preview and crop) loads on first use so it costs nothing until then.
  type ViewerProps = { image: AttachmentThumb; count: number; onclose: () => void; onerror: (m: string) => void };
  let Viewer = $state<Component<ViewerProps> | null>(null);
  let viewing = $state<AttachmentThumb | null>(null);
  async function open(img: AttachmentThumb) {
    Viewer ??= (await import('./ImageViewer.svelte')).default as unknown as Component<ViewerProps>;
    viewing = img;
  }

  // Drag to reorder: the new order shows at once, then Rust re-attaches the originals in that order.
  let local = $state<AttachmentThumb[] | null>(null);
  $effect(() => {
    images;
    local = null;
  });
  const shown = $derived(local ?? images);
  let dragging = $state<number | null>(null);
  let over = $state<number | null>(null);

  function drop(to: number) {
    const from = dragging;
    dragging = over = null;
    if (from === null || from === to) return;
    const next = [...shown];
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved!);
    local = next;
    reorderImages(next.map((i) => i.id)).catch((e) => {
      local = null;
      onerror(e instanceof Error ? e.message : String(e));
    });
  }
</script>

{#if images.length > 0}
  <ul class="thumbs" aria-label={label}>
    {#each shown as img, i (img.id)}
      <li
        class="thumb"
        class:dragging={dragging === i}
        class:over={over === i && dragging !== i}
        draggable="true"
        ondragstart={(e) => {
          dragging = i;
          e.dataTransfer?.setData('text/plain', img.id);
          if (e.dataTransfer) e.dataTransfer.effectAllowed = 'move';
        }}
        ondragover={(e) => {
          if (dragging === null) return;
          e.preventDefault();
          over = i;
        }}
        ondrop={(e) => {
          if (dragging === null) return;
          e.preventDefault();
          e.stopPropagation();
          drop(i);
        }}
        ondragend={() => (dragging = over = null)}
      >
        <button type="button" class="open" aria-label="Preview image {i + 1}" title="Preview, crop. Drag to reorder." onclick={() => open(img)}>
          <img src={img.data_url} alt="Attached image {i + 1}" width={img.width} height={img.height} draggable="false" />
        </button>
        <button type="button" class="x" aria-label="Remove image {i + 1}" onclick={() => perform({ kind: 'RemoveImage', id: img.id })}>×</button>
      </li>
    {/each}
    <li class="count" class:full={images.length >= MAX_IMAGES} aria-live="polite">{images.length} of {MAX_IMAGES}{images.length >= MAX_IMAGES ? ' (limit)' : ''}</li>
  </ul>
{/if}

{#if viewing && Viewer}
  <Viewer image={viewing} count={images.length} onclose={() => (viewing = null)} {onerror} />
{/if}

<style>
  .thumbs { display: flex; align-items: center; gap: var(--s2); flex: none; overflow-x: auto; padding: 8px 6px 2px 0; margin: 0; list-style: none; }
  .thumb { position: relative; display: inline-block; flex: none; border-radius: var(--r-control); }
  .thumb.dragging { opacity: 0.45; }
  .thumb.over { outline: 2px solid var(--ember); outline-offset: 2px; }
  .open { all: unset; display: block; cursor: pointer; border-radius: var(--r-control); }
  .open:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .thumb img { height: 48px; width: auto; border-radius: var(--r-control); border: var(--hair) solid var(--hairline-strong); display: block; box-shadow: var(--shadow-1); }
  .x { position: absolute; top: -6px; right: -6px; width: 20px; height: 20px; border-radius: 50%; border: 0; background: var(--text); color: var(--surface); line-height: 1; padding: 0; cursor: pointer; }
  .count { flex: none; margin-inline-start: var(--s1); color: var(--text-2); font-size: var(--fs-xs); font-variant-numeric: tabular-nums; white-space: nowrap; }
  .count.full { color: var(--critique); }
  @media (forced-colors: active) {
    .x { background: ButtonFace; color: ButtonText; border: 1px solid ButtonText; }
  }
</style>
