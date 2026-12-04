<script lang="ts">
  import type { AttachmentThumb } from '../bindings/AttachmentThumb';
  import { perform } from '../ipc';

  let { images, label = 'Attached images' }: { images: AttachmentThumb[]; label?: string } = $props();
</script>

{#if images.length > 0}
  <ul class="thumbs" aria-label={label}>
    {#each images as img, i (img.id)}
      <li class="thumb">
        <img src={img.data_url} alt="Attached image {i + 1}" width={img.width} height={img.height} />
        <button type="button" class="x" aria-label="Remove image {i + 1}" onclick={() => perform({ kind: 'RemoveImage', id: img.id })}>×</button>
      </li>
    {/each}
  </ul>
{/if}

<style>
  .thumbs { display: flex; gap: var(--s2); flex: none; overflow-x: auto; padding: 8px 6px 2px 0; margin: 0; list-style: none; }
  .thumb { position: relative; display: inline-block; flex: none; }
  .thumb img { height: 48px; width: auto; border-radius: var(--r-control); border: var(--hair) solid var(--hairline-strong); display: block; box-shadow: var(--shadow-1); }
  .x { position: absolute; top: -6px; right: -6px; width: 20px; height: 20px; border-radius: 50%; border: 0; background: var(--text); color: var(--surface); line-height: 1; padding: 0; cursor: pointer; }
  @media (forced-colors: active) {
    .x { background: ButtonFace; color: ButtonText; border: 1px solid ButtonText; }
  }
</style>
