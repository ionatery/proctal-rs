<script lang="ts">
  import { onMount } from 'svelte';
  import type { AttachmentThumb } from '../bindings/AttachmentThumb';
  import { addImage, getImageBytes, MAX_IMAGES, perform } from '../ipc';

  /** Larger preview with a simple crop: drag a rectangle, then "Use crop" attaches the cropped copy and removes the original. */
  let { image, count, onclose, onerror }: { image: AttachmentThumb; count: number; onclose: () => void; onerror: (message: string) => void } = $props();

  // svelte-ignore state_referenced_locally
  let src = $state(image.data_url);
  let original: Uint8Array | null = null;
  let objectUrl = '';
  let img: HTMLImageElement | undefined = $state();
  let sel = $state<{ x: number; y: number; w: number; h: number } | null>(null);
  let anchor: { x: number; y: number } | null = null;
  let busy = $state(false);
  const MIN = 12;
  const canCrop = $derived(!!sel && sel.w >= MIN && sel.h >= MIN && !busy);

  onMount(() => {
    void getImageBytes(image.id).then((bytes) => {
      if (!bytes) return;
      original = bytes;
      objectUrl = URL.createObjectURL(new Blob([bytes as BlobPart]));
      src = objectUrl;
    });
    return () => objectUrl && URL.revokeObjectURL(objectUrl);
  });

  const point = (e: PointerEvent) => {
    const r = img!.getBoundingClientRect();
    return { x: Math.min(Math.max(e.clientX - r.left, 0), r.width), y: Math.min(Math.max(e.clientY - r.top, 0), r.height) };
  };
  function down(e: PointerEvent) {
    if (!img || e.button !== 0) return;
    try {
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      /* synthetic or already-ended pointer: the drag still works inside the stage */
    }
    anchor = point(e);
    sel = { ...anchor, w: 0, h: 0 };
  }
  function move(e: PointerEvent) {
    if (!anchor) return;
    const p = point(e);
    sel = { x: Math.min(anchor.x, p.x), y: Math.min(anchor.y, p.y), w: Math.abs(p.x - anchor.x), h: Math.abs(p.y - anchor.y) };
  }
  const up = () => (anchor = null);

  async function crop() {
    if (!img || !sel || busy) return;
    busy = true;
    try {
      const r = img.getBoundingClientRect();
      const sx = img.naturalWidth / r.width;
      const sy = img.naturalHeight / r.height;
      const canvas = document.createElement('canvas');
      canvas.width = Math.max(1, Math.round(sel.w * sx));
      canvas.height = Math.max(1, Math.round(sel.h * sy));
      canvas.getContext('2d')!.drawImage(img, sel.x * sx, sel.y * sy, sel.w * sx, sel.h * sy, 0, 0, canvas.width, canvas.height);
      const blob = await new Promise<Blob | null>((res) => canvas.toBlob(res, 'image/png'));
      if (!blob) throw new Error('Couldn’t crop that image.');
      const bytes = new Uint8Array(await blob.arrayBuffer());
      if (count >= MAX_IMAGES) {
        // At the limit: make room first, and put the original back if the crop is refused.
        await perform({ kind: 'RemoveImage', id: image.id });
        try {
          await addImage(bytes);
        } catch (e) {
          if (original) await addImage(original).catch(() => {});
          throw e;
        }
      } else {
        await addImage(bytes);
        await perform({ kind: 'RemoveImage', id: image.id });
      }
      onclose();
    } catch (e) {
      onerror(e instanceof Error ? e.message : String(e));
    } finally {
      busy = false;
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && onclose()} />

<div class="viewer" role="dialog" aria-modal="true" aria-label="Image preview">
  <div class="stage" onpointerdown={down} onpointermove={move} onpointerup={up} onpointercancel={up} role="presentation">
    <div class="frame">
      <img bind:this={img} {src} alt="Larger preview" draggable="false" />
      {#if sel && sel.w > 0}
        <div class="vsel" style:left="{sel.x}px" style:top="{sel.y}px" style:width="{sel.w}px" style:height="{sel.h}px"></div>
      {/if}
    </div>
  </div>
  <div class="vbar">
    <span class="vhint">{sel && sel.w >= MIN ? 'Keep this area?' : 'Drag on the image to choose an area to keep.'}</span>
    <button type="button" class="b primary" disabled={!canCrop} onclick={crop}>{busy ? 'Cropping…' : 'Use crop'}</button>
    <button type="button" class="b" disabled={!sel} onclick={() => (sel = null)}>Reset</button>
    <button type="button" class="b" onclick={onclose}>Close</button>
  </div>
</div>

<style>
  .viewer { position: fixed; inset: 0; z-index: 30; display: flex; flex-direction: column; gap: var(--s2); padding: var(--s3); background: var(--surface); border-radius: inherit; }
  .stage { flex: 1; min-height: 0; display: grid; place-items: center; overflow: hidden; touch-action: none; cursor: crosshair; }
  .frame { position: relative; display: inline-block; line-height: 0; }
  .frame img { max-width: calc(100vw - 2 * var(--s3)); max-height: calc(100vh - 70px); display: block; border-radius: var(--r-control); user-select: none; -webkit-user-select: none; }
  .vsel { position: absolute; border: 2px solid var(--ember); background: color-mix(in srgb, var(--ember) 18%, transparent); box-shadow: 0 0 0 9999px rgb(0 0 0 / 0.45); pointer-events: none; }
  .vbar { flex: none; display: flex; align-items: center; gap: var(--s2); flex-wrap: wrap; }
  .vhint { flex: 1; min-width: 12ch; color: var(--text-2); font-size: var(--fs-sm); }
  .b { height: 30px; padding: 0 12px; border: var(--hair) solid var(--hairline); border-radius: var(--r-pill); background: color-mix(in srgb, var(--text) 8%, transparent); }
  .b.primary { border-color: transparent; background: var(--ember-fill); color: var(--ember-ink); font-weight: 600; }
  .b:disabled { opacity: 0.5; }
</style>
