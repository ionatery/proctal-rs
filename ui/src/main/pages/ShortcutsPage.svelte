<script lang="ts">
  import { toast } from '../toast.svelte';
  import type { HotkeyMap } from '../../bindings/HotkeyMap';
  import { setPrefs, type AppPreferences } from '../../ipc';
  import { captureAccelerator, findConflicts, formatAccelerator, type HotkeyId } from '../shortcuts';

  let { prefs, onsaved }: { prefs: AppPreferences; onsaved: (p: AppPreferences) => void } = $props();

  const rows: { id: HotkeyId; label: string; hint: string }[] = [
    { id: 'show_hide', label: 'Show or hide the overlay', hint: 'Works from any app.' },
    { id: 'listen', label: 'Start or stop listening', hint: '' },
    { id: 'answer', label: 'Answer the last question', hint: '' },
    { id: 'capture', label: 'Capture the screen', hint: '' },
    { id: 'answer_images', label: 'Answer from the images only', hint: 'Answers from the attached screenshots and ignores any spoken question. The Answer key combines both.' },
    { id: 'practice', label: 'Start a practice session', hint: '' },
    { id: 'navigate_overlay', label: 'Navigate the overlay', hint: 'Then Tab or the arrows move between buttons, Enter presses, Page Up/Down scroll, Esc finishes.' },
    { id: 'focus_overlay', label: 'Interact with the overlay', hint: 'Makes the overlay clickable and lets you type in it; press again (or Esc) to finish. Otherwise clicks pass through it to the app underneath, and it never takes focus.' },
    { id: 'adjust_overlay', label: 'Adjust the overlay', hint: 'Then arrows move it, Shift+arrows resize, + and - fade it, [ and ] change the text size, Enter finishes.' },
  ];
  const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);

  // svelte-ignore state_referenced_locally
  let draft = $state<HotkeyMap>({ ...prefs.hotkeys });
  const conflicts = $derived(findConflicts(draft));
  const dirty = $derived(rows.some((r) => draft[r.id] !== prefs.hotkeys[r.id]));
  const blocked = $derived(Object.keys(conflicts).length > 0);

  let recording = $state<HotkeyId | null>(null);
  let message = $state<{ id: HotkeyId; text: string } | null>(null);
  let saving = $state(false);

  function startRecording(id: HotkeyId) {
    recording = id;
    message = null;
  }
  function onKey(e: KeyboardEvent, id: HotkeyId) {
    if (recording !== id) return;
    const r = captureAccelerator(e, mac);
    if (r.ok === 'pending') {
      e.preventDefault();
      return;
    }
    // Plain Tab (and Shift+Tab) keep working so the keyboard never gets trapped.
    if (e.code === 'Tab' && !e.ctrlKey && !e.metaKey && !e.altKey) {
      recording = null;
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    if (r.ok === 'cancel') recording = null;
    else if (r.ok === true) {
      draft[id] = r.accelerator;
      recording = null;
    } else message = { id, text: r.reason };
  }
  function clear(id: HotkeyId) {
    draft[id] = null;
  }

  async function save() {
    saving = true;
    const next: AppPreferences = { ...($state.snapshot(prefs) as AppPreferences), hotkeys: $state.snapshot(draft) as HotkeyMap };
    try {
      await setPrefs(next);
      onsaved(next);
      toast('Shortcuts saved');
    } catch (e) {
      const text = e instanceof Error ? e.message : String(e);
      // Rust names the rejected accelerator in its message: show it on that row and revert the field.
      const bad = rows.filter((r) => draft[r.id] && draft[r.id] !== prefs.hotkeys[r.id] && text.includes(draft[r.id]!));
      const [first] = bad;
      if (first) {
        for (const r of bad) draft[r.id] = prefs.hotkeys[r.id];
        message = { id: first.id, text };
      } else {
        toast(text, 'err');
      }
    } finally {
      saving = false;
    }
  }
</script>

<section class="card list">
  {#each rows as r (r.id)}
    <div class="row sc">
      <div class="row-text">
        <span id="sc-{r.id}">{r.label}</span>
        {#if conflicts[r.id]}<small class="warn" role="alert">{conflicts[r.id]}</small>
        {:else if message?.id === r.id}<small class="warn" role="alert">{message.text}</small>
        {:else if recording === r.id}<small>Press the new combination. Escape cancels.</small>
        {:else if r.hint}<small>{r.hint}</small>{/if}
      </div>
      <div class="inline">
        <button
          type="button"
          class="capture"
          class:rec={recording === r.id}
          aria-labelledby="sc-{r.id}"
          onclick={() => startRecording(r.id)}
          onkeydown={(e) => onKey(e, r.id)}
          onblur={() => recording === r.id && (recording = null)}
        >
          {#if recording === r.id}Recording…{:else if draft[r.id]}<kbd>{formatAccelerator(draft[r.id]!, mac)}</kbd>{:else}<span class="none">Not set</span>{/if}
        </button>
        <button type="button" class="btn ghost" aria-label="Clear {r.label}" disabled={!draft[r.id]} onclick={() => clear(r.id)}>Clear</button>
      </div>
    </div>
  {/each}
</section>

<div class="actions">
  <button class="btn" type="button" disabled={!dirty || blocked || saving} onclick={save}>{saving ? 'Saving…' : 'Save shortcuts'}</button>
  {#if blocked}<span class="status" data-err>Fix the conflicts to save.</span>{/if}
</div>
{#if mac}
  <p class="hint">Use a function key by itself or include Command or Control.</p>
{:else}
  <p class="hint">Use a function key by itself (not F12) or include Control or the Windows key. Alt alone can type characters.</p>
{/if}

<style>
  .capture { min-width: 150px; padding: 5px var(--s3); border-radius: var(--r-control); border: var(--hair) solid var(--hairline-strong); background: var(--surface); text-align: center; }
  .capture.rec { border-color: var(--ember); box-shadow: 0 0 0 3px color-mix(in srgb, var(--ember) 25%, transparent); color: var(--ember); }
  .capture:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
  kbd { font: inherit; font-weight: 600; letter-spacing: 0.02em; }
  .none { color: var(--text-2); }
  .warn { color: var(--critique); }
  .hint { margin-top: 0; }
</style>
