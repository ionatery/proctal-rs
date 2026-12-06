<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../design/Icon.svelte';
  import ImageStrip from '../design/ImageStrip.svelte';
  import { installContextMenu } from '../design/contextMenu';
  import { imageLimitMessage, imageRoom, listenForImages } from '../design/imageInput';
  import type { IconName } from '../design/icons';
  import { transition } from '../design/vt';
  import { applyScale, clampAnswerPx, clampCaptionPx, clampScalePct, onTextPrefs } from '../design/appearance';
  import { getPrefs, phase, quitApp, secretHas, setPrefs, subscribe, type AppPreferences } from '../ipc';
  import Toaster from './Toaster.svelte';
  import { toast } from './toast.svelte';
  import { EngineStore } from '../state/engine.svelte';
  import ConnectionPage from './ConnectionPage.svelte';
  import AnswersPage from './pages/AnswersPage.svelte';
  import AudioPage from './pages/AudioPage.svelte';
  import ContextPage from './pages/ContextPage.svelte';
  import HistoryPage from './pages/HistoryPage.svelte';
  import HomePage from './pages/HomePage.svelte';
  import OverlayPage from './pages/OverlayPage.svelte';
  import OnboardingPage from './pages/OnboardingPage.svelte';
  import PracticePage from './pages/PracticePage.svelte';
  import ShortcutsPage from './pages/ShortcutsPage.svelte';
  import './main.css';

  type Id = 'home' | 'context' | 'practice' | 'answers' | 'overlay' | 'audio' | 'connection' | 'shortcuts' | 'history';
  const groups: { items: { id: Id; label: string; icon: IconName; blurb: string }[] }[] = [
    { items: [{ id: 'home', label: 'Home', icon: 'home', blurb: 'Start a practice session or pick up where you left off.' }] },
    {
      items: [
        { id: 'context', label: 'Context', icon: 'context', blurb: 'Add your résumé and the job description so questions are grounded in them.' },
        { id: 'practice', label: 'Practice', icon: 'practice', blurb: 'Answer interview questions aloud and get a rubric score.' },
        { id: 'answers', label: 'Answers', icon: 'answers', blurb: 'Choose how answers are structured and which language code uses.' },
        { id: 'overlay', label: 'Overlay', icon: 'overlay', blurb: 'How transparent the overlay is, and how to move it.' },
      ],
    },
    {
      items: [
        { id: 'audio', label: 'Audio', icon: 'audio', blurb: 'Pick the microphone and system audio device, and check that levels move.' },
        { id: 'connection', label: 'Connection', icon: 'connection', blurb: 'Connect to Azure OpenAI or the OpenAI API.' },
        { id: 'shortcuts', label: 'Shortcuts', icon: 'shortcuts', blurb: 'Up to seven global shortcuts.' },
      ],
    },
    { items: [{ id: 'history', label: 'History', icon: 'history', blurb: 'Review earlier answers and practice sessions.' }] },
  ];
  const all = groups.flatMap((g) => g.items);

  let active = $state<Id>('home');
  const current = $derived(all.find((s) => s.id === active)!);
  const go = (id: Id) => id !== active && transition(() => (active = id));

  // Sliding pill: measured from the active item, moved with transform only. No transition on first paint.
  let nav: HTMLElement | undefined = $state();
  let pill = $state({ y: 0, h: 0, ready: false });
  $effect(() => {
    active;
    const el = nav?.querySelector<HTMLElement>('[aria-current="page"]');
    if (!el) return;
    pill.y = el.offsetTop;
    pill.h = el.offsetHeight;
    requestAnimationFrame(() => (pill.ready = true));
  });

  // Preferences: render and forward only; the engine owns validation.
  let prefs = $state<AppPreferences | null>(null);
  // The UI updates at once; the save is debounced so dragging a slider is one write, not one per tick.
  let saveTimer: ReturnType<typeof setTimeout> | undefined;
  let inflight = 0;
  function patch(change: Partial<AppPreferences>) {
    if (!prefs) return;
    // Text sizes are clamped here too (the sliders already stay in range; Rust clamps again).
    if (change.answer_font_px !== undefined) change.answer_font_px = clampAnswerPx(change.answer_font_px);
    if (change.caption_font_px !== undefined) change.caption_font_px = clampCaptionPx(change.caption_font_px);
    if (change.ui_scale_pct !== undefined) change.ui_scale_pct = clampScalePct(change.ui_scale_pct);
    prefs = { ...prefs, ...change };
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => {
      saveTimer = undefined;
      if (!prefs) return;
      inflight++;
      setPrefs($state.snapshot(prefs) as AppPreferences)
        .catch((e) => toast(e instanceof Error ? e.message : String(e), 'err'))
        .finally(() => inflight--);
    }, 250);
  }
  // The interface scale and the answer size (also used by the practice captions) follow prefs.
  $effect(() => {
    if (prefs) applyScale(prefs.ui_scale_pct);
  });
  $effect(() => {
    if (prefs) document.documentElement.style.setProperty('--answer-px', `${clampAnswerPx(prefs.answer_font_px)}px`);
  });
  let dropping = $state(false);

  // First run: no endpoint or no key. "Skip" and "Finish" are remembered in this webview's storage (UI-only flag).
  const ONBOARDED = 'proctal.onboarded';
  let onboarding = $state(false);
  function finishOnboarding() {
    try {
      localStorage.setItem(ONBOARDED, '1');
    } catch {
      /* storage unavailable: onboarding shows again next launch */
    }
    transition(() => ((onboarding = false), (active = 'home')));
  }

  // One engine subscription for the window's lifetime, so a practice session survives page changes.
  const store = new EngineStore();
  // Engine errors surface as a toast here (the overlay shows them as its own notice).
  $effect(() => {
    const n = store.notice;
    if (!n) return;
    toast(n, 'err');
    store.dismissNotice();
  });
  onMount(() => {
    void getPrefs().then(async (p) => {
      prefs = p;
      let done = false;
      try {
        done = localStorage.getItem(ONBOARDED) === '1';
      } catch {
        /* ignore */
      }
      if (!done && (!p.endpoint.trim() || !(await secretHas('api-key')))) onboarding = true;
    });
    const offs = [
      // Sizes changed elsewhere (overlay A-/A+, adjust keys) show here too. Ignored while our own
      // save is pending so a slider drag is never pulled back by its own echo.
      onTextPrefs((t) => {
        if (!prefs || saveTimer !== undefined || inflight > 0) return;
        prefs = { ...prefs, ...t };
      }),
      subscribe(store.apply),
      phase(store.applyPhase),
      listenForImages((m) => toast(m, 'err'), (over) => (dropping = over), () => imageRoom(store.images.length)),
      installContextMenu(),
    ];
    return () => offs.forEach((off) => off());
  });
</script>

<Toaster />
{#if dropping}
  <div class="drop-hint" aria-hidden="true">Drop an image to attach it to the next answer</div>
{/if}
{#if onboarding && prefs}
  <OnboardingPage {prefs} onsaved={(p) => (prefs = p)} onfinish={finishOnboarding} />
{:else}
  <div class="shell">
    <nav class="sidebar" aria-label="Sections" bind:this={nav}>
      <span class="pill-ind" class:ready={pill.ready} style:--iy="{pill.y}px" style:--ih="{pill.h}px" aria-hidden="true"></span>
      <div class="drag" data-tauri-drag-region></div>
      {#each groups as g}
        <ul>
          {#each g.items as s (s.id)}
            <li>
              <button class="item" aria-current={active === s.id ? 'page' : undefined} onclick={() => go(s.id)}>
                <span class="glyph"><Icon name={s.icon} size={15} /></span>{s.label}
              </button>
            </li>
          {/each}
        </ul>
      {/each}
      <div class="sidebar-foot">
        <button class="item quit" onclick={() => quitApp()} title="Quit Proctal (stops listening and closes the overlay)">
          <span class="glyph"><Icon name="power" size={15} /></span>Quit Proctal
        </button>
      </div>
    </nav>
    <main class="content scroll">
      <div class="drag" data-tauri-drag-region></div>
      <div class="page">
        <h1>{current.label}</h1>
        <p class="blurb">{current.blurb}</p>
        <ImageStrip images={store.images} label="Images attached to the next answer" onerror={(m) => toast(m || imageLimitMessage, 'err')} />

        {#if active === 'context'}
          <ContextPage />
        {:else if active === 'practice'}
          {#if prefs}<PracticePage {store} {prefs} {patch} />{/if}
        {:else if active === 'history'}
          {#if prefs}<HistoryPage {prefs} {patch} />{/if}
        {:else if prefs}
          {#if active === 'home'}
            <HomePage {prefs} navigate={go} />
          {:else if active === 'connection'}
            <ConnectionPage {prefs} onsaved={(p) => (prefs = p)} />
          {:else if active === 'answers'}
            <AnswersPage {prefs} {patch} />
          {:else if active === 'overlay'}
            <OverlayPage {prefs} {patch} />
          {:else if active === 'audio'}
            <AudioPage {prefs} {patch} />
          {:else if active === 'shortcuts'}
            <ShortcutsPage {prefs} onsaved={(p) => (prefs = p)} />
          {/if}
        {/if}
      </div>
    </main>
  </div>
{/if}
