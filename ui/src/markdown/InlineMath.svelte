<script lang="ts">
  import { onMount } from 'svelte';
  import { loadEnhancers, onEnhanced } from './enhance';
  import { renderInline } from './inline';

  /** Short text with inline `$..$` maths (captions, questions). Plain text when there is no `$`. */
  let { text }: { text: string } = $props();

  // Bumped once KaTeX has loaded so text that was showing its source is re-rendered.
  let loaded = $state(0);
  const html = $derived.by(() => {
    loaded;
    return renderInline(text);
  });

  onMount(() => onEnhanced(() => loaded++));
  $effect(() => {
    if (text.includes('$')) void loadEnhancers();
  });
</script>

<span class="inline-math">{@html html}</span>
