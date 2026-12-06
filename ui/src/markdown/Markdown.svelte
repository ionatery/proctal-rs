<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { copyText, openLink } from '../ipc';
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

  // Scroll shadows: mark horizontally scrollable code/maths with which edges have more content.
  let root: HTMLDivElement | undefined = $state();
  let raf = 0;
  const edges = (el: HTMLElement) => {
    el.toggleAttribute('data-sl', el.scrollLeft > 1);
    el.toggleAttribute('data-sr', el.scrollLeft + el.clientWidth < el.scrollWidth - 1);
  };
  const scrollers = () => root?.querySelectorAll<HTMLElement>('.code-block pre, .math-block, .md-block:has(> table)') ?? [];
  function refreshEdges() {
    cancelAnimationFrame(raf);
    raf = requestAnimationFrame(() => scrollers().forEach(edges));
  }
  $effect(() => {
    view;
    void tick().then(refreshEdges);
  });

  // One keyed list (frozen blocks, then the open tail) so a block keeps its element when it freezes.
  const blocks = $derived(view.tail ? [...view.frozen, view.tail] : view.frozen);

  onMount(() => {
    const off = onEnhanced(() => enhanced++);
    void loadEnhancers();
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(refreshEdges);
    if (root) ro?.observe(root);
    return () => {
      off();
      ro?.disconnect();
      cancelAnimationFrame(raf);
    };
  });

  function onclick(e: MouseEvent) {
    const target = e.target as Element | null;
    const copy = target?.closest<HTMLButtonElement>('button.code-copy');
    if (copy) {
      const code = copy.closest('.code-block')?.querySelector('pre code')?.textContent ?? '';
      // Through Rust: the webview's clipboard refuses writes while the (non-activating)
      // overlay has no focus, e.g. when Copy is pressed from navigate mode.
      void copyText(code).then(
        () => {
          copy.textContent = 'Copied';
          copy.dataset.copied = '';
          setTimeout(() => {
            copy.textContent = 'Copy';
            delete copy.dataset.copied;
          }, 1600);
        },
        () => {
          copy.textContent = 'Copy failed';
          setTimeout(() => (copy.textContent = 'Copy'), 1600);
        },
      );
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
<div class="md selectable" class:streaming {onclick} bind:this={root} onscrollcapture={(e) => e.target instanceof HTMLElement && edges(e.target)}>
  {#each blocks as html, i (i)}
    <div class="md-block">{@html html}</div>
  {/each}
</div>
