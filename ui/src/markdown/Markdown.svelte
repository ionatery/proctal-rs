<script lang="ts">
  import { onMount } from 'svelte';
  import { openLink } from '../ipc';
  import { loadEnhancers, onEnhanced } from './enhance';
  import { StreamingMarkdown } from './stream';
  import './markdown.css';

  let { text, streaming = false }: { text: string; streaming?: boolean } = $props();

  const sm = new StreamingMarkdown();
  // Bumped once KaTeX/Shiki finish loading so already-frozen blocks are re-rendered with them.
  let enhanced = $state(0);
  let seen = 0;

  const view = $derived.by(() => {
    if (enhanced !== seen) {
      seen = enhanced;
      sm.reset();
    }
    return sm.update(text);
  });

  onMount(() => {
    const off = onEnhanced(() => enhanced++);
    void loadEnhancers();
    return off;
  });

  function onclick(e: MouseEvent) {
    const target = e.target as Element | null;
    const copy = target?.closest<HTMLButtonElement>('button.code-copy');
    if (copy) {
      const code = copy.closest('.code-block')?.querySelector('pre code')?.textContent ?? '';
      void navigator.clipboard?.writeText(code).then(() => {
        copy.textContent = 'Copied';
        copy.dataset.copied = '';
        setTimeout(() => {
          copy.textContent = 'Copy';
          delete copy.dataset.copied;
        }, 1500);
      });
      return;
    }
    const url = target?.closest<HTMLElement>('button.md-link')?.dataset.url;
    if (url) {
      e.preventDefault();
      void openLink(url);
    }
  }
</script>

<!-- Link clicks are real <button>s (keyboard accessible); the handler only delegates. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="md selectable" class:streaming {onclick}>
  {#each view.frozen as html, i (i)}
    <div class="md-block">{@html html}</div>
  {/each}
  {#if view.tail}
    <div class="md-block">{@html view.tail}</div>
  {/if}
</div>
