<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from '../design/Icon.svelte';
  import ImageStrip from '../design/ImageStrip.svelte';
  import { listenForImages } from '../design/imageInput';
  import { transition } from '../design/vt';
  import { captureScreen, getPrefs, hideOverlay, levels, perform, phase, setEditorFocus, showMainWindow, subscribe } from '../ipc';
  import { toMeter } from '../design/meter';
  import Markdown from '../markdown/Markdown.svelte';
  import FeedbackView from '../practice/FeedbackView.svelte';
  import PracticeControls from '../practice/PracticeControls.svelte';
  import Ring from '../practice/Ring.svelte';
  import { EngineStore } from '../state/engine.svelte';
  import './overlay.css';

  const store = new EngineStore();

  let captionsOpen = $state(true);
  let askOpen = $state(false);
  let askText = $state('');
  let askInput: HTMLTextAreaElement | undefined = $state();
  let tray: HTMLElement | undefined = $state();
  let answerPx = $state(17);
  let dropping = $state(false);

  let scroller: HTMLDivElement | undefined = $state();
  let following = $state(true);
  let captionList: HTMLDivElement | undefined = $state();

  const kind = $derived(store.phase.kind);
  const listening = $derived(kind === 'Listening');
  const busy = $derived(kind === 'Answering');
  const level = $derived(toMeter(Math.max(store.levels.interviewer, store.levels.candidate)));
  const phaseLabel = $derived(
    kind === 'Practice' ? `Practice: ${(store.phase as { step: string }).step.toLowerCase()}` : kind === 'Idle' ? 'Not listening' : kind,
  );

  // Screen-reader status: phase changes and answer completion (never per token).
  const answerStatus = $derived(store.streaming ? 'Answering' : store.answer ? 'Answer ready' : '');

  onMount(() => {
    const offs = [
      subscribe(store.apply),
      phase(store.applyPhase),
      levels(store.applyLevels),
      // Paste works while the overlay has keyboard focus (the Ask box); drops work any time.
      listenForImages((m) => (store.notice = m), (over) => (dropping = over)),
    ];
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
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && store.notice && !askOpen && store.dismissNotice()} />

<main class="overlay glass" class:dropping data-phase={kind} style:--answer-px="{answerPx}px">
  <div class="sr-only" role="status">{phaseLabel}{store.reconnecting.length ? '. Reconnecting' : ''}</div>
  <div class="sr-only" role="status">{answerStatus}</div>
  {#if dropping}
    <div class="drop-hint" aria-hidden="true">Drop an image to attach it</div>
  {/if}
  <div class="glow" style:--level={level} aria-hidden="true"></div>
  <header class="toolbar" data-tauri-drag-region>
    <button class="pill listen" class:on={listening} aria-pressed={listening} onclick={() => perform({ kind: 'ToggleListening' })} title="Start or stop listening">
      <span class="dot" class:live={listening} style:--level={listening ? level : 0} aria-hidden="true"></span>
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
    <button class="pill" onclick={() => perform({ kind: 'StartPractice', count: null, mix: null })} title="Start a practice session"><Icon name="practice" /><span class="label">Practice</span></button>
    <span class="grow" data-tauri-drag-region></span>
    <button class="pill icon-only" popovertarget="more-tray" aria-label="More actions" title="More"><Icon name="more" size={18} /></button>
    <button class="pill icon-only" onclick={() => hideOverlay()} aria-label="Hide overlay" title="Hide overlay"><Icon name="hide" size={16} /></button>
  </header>

  <div id="more-tray" class="tray glass" popover="auto" aria-label="More actions" bind:this={tray}>
    <button class="item" onclick={() => act(() => perform({ kind: 'CopyAnswer' }))}>Copy answer</button>
    <button class="item" onclick={() => act(() => perform({ kind: 'ClearTranscript' }))}>Clear transcript</button>
    <button class="item" onclick={() => act(() => perform({ kind: 'ClearImages' }))}>Remove images</button>
    <button class="item" onclick={() => act(() => perform({ kind: 'AnswerImages' }))}>Answer from images</button>
    <hr />
    <button class="item" onclick={() => act(() => showMainWindow())}>Open Proctal</button>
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
      <span class="status" aria-hidden="true">{store.reconnecting.length ? 'Reconnecting…' : phaseLabel}</span>
    </button>
    {#if captionsOpen}
      <div class="rail-list scroll selectable" aria-live="off" bind:this={captionList}>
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

  <ImageStrip images={store.images} />

  {#if store.notice}
    <div class="notice" role="alert">
      <span>{store.notice}</span>
      <button class="pill" onclick={store.dismissNotice}>Dismiss</button>
    </div>
  {/if}

  {#if store.practiceQuestion}
    <div class="practice">
      <div class="practice-text">
        <span class="kicker">{store.practiceQuestion.category} · {store.practiceQuestion.index + 1} of {store.practiceQuestion.total}</span>
        <p class="selectable">{store.practiceQuestion.text}</p>
      </div>
      {#if store.practiceTimer !== null}
        <Ring remaining={store.practiceTimer} total={store.practiceTotal} />
      {/if}
    </div>
    <PracticeControls step={store.practiceStep} last={store.practiceQuestion.index + 1 >= store.practiceQuestion.total} pill />
  {/if}

  <div class="answer scroll" role="region" aria-label="Answer" aria-busy={store.streaming} bind:this={scroller} onscroll={onScroll}>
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
          <span class="orb"><Icon name="answer" size={22} /></span>
          <p>Press <b>Answer</b>, or start listening and Proctal will answer the last question.</p>
        {/if}
      </div>
    {/if}
    {#if store.feedback}
      <FeedbackView feedback={store.feedback} />
    {/if}
  </div>
  {#if !following && store.answer}
    <button class="pill primary jump" onclick={jumpToLatest}>Jump to latest</button>
  {/if}
</main>
