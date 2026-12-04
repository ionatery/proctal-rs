<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from '../design/Icon.svelte';
  import { transition } from '../design/vt';
  import { captureScreen, getPrefs, hideOverlay, levels, perform, phase, setEditorFocus, showMainWindow, subscribe } from '../ipc';
  import Markdown from '../markdown/Markdown.svelte';
  import { OverlayStore } from './store.svelte';
  import './overlay.css';

  const store = new OverlayStore();

  let captionsOpen = $state(true);
  let askOpen = $state(false);
  let askText = $state('');
  let askInput: HTMLTextAreaElement | undefined = $state();
  let tray: HTMLElement | undefined = $state();
  let answerPx = $state(17);

  let scroller: HTMLDivElement | undefined = $state();
  let following = $state(true);
  let captionList: HTMLDivElement | undefined = $state();

  const kind = $derived(store.phase.kind);
  const listening = $derived(kind === 'Listening');
  const busy = $derived(kind === 'Answering');
  // Levels arrive as linear RMS (speech ≈ 0.01–0.2). Map −60…0 dBFS onto 0…1 so the dot
  // responds to ordinary speech instead of only to near-clipping audio.
  const toMeter = (rms: number) => (rms > 0 ? Math.min(1, Math.max(0, (20 * Math.log10(rms) + 60) / 60)) : 0);
  const level = $derived(toMeter(Math.max(store.levels.interviewer, store.levels.candidate)));
  const phaseLabel = $derived(
    kind === 'Practice' ? `Practice: ${(store.phase as { step: string }).step.toLowerCase()}` : kind === 'Idle' ? 'Not listening' : kind,
  );
  const ringP = $derived(store.practiceTotal > 0 && store.practiceTimer !== null ? store.practiceTimer / store.practiceTotal : 1);

  onMount(() => {
    const offs = [subscribe(store.apply), phase(store.applyPhase), levels(store.applyLevels)];
    void getPrefs().then((p) => {
      captionsOpen = p.show_captions;
      answerPx = p.answer_font_px;
    });
    // When another app takes focus, drop the focused element. Otherwise the webview restores
    // focus to the question editor on the next click, its onfocus makes the overlay focusable
    // again, and that click steals focus from the user's app.
    const onWindowBlur = () => setTimeout(() => (document.activeElement as HTMLElement | null)?.blur?.(), 0);
    window.addEventListener('blur', onWindowBlur);
    return () => {
      window.removeEventListener('blur', onWindowBlur);
      offs.forEach((off) => off());
    };
  });

  // Follow the stream unless the reader scrolled up.
  $effect(() => {
    store.answer;
    if (following && scroller) void tick().then(() => scroller && (scroller.scrollTop = scroller.scrollHeight));
  });
  $effect(() => {
    store.captions;
    if (captionList) void tick().then(() => captionList && (captionList.scrollTop = captionList.scrollHeight));
  });

  function onScroll() {
    if (!scroller) return;
    following = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 24;
  }
  function jumpToLatest() {
    following = true;
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  }

  /** Run a tray action and close the popover. */
  function act(fn: () => unknown) {
    tray?.hidePopover?.();
    void fn();
  }

  async function openAsk() {
    tray?.hidePopover?.();
    // Make the overlay focusable and active first: a non-activating window can't take keys.
    await setEditorFocus(true);
    await transition(() => (askOpen = true));
    askInput?.focus();
  }
  function closeAsk() {
    void transition(() => (askOpen = false));
    void setEditorFocus(false);
  }
  function submitAsk() {
    const typed = askText.trim();
    if (!typed) return;
    void perform({ kind: 'Answer', typed });
    askText = '';
    closeAsk();
  }
  function askKey(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      submitAsk();
    } else if (e.key === 'Escape') closeAsk();
  }

  const speakerLabel = (s: string) => (s === 'Interviewer' ? 'Interviewer' : 'You');
  const mmss = (s: number) => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
</script>

<main class="overlay glass" data-phase={kind} style:--answer-px="{answerPx}px">
  <header class="toolbar" data-tauri-drag-region>
    <button class="pill listen" class:on={listening} aria-pressed={listening} onclick={() => perform({ kind: 'ToggleListening' })} title="Start or stop listening">
      <span class="dot" class:live={listening} style:--level={level} aria-hidden="true"></span>
      <span class="label">{listening ? 'Listening' : kind === 'Connecting' ? 'Connecting' : 'Listen'}</span>
    </button>

    {#if busy}
      <button class="pill primary" onclick={() => perform({ kind: 'Cancel' })} title="Stop the answer">
        <Icon name="stop" size={13} /><span class="label">Stop</span>
      </button>
    {:else}
      <button class="pill primary" onclick={() => perform({ kind: 'Answer', typed: null })} title="Answer the last question">
        <Icon name="answer" size={14} /><span class="label">Answer</span>
      </button>
    {/if}
    <button class="pill" onclick={() => captureScreen()} title="Capture the screen"><Icon name="capture" /><span class="label">Capture</span></button>
    <button class="pill" aria-expanded={askOpen} onclick={openAsk} title="Type a question"><Icon name="ask" /><span class="label">Ask</span></button>
    <button class="pill" onclick={() => perform({ kind: 'StartPractice', count: null })} title="Start a practice session"><Icon name="practice" /><span class="label">Practice</span></button>
    <span class="grow" data-tauri-drag-region></span>
    <button class="pill icon-only" popovertarget="more-tray" aria-haspopup="menu" aria-label="More" title="More"><Icon name="more" size={18} /></button>
    <button class="pill icon-only" onclick={() => hideOverlay()} aria-label="Hide overlay" title="Hide overlay"><Icon name="hide" size={16} /></button>
  </header>

  <div id="more-tray" class="tray glass" popover="auto" role="menu" bind:this={tray}>
    <button class="item" role="menuitem" onclick={() => act(() => perform({ kind: 'CopyAnswer' }))}>Copy answer</button>
    <button class="item" role="menuitem" onclick={() => act(() => perform({ kind: 'ClearTranscript' }))}>Clear transcript</button>
    <button class="item" role="menuitem" onclick={() => act(() => perform({ kind: 'ClearImages' }))}>Remove images</button>
    <button class="item" role="menuitem" onclick={() => act(() => perform({ kind: 'AnswerImages' }))}>Answer from images</button>
    <hr />
    <button class="item" role="menuitem" onclick={() => act(() => showMainWindow())}>Open Proctal</button>
  </div>

  {#if askOpen}
    <form class="ask" onsubmit={(e) => (e.preventDefault(), submitAsk())}>
      <textarea
        bind:this={askInput}
        bind:value={askText}
        rows="2"
        placeholder="Type a question. Enter to send, Shift+Enter for a new line."
        aria-label="Question"
        onfocus={() => setEditorFocus(true)}
        onblur={() => setEditorFocus(false)}
        onkeydown={askKey}
      ></textarea>
      <div class="ask-actions">
        <button type="button" class="pill" onclick={closeAsk}>Cancel</button>
        <button type="submit" class="pill primary" disabled={!askText.trim()}>Send question</button>
      </div>
    </form>
  {/if}

  <section class="rail" aria-label="Live captions" data-open={captionsOpen}>
    <button class="rail-toggle" aria-expanded={captionsOpen} onclick={() => void transition(() => (captionsOpen = !captionsOpen))}>
      <span class="chev" class:open={captionsOpen} aria-hidden="true">›</span>
      Captions
      <span class="status">{phaseLabel}</span>
    </button>
    {#if captionsOpen}
      <div class="rail-list scroll selectable" bind:this={captionList}>
        {#each store.captions as c (c.id)}
          <p class="cap" class:me={c.speaker === 'Candidate'} class:partial={!c.is_final}>
            <b>{speakerLabel(c.speaker)}</b>
            {c.text}
          </p>
        {:else}
          <p class="empty">Captions appear here while you listen.</p>
        {/each}
      </div>
    {/if}
  </section>

  {#if store.images.length > 0}
    <div class="thumbs">
      {#each store.images as img (img.id)}
        <span class="thumb">
          <img src={img.data_url} alt="Attached screenshot" width={img.width} height={img.height} />
          <button class="x" aria-label="Remove image" onclick={() => perform({ kind: 'RemoveImage', id: img.id })}>×</button>
        </span>
      {/each}
    </div>
  {/if}

  {#if store.notice}
    <div class="notice" role="alert">
      <span>{store.notice}</span>
      <button class="pill" onclick={store.dismissNotice}>Dismiss</button>
    </div>
  {/if}

  {#if store.practiceQuestion}
    <div class="practice">
      <div class="practice-text">
        <span class="chip">{store.practiceQuestion.category} · {store.practiceQuestion.index + 1} of {store.practiceQuestion.total}</span>
        <p class="selectable">{store.practiceQuestion.text}</p>
      </div>
      {#if store.practiceTimer !== null}
        <div class="ring" style:--p={ringP} role="timer" aria-label="Time left in your turn">
          <span class="ring-t">{mmss(store.practiceTimer)}</span>
          <span class="ring-l">your turn</span>
        </div>
      {/if}
    </div>
  {/if}

  <div class="answer scroll" bind:this={scroller} onscroll={onScroll}>
    {#if store.question}
      <p class="question selectable">{store.question}</p>
    {/if}
    {#if store.answer}
      <Markdown text={store.answer} streaming={store.streaming} />
    {:else if !store.feedback}
      <div class="empty big" class:thinking={busy}>
        {#if busy}
          <span class="skeleton" aria-hidden="true"></span><span class="skeleton short" aria-hidden="true"></span>
          <span class="sr-only">Thinking</span>
        {:else}
          <Icon name="answer" size={22} />
          <p>Press <b>Answer</b>, or start listening and Proctal will answer the last question.</p>
        {/if}
      </div>
    {/if}
    {#if store.feedback}
      <div class="feedback">
        <ul class="scores">
          {#each store.feedback.scores as s, i (s.criterion)}
            <li style:--i={i} style:--v={s.score / 5} title={s.note}>
              <span class="crit">{s.criterion}</span>
              <span class="bar" role="img" aria-label="{s.score} out of 5"><i></i></span>
              <span class="num">{s.score}<small>/5</small></span>
            </li>
          {/each}
        </ul>
        {#if store.feedback.worked.length}
          <h3 class="worked">What worked</h3>
          <ul class="points">{#each store.feedback.worked as w, i}<li style:--i={i}>{w}</li>{/each}</ul>
        {/if}
        {#if store.feedback.improve.length}
          <h3 class="improve">Improve</h3>
          <ul class="points improve">{#each store.feedback.improve as w, i}<li style:--i={i}>{w}</li>{/each}</ul>
        {/if}
        <h3>Model answer</h3>
        <Markdown text={store.feedback.model_answer} />
      </div>
    {/if}
  </div>
  {#if !following && store.answer}
    <button class="pill primary jump" onclick={jumpToLatest}>Jump to latest</button>
  {/if}
</main>
