<script lang="ts">
  import { onMount } from 'svelte';
  import LevelMeter from '../../design/LevelMeter.svelte';
  import { levels, listDevices, perform, phase, type AppPreferences, type AudioDevice, type Levels } from '../../ipc';
  import Toggle from '../Toggle.svelte';

  let { prefs, patch }: { prefs: AppPreferences; patch: (c: Partial<AppPreferences>) => void } = $props();

  let outputs = $state<AudioDevice[]>([]);
  let inputs = $state<AudioDevice[]>([]);
  let loadError = $state('');
  let lv = $state<Levels>({ interviewer: 0, candidate: 0 });
  let kind = $state('Idle');
  let testLeft = $state(0);
  let testTimer: ReturnType<typeof setInterval> | null = null;
  const listening = $derived(kind === 'Listening' || kind === 'Connecting');

  onMount(() => {
    Promise.all([listDevices('Interviewer'), listDevices('Candidate')])
      .then(([o, i]) => ((outputs = o), (inputs = i)))
      .catch((e) => (loadError = e instanceof Error ? e.message : String(e)));
    const offs = [levels((l) => (lv = l)), phase((p) => (kind = p.kind))];
    return () => {
      offs.forEach((off) => off());
      if (testTimer) {
        clearInterval(testTimer);
        void perform({ kind: 'ToggleListening' });
      }
    };
  });

  function test() {
    if (testTimer || listening) return;
    void perform({ kind: 'ToggleListening' });
    testLeft = 5;
    testTimer = setInterval(() => {
      testLeft -= 1;
      if (testLeft <= 0) {
        clearInterval(testTimer!);
        testTimer = null;
        void perform({ kind: 'ToggleListening' });
      }
    }, 1000);
  }

  const label = (d: AudioDevice) => (d.is_default ? `${d.name} (default)` : d.name);
</script>

<section class="card">
  <h2>System audio</h2>
  <label class="field" style="margin-top:0">
    <span>Interviewer’s voice</span>
    <select aria-label="System audio device" value={prefs.output_device ?? ''} onchange={(e) => patch({ output_device: e.currentTarget.value || null })}>
      <option value="">System default</option>
      {#each outputs as d (d.id)}<option value={d.id}>{label(d)}</option>{/each}
    </select>
    <small>The device whose sound Proctal listens to, such as the speakers playing your call.</small>
  </label>
  <div class="inline meter-row"><span class="label">Level</span><LevelMeter rms={lv.interviewer} label="System audio level" /></div>
</section>

<section class="card">
  <h2>Microphone</h2>
  <label class="field" style="margin-top:0">
    <span>Your voice</span>
    <select aria-label="Microphone device" value={prefs.input_device ?? ''} disabled={!prefs.mic_enabled} onchange={(e) => patch({ input_device: e.currentTarget.value || null })}>
      <option value="">System default</option>
      {#each inputs as d (d.id)}<option value={d.id}>{label(d)}</option>{/each}
    </select>
  </label>
  <div class="inline meter-row"><span class="label">Level</span><LevelMeter rms={lv.candidate} label="Microphone level" /></div>
</section>

<section class="card list">
  <Toggle label="Use the microphone" hint="Captions of your own voice." on={prefs.mic_enabled} change={(v) => patch({ mic_enabled: v })} />
</section>

<div class="actions">
  <button class="btn" type="button" onclick={test} disabled={listening}>{testLeft > 0 ? `Listening… ${testLeft}` : 'Test'}</button>
  <span class="status" role="status">
    {#if testLeft > 0}Speak, or play some audio. The meters should move.{:else if listening}Already listening. The meters are live.{:else}Listens for 5 seconds so you can check the meters.{/if}
  </span>
  {#if loadError}<span class="status" data-err role="alert">{loadError}</span>{/if}
</div>

<style>
  .meter-row { margin-top: var(--s3); }
  .meter-row .label { width: 3.5em; color: var(--text-2); }
</style>
