<script lang="ts">
  import { onMount, tick } from 'svelte';
  import Icon from '../design/Icon.svelte';
  import ImageStrip from '../design/ImageStrip.svelte';
  import { installContextMenu } from '../design/contextMenu';
  import { imageLimitMessage, imageRoom, listenForImages } from '../design/imageInput';
  import { transition } from '../design/vt';
  import { captureScreen, getPrefs, hideOverlay, levels, perform, phase, quitApp, setAnswerFont, setEditorFocus, setOverlayOpacity, showMainWindow, subscribe } from '../ipc';
  import { ANSWER_PX, applyScale, CAPTION_PX, clampAnswerPx, clampCaptionPx, onTextPrefs } from '../design/appearance';
  import { toMeter } from '../design/meter';
  import InlineMath from '../markdown/InlineMath.svelte';
  import Markdown from '../markdown/Markdown.svelte';
  import FeedbackView from '../practice/FeedbackView.svelte';
  import FollowUp from '../practice/FollowUp.svelte';
  import { practiceKicker } from '../practice/kicker';
  import PracticeControls from '../practice/PracticeControls.svelte';
  import Ring from '../practice/Ring.svelte';
  import { EngineStore } from '../state/engine.svelte';
  import AdjustHint from './AdjustHint.svelte';
  import NavHint from './NavHint.svelte';
  import { formatAccelerator } from '../main/shortcuts';
  import './overlay.css';

  const store = new EngineStore();

  let captionsOpen = $state(true);
  let askOpen = $state(false);
  let askText = $state('');
  let askInput: HTMLTextAreaElement | undefined = $state();
  let moreMenu: HTMLElement | undefined = $state();
  let answerPx = $state<number>(ANSWER_PX.def);
  let captionPx = $state<number>(CAPTION_PX.def);
  let dropping = $state(false);
  /** Overlay opacity (0.35..1). Rust applies it as whole-window alpha; this only drives the slider. */
  let opacity = $state(0.96);
  /** True while the global adjust-overlay shortcut keys are live (set by Rust). */
  let adjusting = $state(false);

  /** True while the global navigate-overlay shortcut keys are live (set by Rust). */
  let navigating = $state(false);
  /**
   * True while overlay focus mode is on (set by Rust): only then does the overlay take keyboard
   * focus. Clicks never ask for it, so the user's app stays in front.
   */
  let focusMode = $state(false);
  /** The focus-mode shortcut, shown where typing needs it. */
  let focusKey = $state<string | null>(null);
  const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
  let mainEl: HTMLElement | undefined = $state();
  /** The control currently highlighted by keyboard navigation (class only, never DOM focus). */
  let navEl: HTMLElement | null = null;
  let navIndex = 0;
  /** True when navigation opened the More popover (so ending the mode closes it again). */
  let navOpenedMore = false;

  let scroller: HTMLDivElement | undefined = $state();
  let following = $state(true);
  let captionList: HTMLDivElement | undefined = $state();

  const kind = $derived(store.phase.kind);
  const kicker = $derived(store.practiceQuestion ? practiceKicker(store.practiceQuestion) : null);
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
      // Paste works in focus mode (the overlay has keyboard focus). Drops reach the overlay only
      // in focus mode, and starting a drag in another app usually ends it, so paste or Capture.
      listenForImages((m) => (store.notice = m), (over) => (dropping = over), () => imageRoom(store.images.length)),
      installContextMenu(),
      // Text sizes and interface scale apply live whenever prefs are saved (either window, or adjust keys).
      onTextPrefs((p) => {
        answerPx = clampAnswerPx(p.answer_font_px);
        captionPx = clampCaptionPx(p.caption_font_px);
        applyScale(p.ui_scale_pct);
      }),
    ];
    const onOpacity = (e: Event) => (opacity = (e as CustomEvent<number>).detail);
    const onAdjust = (e: Event) => (adjusting = (e as CustomEvent<{ active: boolean }>).detail.active);
    window.addEventListener('proctal:opacity', onOpacity);
    window.addEventListener('proctal:adjust', onAdjust);
    const onNavMode = (e: Event) => ((e as CustomEvent<{ active: boolean }>).detail.active ? startNav() : endNav());
    const onNav = (e: Event) => void runNav((e as CustomEvent<{ cmd: string }>).detail.cmd);
    window.addEventListener('proctal:nav-mode', onNavMode);
    window.addEventListener('proctal:nav', onNav);
    const onFocusMode = (e: Event) => void applyFocusMode((e as CustomEvent<{ active: boolean }>).detail.active);
    window.addEventListener('proctal:focus-mode', onFocusMode);
    // Shortcuts can change in Settings; every prefs save sends `proctal:prefs`.
    const refreshFocusKey = () => void getPrefs().then((p) => (focusKey = p.hotkeys.focus_overlay));
    window.addEventListener('proctal:prefs', refreshFocusKey);
    void getPrefs().then((p) => {
      focusKey = p.hotkeys.focus_overlay;
      captionsOpen = p.show_captions;
      answerPx = clampAnswerPx(p.answer_font_px);
      captionPx = clampCaptionPx(p.caption_font_px);
      applyScale(p.ui_scale_pct);
      opacity = p.overlay_opacity;
    });
    // The user switched to another app: focus mode ends (the overlay is non-activating again).
    const onWindowBlur = () =>
      setTimeout(() => {
        (document.activeElement as HTMLElement | null)?.blur?.();
        if (focusMode) void setEditorFocus(false);
      }, 0);
    window.addEventListener('blur', onWindowBlur);
    return () => {
      window.removeEventListener('blur', onWindowBlur);
      window.removeEventListener('proctal:focus-mode', onFocusMode);
      window.removeEventListener('proctal:prefs', refreshFocusKey);
      window.removeEventListener('proctal:opacity', onOpacity);
      window.removeEventListener('proctal:adjust', onAdjust);
      window.removeEventListener('proctal:nav-mode', onNavMode);
      window.removeEventListener('proctal:nav', onNav);
      setNavEl(null);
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

  const moreOpen = () => {
    try {
      return !!moreMenu?.matches(':popover-open');
    } catch {
      return false;
    }
  };
  /** Rendered and not inside a closed popover. Falls back to a style walk where checkVisibility is missing. */
  function isVisible(el: HTMLElement): boolean {
    if (el.checkVisibility) return el.checkVisibility();
    for (let n: HTMLElement | null = el; n; n = n.parentElement) {
      if (n.hasAttribute('popover') && !(n === moreMenu && moreOpen())) return false;
      const st = getComputedStyle(n);
      if (st.display === 'none' || st.visibility === 'hidden') return false;
    }
    return true;
  }
  /** Enabled, visible buttons in DOM order: what keyboard navigation can reach. */
  const navTargets = () =>
    mainEl ? [...mainEl.querySelectorAll<HTMLButtonElement>('button')].filter((b) => !b.disabled && isVisible(b)) : [];

  function setNavEl(el: HTMLElement | null) {
    if (navEl && navEl !== el) navEl.classList.remove('nav-focus');
    navEl = el;
    if (el) {
      el.classList.add('nav-focus');
      el.scrollIntoView?.({ block: 'nearest' });
    }
  }
  function startNav() {
    navigating = true;
    const list = navTargets();
    const first = mainEl?.querySelector<HTMLElement>('.toolbar .pill.primary') ?? list[0] ?? null;
    navIndex = first ? Math.max(0, list.indexOf(first as HTMLButtonElement)) : 0;
    setNavEl(first);
  }
  function endNav() {
    navigating = false;
    setNavEl(null);
    if (navOpenedMore) moreMenu?.hidePopover?.();
    navOpenedMore = false;
  }
  async function runNav(cmd: string) {
    if (!navigating) return;
    if (cmd === 'up' || cmd === 'down' || cmd === 'pageup' || cmd === 'pagedown' || cmd === 'home' || cmd === 'end') {
      if (!scroller) return;
      const page = Math.max(40, scroller.clientHeight * 0.9);
      const d = { up: -48, down: 48, pageup: -page, pagedown: page, home: -Infinity, end: Infinity }[cmd];
      if (d < 0) following = false;
      scroller.scrollTop = Math.max(0, Math.min(scroller.scrollHeight, scroller.scrollTop + d));
      return;
    }
    const list = navTargets();
    if (!list.length) return setNavEl(null);
    const at = navEl ? list.indexOf(navEl as HTMLButtonElement) : -1;
    const cur = at >= 0 ? at : Math.min(navIndex, list.length - 1);
    if (cmd === 'next' || cmd === 'prev') {
      navIndex = (cur + (cmd === 'next' ? 1 : list.length - 1)) % list.length;
      return setNavEl(list[navIndex]!);
    }
    if (cmd !== 'activate') return;
    const el = list[cur]!;
    const wasOpen = moreOpen();
    el.click();
    if (!navigating) return; // the click ended navigation (Ask takes real focus)
    await tick();
    await new Promise((r) => requestAnimationFrame(() => r(null)));
    if (!navigating) return;
    const next = navTargets();
    if (!wasOpen && moreOpen()) {
      navOpenedMore = true;
      const item = moreMenu?.querySelector<HTMLElement>('button:not(:disabled)');
      navIndex = Math.max(0, next.indexOf(item as HTMLButtonElement));
      return setNavEl(item ?? null);
    }
    if (wasOpen && !moreOpen()) navOpenedMore = false;
    const still = next.indexOf(el as HTMLButtonElement);
    navIndex = still >= 0 ? still : Math.min(cur, Math.max(0, next.length - 1));
    setNavEl(next[navIndex] ?? null);
  }

  /** Run a More-menu action and close the popover. */
  function act(fn: () => unknown) {
    moreMenu?.hidePopover?.();
    void fn();
  }

  function capture() {
    if (imageRoom(store.images.length) === 0) store.notice = imageLimitMessage;
    else void captureScreen();
  }
  const pct = $derived(Math.round(opacity * 100));
  const stepAnswer = (d: number) => void setAnswerFont(clampAnswerPx(answerPx + d));

  /** Focus mode on: focus the open text field (Ask or a follow-up), opening Ask if none is. Off: drop focus. */
  async function applyFocusMode(on: boolean) {
    focusMode = on;
    if (!on) return (document.activeElement as HTMLElement | null)?.blur?.();
    endNav();
    moreMenu?.hidePopover?.();
    const field = mainEl?.querySelector<HTMLElement>('form textarea, form input:not([type="range"])');
    if (field) return field.focus();
    if (!askOpen) await transition(() => (askOpen = true));
    await tick();
    askInput?.focus();
  }

  async function openAsk() {
    // Enter on Ask in navigate mode is an explicit request to type: start focus mode, which
    // focuses the box. A click only opens it; the overlay must not take focus from the user's app.
    const fromKeyboard = navigating;
    endNav();
    moreMenu?.hidePopover?.();
    await transition(() => (askOpen = true));
    if (fromKeyboard || focusMode) await setEditorFocus(true);
    if (focusMode) askInput?.focus();
  }
  function closeAsk() {
    void transition(() => (askOpen = false));
    if (focusMode) void setEditorFocus(false);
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

<svelte:window
  onkeydown={(e) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    if (store.notice && !askOpen) store.dismissNotice();
    // Esc ends focus mode wherever the keyboard focus is (a button, a thumbnail, the answer).
    if (focusMode) void setEditorFocus(false);
  }}
/>

<main class="overlay glass" class:dropping class:adjusting class:focus-mode={focusMode} bind:this={mainEl} data-phase={kind} style:--answer-px="{answerPx}px" style:--caption-px="{captionPx}px">
  <div class="sr-only" role="status">{phaseLabel}{store.reconnecting.length ? '. Reconnecting' : ''}</div>
  <div class="sr-only" role="status">{answerStatus}</div>
  {#if dropping}
    <div class="drop-hint" aria-hidden="true">Drop an image to attach it</div>
  {/if}
  <div class="glow" style:--level={level} aria-hidden="true"></div>
  <header class="toolbar" data-tauri-drag-region>
    <button class="pill listen" class:on={listening} aria-pressed={listening} onclick={() => perform({ kind: 'ToggleListening' })} title="Start or stop listening">
      <span class="dot" class:live={listening} style:--level={listening ? level : 0} aria-hidden="true"></span>
      <span class="lis-icon"><Icon name="listen" size={14} /></span>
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
    <button class="pill" onclick={capture} title="Capture the screen"><Icon name="capture" /><span class="label">Capture</span></button>
    <button class="pill" aria-expanded={askOpen} onclick={openAsk} title="Type a question"><Icon name="ask" /><span class="label">Ask</span></button>
    <button class="pill" onclick={() => perform({ kind: 'StartPractice', count: null, mix: null })} title="Start a practice session"><Icon name="practice" /><span class="label">Practice</span></button>
    <span class="grow" data-tauri-drag-region></span>
    <button class="pill icon-only" popovertarget="more-menu" aria-label="More actions" title="More"><Icon name="more" size={18} /></button>
    <button class="pill icon-only" onclick={() => hideOverlay()} aria-label="Hide overlay" title="Hide overlay"><Icon name="hide" size={16} /></button>
  </header>

  <div id="more-menu" class="more-menu glass" popover="auto" aria-label="More actions" bind:this={moreMenu}>
    <button class="item" onclick={() => act(() => perform({ kind: 'CopyAnswer' }))}>Copy answer</button>
    <button class="item" onclick={() => act(() => (store.clearCaptions(), perform({ kind: 'ClearTranscript' })))}>Clear transcript</button>
    <button class="item" onclick={() => act(() => perform({ kind: 'ClearImages' }))}>Remove images</button>
    <button class="item" onclick={() => act(() => perform({ kind: 'AnswerImages' }))}>Answer from images</button>
    <hr />
    <label class="opacity">
      <span>Opacity</span>
      <input
        type="range"
        min="35"
        max="100"
        step="1"
        value={pct}
        aria-label="Overlay opacity"
        aria-valuetext="{pct} percent"
        oninput={(e) => {
          opacity = Number(e.currentTarget.value) / 100;
          void setOverlayOpacity(opacity, false);
        }}
        onchange={() => setOverlayOpacity(opacity, true)}
      />
      <span class="tnum">{pct}%</span>
    </label>
    <div class="textsize" role="group" aria-label="Answer text size">
      <span>Text size</span>
      <button class="step" aria-label="Smaller answer text" disabled={answerPx <= ANSWER_PX.min} onclick={() => stepAnswer(-1)}>A−</button>
      <span class="tnum" aria-live="polite">{answerPx} px</span>
      <button class="step" aria-label="Larger answer text" disabled={answerPx >= ANSWER_PX.max} onclick={() => stepAnswer(1)}>A+</button>
    </div>
    <hr />
    <button class="item" onclick={() => act(() => showMainWindow())}>Open Proctal</button>
    <button class="item" onclick={() => act(() => quitApp())}>Quit Proctal</button>
  </div>

  {#if askOpen}
    <form class="ask" onsubmit={(e) => (e.preventDefault(), submitAsk())}>
      <textarea
        bind:this={askInput}
        bind:value={askText}
        rows="2"
        placeholder={focusMode || !focusKey
          ? 'Type a question. Enter to send, Shift+Enter for a new line.'
          : `Press ${formatAccelerator(focusKey, mac)} to type here. Enter sends, Esc finishes.`}
        aria-label="Question"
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
            <InlineMath text={c.text} />
          </p>
        {:else}
          <p class="empty">Captions appear here while you listen.</p>
        {/each}
      </div>
    {/if}
  </section>

  <ImageStrip images={store.images} onerror={(m) => (store.notice = m)} />

  {#if store.notice}
    <div class="notice" role="alert">
      <span>{store.notice}</span>
      <button class="pill" onclick={store.dismissNotice}>Dismiss</button>
    </div>
  {/if}

  {#if store.practiceQuestion}
    <div class="practice">
      <div class="practice-text">
        <span class="kicker">{kicker?.text}{#if kicker?.followUp}<span class="badge">Follow-up</span>{/if}</span>
        <p class="selectable"><InlineMath text={store.practiceQuestion.text} /></p>
      </div>
      {#if store.practiceTimer !== null}
        <Ring remaining={store.practiceTimer} total={store.practiceTotal} />
      {/if}
    </div>
    <PracticeControls step={store.practiceStep} last={kicker?.last ?? false} pill />
  {/if}

  <div class="answer scroll" role="region" aria-label="Answer" aria-busy={store.streaming} bind:this={scroller} onscroll={onScroll}>
    {#if store.feedback}
      <FeedbackView feedback={store.feedback} />
      <!-- A follow-up asked on the feedback streams its answer inline, below the feedback. -->
      {#if store.question}
        <p class="question selectable"><InlineMath text={store.question} /></p>
      {/if}
      {#if store.answer}
        <Markdown text={store.answer} streaming={store.streaming} />
      {:else if busy}
        <div class="empty big thinking"><span class="skeleton" aria-hidden="true"></span><span class="skeleton short" aria-hidden="true"></span><span class="sr-only">Thinking</span></div>
      {/if}
      {#if !store.streaming}
        <FollowUp overlay suggestions={store.suggestions} />
      {/if}
    {:else}
      {#if store.question}
        <p class="question selectable"><InlineMath text={store.question} /></p>
      {/if}
      {#if store.answer}
        <Markdown text={store.answer} streaming={store.streaming} />
        {#if !store.streaming}
          <FollowUp overlay suggestions={store.suggestions} />
        {/if}
      {:else if !store.practiceQuestion}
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
    {/if}
  </div>
  {#if adjusting}
    <AdjustHint />
  {/if}
  {#if navigating}
    <NavHint />
  {/if}
  {#if !following && store.answer}
    <button class="pill primary jump" onclick={jumpToLatest}>Jump to latest</button>
  {/if}
</main>
