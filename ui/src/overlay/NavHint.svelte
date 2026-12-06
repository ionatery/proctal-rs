<script lang="ts">
  // Presentation only: Rust owns the keys.
</script>

<!-- Shown while the navigate-overlay shortcut keys are live (Rust unregisters them after 20 s idle). -->
<div class="nav-hint" role="status" aria-live="polite">
  <b>Navigate overlay</b>
  <span><kbd>Tab</kbd> <kbd>→</kbd> next</span>
  <span><kbd>Shift</kbd>+<kbd>Tab</kbd> <kbd>←</kbd> previous</span>
  <span><kbd>Enter</kbd> <kbd>Space</kbd> press</span>
  <span><kbd>↑</kbd> <kbd>↓</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> scroll</span>
  <span><kbd>Esc</kbd> done</span>
</div>

<style>
  .nav-hint {
    position: absolute;
    inset: auto var(--s3) var(--s3) var(--s3);
    z-index: 6;
    display: flex;
    flex-wrap: wrap;
    gap: 4px var(--s3);
    padding: var(--s2) var(--s3);
    border: var(--hair) solid var(--ember);
    border-radius: var(--r-group);
    background: color-mix(in srgb, var(--surface-raised) 92%, transparent);
    font-size: var(--fs-sm);
    pointer-events: none;
    box-shadow: var(--shadow-2);
  }
  b { color: var(--ember); }
  kbd { font: 600 var(--fs-xs) var(--font-mono); padding: 1px 5px; border-radius: 5px; border: var(--hair) solid var(--hairline-strong); background: var(--code-bg); }
</style>
