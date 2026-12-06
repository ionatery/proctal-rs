<script lang="ts">
  // Presentation only: Rust owns the keys. Fine nudge is Cmd on macOS (macOS 15 rejects
  // Option-only global shortcuts), Alt elsewhere.
  const mac = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform);
</script>

<!-- Shown while the adjust-overlay shortcut keys are live (Rust unregisters them after 10 s idle). -->
<div class="adjust-hint" role="status" aria-live="polite">
  <b>Adjust overlay</b>
  <span><kbd>←↑↓→</kbd> move</span>
  <span><kbd>{mac ? '⌘' : 'Alt'}</kbd>+<kbd>←↑↓→</kbd> nudge</span>
  <span><kbd>Shift</kbd>+<kbd>←↑↓→</kbd> resize</span>
  <span><kbd>+</kbd> <kbd>-</kbd> opacity</span>
  <span><kbd>[</kbd> <kbd>]</kbd> text size</span>
  <span><kbd>Enter</kbd> or <kbd>Esc</kbd> done</span>
</div>

<style>
  .adjust-hint {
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
