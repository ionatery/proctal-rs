<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../design/Icon.svelte';
  import type { IconName } from '../design/icons';
  import { transition } from '../design/vt';
  import { getPrefs, phase, secretHas, setPrefs, subscribe, type AppPreferences } from '../ipc';
  import { OverlayStore } from '../overlay/store.svelte';
  import ConnectionPage from './ConnectionPage.svelte';
  import AnswersPage from './pages/AnswersPage.svelte';
  import AudioPage from './pages/AudioPage.svelte';
  import ContextPage from './pages/ContextPage.svelte';
  import HistoryPage from './pages/HistoryPage.svelte';
  import HomePage from './pages/HomePage.svelte';
  import OnboardingPage from './pages/OnboardingPage.svelte';
  import PracticePage from './pages/PracticePage.svelte';
  import ShortcutsPage from './pages/ShortcutsPage.svelte';
  import './main.css';

  type Id = 'home' | 'context' | 'practice' | 'answers' | 'audio' | 'connection' | 'shortcuts' | 'history';
  const groups: { items: { id: Id; label: string; icon: IconName; blurb: string }[] }[] = [
    { items: [{ id: 'home', label: 'Home', icon: 'home', blurb: 'Start a practice session or pick up where you left off.' }] },
    {
      items: [
        { id: 'context', label: 'Context', icon: 'context', blurb: 'Add your résumé and the job description so questions are grounded in them.' },
        { id: 'practice', label: 'Practice', icon: 'practice', blurb: 'Answer interview questions aloud and get a rubric score.' },
        { id: 'answers', label: 'Answers', icon: 'answers', blurb: 'Choose how answers are structured and which language code uses.' },
      ],
    },
    {
      items: [
        { id: 'audio', label: 'Audio', icon: 'audio', blurb: 'Pick the microphone and system audio device, and check that levels move.' },
        { id: 'connection', label: 'Connection', icon: 'connection', blurb: 'Connect to Azure OpenAI or the OpenAI API.' },
        { id: 'shortcuts', label: 'Shortcuts', icon: 'shortcuts', blurb: 'Up to five global shortcuts.' },
      ],
    },
    { items: [{ id: 'history', label: 'History', icon: 'history', blurb: 'Review earlier answers and practice sessions.' }] },
  ];
  const all = groups.flatMap((g) => g.items);

  let active = $state<Id>('home');
  const current = $derived(all.find((s) => s.id === active)!);
  const go = (id: Id) => id !== active && transition(() => (active = id));

  // Preferences: render and forward only; the engine owns validation.
  let prefs = $state<AppPreferences | null>(null);
  let prefsError = $state('');
  function patch(change: Partial<AppPreferences>) {
    if (!prefs) return;
    prefs = { ...prefs, ...change };
    prefsError = '';
    setPrefs($state.snapshot(prefs) as AppPreferences).catch((e) => (prefsError = e instanceof Error ? e.message : String(e)));
  }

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
  const store = new OverlayStore();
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
    const offs = [subscribe(store.apply), phase(store.applyPhase)];
    return () => offs.forEach((off) => off());
  });
</script>

{#if onboarding && prefs}
  <OnboardingPage {prefs} onsaved={(p) => (prefs = p)} onfinish={finishOnboarding} />
{:else}
  <div class="shell">
    <nav class="sidebar" aria-label="Sections">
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
    </nav>
    <main class="content scroll">
      <div class="drag" data-tauri-drag-region></div>
      <div class="page">
        <h1>{current.label}</h1>
        <p class="blurb">{current.blurb}</p>
        {#if prefsError}<p class="status" data-err role="alert">{prefsError}</p>{/if}

        {#if active === 'context'}
          <ContextPage />
        {:else if active === 'practice'}
          <PracticePage {store} />
        {:else if active === 'history'}
          {#if prefs}<HistoryPage {prefs} {patch} />{/if}
        {:else if prefs}
          {#if active === 'home'}
            <HomePage {prefs} navigate={go} />
          {:else if active === 'connection'}
            <ConnectionPage {prefs} onsaved={(p) => (prefs = p)} />
          {:else if active === 'answers'}
            <AnswersPage {prefs} {patch} />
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
