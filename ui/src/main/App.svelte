<script lang="ts">
  import { onMount } from 'svelte';
  import Icon from '../design/Icon.svelte';
  import type { IconName } from '../design/icons';
  import { transition } from '../design/vt';
  import { getPrefs, setPrefs, type AppPreferences } from '../ipc';
  import ConnectionPage from './ConnectionPage.svelte';
  import './main.css';

  type Id = 'home' | 'context' | 'practice' | 'answers' | 'audio' | 'connection' | 'shortcuts' | 'history';
  const groups: { items: { id: Id; label: string; icon: IconName; blurb: string }[] }[] = [
    { items: [{ id: 'home', label: 'Home', icon: 'home', blurb: 'Start a practice session or open the overlay.' }] },
    {
      items: [
        { id: 'context', label: 'Context', icon: 'context', blurb: 'Add your résumé and the job description so questions are grounded in them.' },
        { id: 'practice', label: 'Practice', icon: 'practice', blurb: 'Answer interview questions aloud and get a rubric score.' },
        { id: 'answers', label: 'Answers', icon: 'answers', blurb: 'Choose how answers are structured and which language code uses.' },
      ],
    },
    {
      items: [
        { id: 'audio', label: 'Audio', icon: 'audio', blurb: 'Pick the microphone and output device, and check that levels move.' },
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
  onMount(() => void getPrefs().then((p) => (prefs = p)));
  function patch(change: Partial<AppPreferences>) {
    if (!prefs) return;
    prefs = { ...prefs, ...change };
    void setPrefs($state.snapshot(prefs) as AppPreferences);
  }
  const structures = [
    ['Concise', 'Concise'],
    ['Structured', 'Structured'],
    ['CodeFirst', 'Code first'],
    ['Star', 'STAR'],
  ] as const;
</script>

{#snippet toggle(label: string, hint: string, on: boolean, change: (v: boolean) => void)}
  <div class="row">
    <div class="row-text"><span>{label}</span><small>{hint}</small></div>
    <button class="switch" role="switch" aria-checked={on} aria-label={label} onclick={() => change(!on)}><i></i></button>
  </div>
{/snippet}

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

      {#if active === 'connection' && prefs}
        <ConnectionPage {prefs} onsaved={(p) => (prefs = p)} />
      {:else if active === 'answers' && prefs}
        <section class="card">
          <h2>Structure</h2>
          <div class="segmented" role="radiogroup" aria-label="Response structure">
            {#each structures as [value, label]}
              <button role="radio" aria-checked={prefs.response_structure === value} onclick={() => patch({ response_structure: value })}>{label}</button>
            {/each}
          </div>
        </section>
        <section class="card list">
          {@render toggle('Answer automatically', 'Answer as soon as a question ends.', prefs.auto_answer, (v) => patch({ auto_answer: v }))}
          {@render toggle('Show captions', 'Live captions in the overlay.', prefs.show_captions, (v) => patch({ show_captions: v }))}
          {@render toggle('Save history', 'Keep answers on this computer.', prefs.save_history, (v) => patch({ save_history: v }))}
        </section>
      {:else if active === 'audio' && prefs}
        <section class="card list">
          {@render toggle('Use the microphone', 'Captions of your own voice.', prefs.mic_enabled, (v) => patch({ mic_enabled: v }))}
        </section>
      {:else}
        <section class="card stub">This page is a placeholder.</section>
      {/if}
    </div>
  </main>
</div>
