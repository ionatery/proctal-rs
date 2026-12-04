<script lang="ts">
  import './practice.css';

  /** The "your turn" ring: `remaining` seconds left out of `total` (the largest value seen). */
  let { remaining, total }: { remaining: number; total: number } = $props();
  const p = $derived(total > 0 ? Math.min(1, Math.max(0, remaining / total)) : 1);
  const mmss = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
</script>

<div class="ring" style:--p={p} data-low={remaining <= 10 && total > 10 ? "" : undefined} role="timer" aria-label="Time left in your turn">
  <span class="ring-t">{mmss(remaining)}</span>
  <span class="ring-l">your turn</span>
</div>
