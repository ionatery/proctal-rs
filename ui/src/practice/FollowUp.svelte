<script lang="ts">
  import { tick } from 'svelte';
  import { followUp, setEditorFocus } from '../ipc';

  /**
   * Suggested follow-up chips plus a compact "Ask a follow-up…" field. In the overlay the field
   * is a button until clicked. The overlay never takes focus on a click: typing there needs
   * overlay focus mode (its shortcut), which focuses this field when it is open. Sending or
   * Esc ends focus mode. Chips never need focus.
   */
  let { suggestions = [], overlay = false }: { suggestions?: string[]; overlay?: boolean } = $props();

  let editing = $state(false);
  let text = $state('');
  let input: HTMLInputElement | undefined = $state();

  async function open() {
    // Opening the box is a request to type: in the overlay that needs focus mode (from a
    // click it is already on; from navigate mode's Enter it starts it).
    editing = true;
    await tick();
    // After the field exists, so focus mode focuses this field rather than opening Ask.
    if (overlay) await setEditorFocus(true);
    input?.focus();
  }
  /** Collapses the box. `finish` (Esc, Cancel, send) also ends overlay focus mode; a blur
   *  (clicking another control) keeps it, so the overlay stays clickable. */
  function close(finish = true) {
    editing = false;
    text = '';
    if (overlay && finish) void setEditorFocus(false);
  }
  function send() {
    const t = text.trim();
    if (!t) return;
    void followUp(t);
    close();
  }
  const cls = $derived(overlay ? 'pill' : 'btn ghost');
  const primary = $derived(overlay ? 'pill primary' : 'btn');
</script>

<div class="followups" data-testid="followups">
  {#if suggestions.length}
    <ul class="chips" aria-label="Suggested follow-up questions">
      {#each suggestions as s (s)}
        <li><button type="button" class="fu-chip" onclick={() => followUp(s)}>{s}</button></li>
      {/each}
    </ul>
  {/if}
  {#if editing}
    <form class="ask-fu" onsubmit={(e) => (e.preventDefault(), send())}>
      <input
        bind:this={input}
        bind:value={text}
        maxlength="500"
        placeholder="Ask a follow-up…"
        aria-label="Follow-up question"
        onblur={() => !text.trim() && close(false)}
        onkeydown={(e) => {
          if (e.key === 'Escape') {
            e.preventDefault();
            close();
          }
        }}
      />
      <button type="submit" class={primary} disabled={!text.trim()}>Send</button>
      <button type="button" class={cls} onclick={() => close()}>Cancel</button>
    </form>
  {:else}
    <button type="button" class="fake" onclick={open}>Ask a follow-up…</button>
  {/if}
</div>

<style>
  .followups { display: grid; gap: var(--s2); margin-top: var(--s3); }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; margin: 0; padding: 0; list-style: none; }
  .fu-chip {
    border: var(--hair) solid color-mix(in srgb, var(--ember) 45%, var(--hairline));
    background: color-mix(in srgb, var(--ember) 9%, transparent);
    color: var(--text);
    border-radius: var(--r-pill);
    padding: 4px 11px;
    font-size: var(--fs-sm);
    line-height: 1.3;
    text-align: start;
    transition: background var(--dur-1) var(--ease);
  }
  .fu-chip:hover { background: color-mix(in srgb, var(--ember) 20%, transparent); }
  .fu-chip:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .fake {
    all: unset;
    box-sizing: border-box;
    width: 100%;
    padding: 6px var(--s3);
    border: var(--hair) solid var(--hairline-strong);
    border-radius: var(--r-pill);
    color: var(--text-2);
    font-size: var(--fs-sm);
    cursor: text;
  }
  .fake:hover { border-color: color-mix(in srgb, var(--text) 32%, transparent); }
  .fake:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
  .ask-fu { display: flex; gap: var(--s2); align-items: center; }
  .ask-fu input {
    flex: 1;
    min-width: 0;
    border: var(--hair) solid var(--hairline-strong);
    border-radius: var(--r-pill);
    padding: 5px var(--s3);
    background: color-mix(in srgb, var(--surface-raised) 70%, transparent);
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }
  .ask-fu input:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
</style>
