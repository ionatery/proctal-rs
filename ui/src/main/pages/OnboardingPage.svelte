<script lang="ts">
  import { onMount } from 'svelte';
  import LevelMeter from '../../design/LevelMeter.svelte';
  import { toMeter } from '../../design/meter';
  import { levels, perform, permissionStatus, phase, requestPermission, type AppPreferences, type Levels, type Permission, type PermissionStatus } from '../../ipc';
  import ConnectionPage from '../ConnectionPage.svelte';
  import ContextPage from './ContextPage.svelte';

  let { prefs, onsaved, onfinish }: { prefs: AppPreferences; onsaved: (p: AppPreferences) => void; onfinish: () => void } = $props();

  const STEPS = ['Connect', 'Add context', 'Permissions'] as const;
  let step = $state(0);
  const mac = typeof navigator !== 'undefined' && /Mac/.test(navigator.platform);

  // ---- Permissions with live checks ----
  const PERMS: { id: Permission; label: string; hint: string; meter?: 'candidate' | 'interviewer'; optional?: boolean }[] = [
    { id: 'Microphone', label: 'Microphone', hint: 'Lets Proctal hear your answers. Speak and watch the meter move.', meter: 'candidate' },
    { id: 'SystemAudio', label: 'System audio', hint: 'Lets Proctal hear the interviewer. Play any sound and watch the meter move.', meter: 'interviewer' },
    { id: 'ScreenRecording', label: 'Screen capture', hint: 'Optional. Needed only for the Capture button.', optional: true },
  ];
  let status = $state<Partial<Record<Permission, PermissionStatus>>>({});
  let lv = $state<Levels>({ interviewer: 0, candidate: 0 });
  let heard = $state({ candidate: false, interviewer: false });
  let kind = $state('Idle');
  const listening = $derived(kind === 'Listening' || kind === 'Connecting');
  let startedHere = false;

  // Grants made in the system settings show up without a click: re-read every 2 s while the page is visible.
  const refresh = () => {
    if (document.visibilityState === 'hidden') return;
    for (const p of PERMS) void permissionStatus(p.id).then((s) => (status[p.id] = s));
  };

  onMount(() => {
    refresh();
    const poll = setInterval(refresh, 2000);
    const offs = [
      levels((l) => {
        lv = l;
        if (toMeter(l.candidate) > 0.25) heard.candidate = true;
        if (toMeter(l.interviewer) > 0.05) heard.interviewer = true;
      }),
      phase((p) => (kind = p.kind)),
    ];
    return () => {
      clearInterval(poll);
      offs.forEach((off) => off());
      if (startedHere) void perform({ kind: 'ToggleListening' });
    };
  });

  async function request(id: Permission) {
    status[id] = await requestPermission(id);
  }
  function toggleCheck() {
    startedHere = !listening;
    void perform({ kind: 'ToggleListening' });
  }
  // Leaving the step stops a check that Onboarding started.
  $effect(() => {
    if (step !== 2 && startedHere && listening) {
      startedHere = false;
      void perform({ kind: 'ToggleListening' });
    }
  });

  const statusText = (s: PermissionStatus | undefined) => (s === 'Granted' ? 'Allowed' : s === 'Denied' ? 'Blocked. Allow it in system settings.' : s === 'NotDetermined' ? 'Not asked yet' : s === 'Unknown' ? 'Unknown' : 'Checking…');
</script>

<div class="onb">
  <div class="drag" data-tauri-drag-region></div>
  <div class="inner scroll">
    <h1>Welcome to Proctal</h1>
    <p class="blurb">Three quick steps. You can change everything later.</p>
    <ol class="steps" aria-label="Setup progress">
      {#each STEPS as s, i}
        <li aria-current={i === step ? 'step' : undefined} data-done={i < step ? '' : undefined}><span class="n">{i + 1}</span>{s}</li>
      {/each}
    </ol>

    {#if step === 0}
      <ConnectionPage {prefs} {onsaved} />
    {:else if step === 1}
      <p class="blurb">Add your résumé and the job description so questions are grounded in them. You can skip this and add them later.</p>
      <ContextPage />
    {:else}
      <section class="card list">
        {#each PERMS as p (p.id)}
          <div class="row perm">
            <div class="row-text">
              <span>{p.label}{#if p.optional}<span class="chip" style="margin-inline-start:8px">Optional</span>{/if}</span>
              <small>{p.hint}</small>
              <small class="st" data-ok={status[p.id] === 'Granted' ? '' : undefined} role="status">{statusText(status[p.id])}</small>
              {#if p.meter && listening}
                <div class="inline" style="margin-top:6px">
                  <LevelMeter rms={lv[p.meter]} label="{p.label} level" />
                  <span class="status" role="status">{heard[p.meter] ? (p.meter === 'candidate' ? 'Heard you' : 'Hearing system audio') : p.meter === 'candidate' ? 'Say something' : 'Silent so far'}</span>
                </div>
              {/if}
            </div>
            {#if status[p.id] !== 'Granted'}
              <button type="button" class="btn ghost" onclick={() => request(p.id)}>Allow</button>
            {/if}
          </div>
        {/each}
      </section>
      <div class="actions">
        <button class="btn ghost" type="button" onclick={toggleCheck}>{listening ? 'Stop checking levels' : 'Check levels'}</button>
      </div>
      {#if mac}
        <p class="blurb">If F5–F12 control media or volume, hold Fn or Globe while pressing the shortcut. To use them directly, turn on standard function keys in System Settings → Keyboard → Keyboard Shortcuts → Function Keys.</p>
      {:else}
        <p class="blurb">On many laptops the F-keys control brightness or volume; press Fn with the key, or turn on Fn Lock (often Fn+Esc).</p>
      {/if}
    {/if}

    <div class="nav">
      <button class="link" type="button" onclick={onfinish}>Skip setup</button>
      <span class="grow"></span>
      {#if step > 0}<button class="btn ghost" type="button" onclick={() => (step -= 1)}>Back</button>{/if}
      {#if step < 2}
        <button class="btn" type="button" onclick={() => (step += 1)}>Continue</button>
      {:else}
        <button class="btn" type="button" onclick={onfinish}>Finish</button>
      {/if}
    </div>
  </div>
</div>

<style>
  .onb { display: flex; flex-direction: column; height: 100%; background: var(--pane-bg); }
  .inner { flex: 1; min-height: 0; padding: 0 var(--s6) var(--s6); width: 100%; max-width: 700px; margin: 0 auto; }
  .steps { list-style: none; display: flex; gap: var(--s4); padding: 0; margin: 0 0 var(--s5); color: var(--text-2); }
  .steps li { display: flex; align-items: center; gap: var(--s2); }
  .steps li[aria-current='step'] { color: var(--text); font-weight: 600; }
  .n { display: grid; place-items: center; width: 22px; height: 22px; border-radius: 50%; background: color-mix(in srgb, var(--text) 10%, transparent); font-size: 12px; }
  li[aria-current='step'] .n { background: var(--ember-fill); color: var(--ember-ink); }
  li[data-done] .n { background: color-mix(in srgb, var(--ember) 22%, transparent); color: var(--ember); }
  .nav { display: flex; align-items: center; gap: var(--s3); margin-top: var(--s5); }
  .grow { flex: 1; }
  .perm { align-items: flex-start; }
  .st[data-ok] { color: var(--ember); }
</style>
