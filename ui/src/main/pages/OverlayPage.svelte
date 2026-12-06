<script lang="ts">
  import { onMount } from 'svelte';
  import { getPrefs, setOverlayOpacity, type AppPreferences } from '../../ipc';
  import { formatAccelerator } from '../shortcuts';
  import Toggle from '../Toggle.svelte';

  let { prefs, patch }: { prefs: AppPreferences; patch: (c: Partial<AppPreferences>) => void } = $props();

  const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
  // The overlay owns its opacity (it can change from the overlay or the adjust keys), so read it fresh.
  // svelte-ignore state_referenced_locally
  let pct = $state(Math.round(prefs.overlay_opacity * 100));
  const adjust = $derived(prefs.hotkeys.adjust_overlay);

  onMount(() => {
    void getPrefs().then((p) => (pct = Math.round(p.overlay_opacity * 100)));
    const onOpacity = (e: Event) => (pct = Math.round((e as CustomEvent<number>).detail * 100));
    window.addEventListener('proctal:opacity', onOpacity);
    return () => window.removeEventListener('proctal:opacity', onOpacity);
  });
</script>

<section class="card">
  <h2>Opacity</h2>
  <div class="inline">
    <input
      type="range"
      min="35"
      max="100"
      step="1"
      aria-label="Overlay opacity"
      aria-valuetext="{pct} percent"
      value={pct}
      oninput={(e) => {
        pct = Number(e.currentTarget.value);
        void setOverlayOpacity(pct / 100, false);
      }}
      onchange={() => setOverlayOpacity(pct / 100, true)}
      style="flex:1;padding:0"
    />
    <span class="status" aria-live="polite">{pct}%</span>
  </div>
  <small class="hint">Lower it to make the whole overlay see-through, so the windows behind it show. Lower values are harder to read.</small>
</section>

<section class="card">
  <h2>Position and size</h2>
  <p class="status" style="margin:0">
    The overlay lets clicks through to the app underneath. Press the "Interact with the overlay" shortcut first, then drag the top bar to move it or drag an edge to resize it; Proctal remembers where you left it.
    {#if adjust}
      To fine-tune without the mouse, press <kbd>{formatAccelerator(adjust, mac)}</kbd>, then use the arrow keys to move, Shift and the arrows to resize, + or - for opacity, and [ or ] for the answer text size.
      Enter or Escape finishes (it also ends by itself after 10 seconds).
    {:else}
      Set an “Adjust overlay” shortcut in Shortcuts to fine-tune with the keyboard.
    {/if}
  </p>
</section>

<section class="card list">
  <Toggle label="Show captions" hint="Live captions in the overlay." on={prefs.show_captions} change={(v) => patch({ show_captions: v })} />
  <Toggle label="Hide from screen sharing" hint="Hide the overlay from screen capture and screen sharing where your system supports it. Takes effect straight away." on={prefs.screen_share_privacy} change={(v) => patch({ screen_share_privacy: v })} />
</section>

<style>
  kbd { font: inherit; font-weight: 600; }
</style>
