<script lang="ts">
  import { secretHas, secretSet, setPrefs, testConnection, type AppPreferences } from '../ipc';
  import type { ProviderKind } from '../bindings/ProviderKind';
  import type { Reasoning } from '../bindings/Reasoning';

  let { prefs, onsaved }: { prefs: AppPreferences; onsaved: (p: AppPreferences) => void } = $props();

  const ACCOUNT = 'api-key';
  const T_ACCOUNT = 'transcribe-api-key';
  const OPENAI_URL = 'https://api.openai.com';
  const fields = ['provider', 'endpoint', 'answer_model', 'deep_model', 'transcribe_model', 'language', 'reasoning', 'transcribe_shared', 'transcribe_provider', 'transcribe_endpoint'] as const;
  type Conn = Pick<AppPreferences, (typeof fields)[number]>;

  const pick = (p: AppPreferences | Conn): Conn =>
    Object.fromEntries(fields.map((f) => [f, typeof p[f] === 'string' ? (p[f] as string).trim() : p[f]])) as Conn;

  // Edit a draft; nothing is saved until "Save". Rust validates the endpoint on save.
  // svelte-ignore state_referenced_locally
  let draft = $state<Conn>(pick(prefs));
  const dirty = $derived(fields.some((f) => pick(draft)[f] !== prefs[f]));
  const azure = $derived(draft.provider === 'Azure');
  const noun = $derived(azure ? 'deployment' : 'model');
  const tAzure = $derived(draft.transcribe_provider === 'Azure');
  const tNoun = $derived((draft.transcribe_shared ? azure : tAzure) ? 'deployment' : 'model');

  let saveMsg = $state<{ ok: boolean; text: string } | null>(null);
  let testMsg = $state<{ ok: boolean; text: string } | null>(null);
  let testing = $state(false);
  let tTestMsg = $state<{ ok: boolean; text: string } | null>(null);
  let tTesting = $state(false);
  let saving = $state(false);

  // Remember each provider's endpoint so switching back and forth doesn't lose typing.
  // svelte-ignore state_referenced_locally
  const lastEndpoint: Record<ProviderKind, string> = { Azure: prefs.provider === 'Azure' ? prefs.endpoint : '', OpenAi: OPENAI_URL };
  function setProvider(p: ProviderKind) {
    if (p === draft.provider) return;
    lastEndpoint[draft.provider] = draft.endpoint.trim();
    draft.endpoint = lastEndpoint[p];
    draft.provider = p;
  }

  // svelte-ignore state_referenced_locally
  const lastTEndpoint: Record<ProviderKind, string> = { Azure: prefs.transcribe_provider === 'Azure' ? prefs.transcribe_endpoint : '', OpenAi: OPENAI_URL };
  function setTProvider(p: ProviderKind) {
    if (p === draft.transcribe_provider) return;
    lastTEndpoint[draft.transcribe_provider] = draft.transcribe_endpoint.trim();
    draft.transcribe_endpoint = lastTEndpoint[p];
    draft.transcribe_provider = p;
  }

  const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));
  const merged = (): AppPreferences => ({ ...($state.snapshot(prefs) as AppPreferences), ...pick($state.snapshot(draft) as Conn) });

  async function save() {
    saving = true;
    saveMsg = null;
    const next = merged();
    try {
      await setPrefs(next);
      onsaved(next);
      saveMsg = { ok: true, text: 'Saved.' };
    } catch (e) {
      saveMsg = { ok: false, text: errText(e) };
    } finally {
      saving = false;
    }
  }

  // A passing test saves a dirty draft, so a forgotten "Save" doesn't lose the settings.
  async function autoSave(): Promise<string> {
    if (!dirty) return '';
    const next = merged();
    try {
      await setPrefs(next);
      onsaved(next);
      saveMsg = { ok: true, text: 'Saved.' };
      return ' Settings saved.';
    } catch (e) {
      saveMsg = { ok: false, text: errText(e) };
      return '';
    }
  }

  async function test() {
    testing = true;
    testMsg = null;
    try {
      const ms = await testConnection(merged(), 'answer');
      testMsg = { ok: true, text: `Connected. First token in ${ms} ms.${await autoSave()}` };
    } catch (e) {
      testMsg = { ok: false, text: errText(e) };
    } finally {
      testing = false;
    }
  }

  async function testTranscription() {
    tTesting = true;
    tTestMsg = null;
    try {
      const ms = await testConnection(merged(), 'transcription');
      tTestMsg = { ok: true, text: `Transcription connected in ${ms} ms.${await autoSave()}` };
    } catch (e) {
      tTestMsg = { ok: false, text: errText(e) };
    } finally {
      tTesting = false;
    }
  }

  // API key: stored in the system keychain by Rust and never read back.
  let key = $state('');
  let hasKey = $state<boolean | null>(null);
  $effect(() => void secretHas(ACCOUNT).then((v) => (hasKey = v)));
  async function saveKey() {
    await secretSet(ACCOUNT, key.trim() || null);
    key = '';
    hasKey = await secretHas(ACCOUNT);
  }
  async function removeKey() {
    await secretSet(ACCOUNT, null);
    hasKey = await secretHas(ACCOUNT);
  }

  // Separate transcription key.
  let tKey = $state('');
  let hasTKey = $state<boolean | null>(null);
  $effect(() => void secretHas(T_ACCOUNT).then((v) => (hasTKey = v)));
  async function saveTKey() {
    await secretSet(T_ACCOUNT, tKey.trim() || null);
    tKey = '';
    hasTKey = await secretHas(T_ACCOUNT);
  }
  async function removeTKey() {
    await secretSet(T_ACCOUNT, null);
    hasTKey = await secretHas(T_ACCOUNT);
  }

  const reasonings: [Reasoning, string][] = [
    ['None', 'None'],
    ['Low', 'Low'],
    ['Medium', 'Medium'],
    ['High', 'High'],
  ];
</script>

<form class="conn" onsubmit={(e) => (e.preventDefault(), save())}>
  <section class="card">
    <h2>Provider</h2>
    <div class="segmented" role="radiogroup" aria-label="Provider">
      <button type="button" role="radio" aria-checked={azure} onclick={() => setProvider('Azure')}>Azure OpenAI</button>
      <button type="button" role="radio" aria-checked={!azure} onclick={() => setProvider('OpenAi')}>OpenAI</button>
    </div>
    <label class="field">
      <span>Endpoint</span>
      <input type="url" spellcheck="false" autocomplete="off" bind:value={draft.endpoint} placeholder={azure ? 'https://your-resource.openai.azure.com' : OPENAI_URL} />
      <small>
        {#if azure}
          Your resource URL, ending in <code>.openai.azure.com</code> or <code>.services.ai.azure.com</code>. The <code>/openai/v1</code> path is added for you.
        {:else}
          Use <code>{OPENAI_URL}</code>.
        {/if}
      </small>
    </label>
  </section>

  <section class="card">
    <h2>Models</h2>
    <div class="grid">
      <label class="field">
        <span>Answer {noun}</span>
        <input spellcheck="false" autocomplete="off" bind:value={draft.answer_model} placeholder={azure ? 'my-fast-deployment' : 'model name'} />
        <small>Fast model for live answers.</small>
      </label>
      <label class="field">
        <span>Deep {noun}</span>
        <input spellcheck="false" autocomplete="off" bind:value={draft.deep_model} placeholder="Optional" />
        <small>Harder questions and practice scoring.</small>
      </label>
    </div>
    <div class="field">
      <span id="reasoning-label">Reasoning effort</span>
      <div class="segmented" role="radiogroup" aria-labelledby="reasoning-label">
        {#each reasonings as [value, label]}
          <button type="button" role="radio" aria-checked={draft.reasoning === value} onclick={() => (draft.reasoning = value)}>{label}</button>
        {/each}
      </div>
      <small>Higher effort answers more carefully but starts more slowly.</small>
    </div>
  </section>

  <section class="card">
    <h2>Transcription</h2>
    <label class="switch-row">
      <input type="checkbox" role="switch" bind:checked={draft.transcribe_shared} />
      <span>Use the answer connection</span>
    </label>
    <small class="hint">
      {draft.transcribe_shared ? 'Captions use the provider, endpoint and key above.' : 'Captions use their own provider, endpoint and key, set below.'}
    </small>
    {#if !draft.transcribe_shared}
      <div class="segmented" role="radiogroup" aria-label="Transcription provider">
        <button type="button" role="radio" aria-checked={tAzure} onclick={() => setTProvider('Azure')}>Azure OpenAI</button>
        <button type="button" role="radio" aria-checked={!tAzure} onclick={() => setTProvider('OpenAi')}>OpenAI</button>
      </div>
      <label class="field">
        <span>Transcription endpoint</span>
        <input type="url" spellcheck="false" autocomplete="off" bind:value={draft.transcribe_endpoint} placeholder={tAzure ? 'https://your-resource.services.ai.azure.com' : OPENAI_URL} />
      </label>
    {/if}
    <div class="grid">
      <label class="field">
        <span>Transcription {tNoun}</span>
        <input spellcheck="false" autocomplete="off" bind:value={draft.transcribe_model} placeholder={tNoun === 'deployment' ? 'my-transcribe-deployment' : 'model name'} />
        <small>Realtime speech-to-text for captions.</small>
      </label>
      <label class="field">
        <span>Language</span>
        <input spellcheck="false" autocomplete="off" bind:value={draft.language} placeholder="en" maxlength="12" />
        <small>Spoken language code, e.g. <code>en</code> or <code>de</code>.</small>
      </label>
    </div>
    <div class="inline-actions">
      <button class="btn ghost" type="button" disabled={tTesting} onclick={testTranscription}>{tTesting ? 'Testing…' : 'Test transcription'}</button>
      {#if tTestMsg}<span class="status" role="status" data-ok={tTestMsg.ok ? '' : undefined} data-err={tTestMsg.ok ? undefined : ''}>{tTestMsg.text}</span>{/if}
    </div>
  </section>

  <div class="actions">
    <button class="btn" type="submit" disabled={!dirty || saving}>{saving ? 'Saving…' : 'Save'}</button>
    <button class="btn ghost" type="button" disabled={testing} onclick={test}>{testing ? 'Testing…' : 'Test connection'}</button>
    {#if saveMsg}<span class="status" data-ok={saveMsg.ok ? '' : undefined} data-err={saveMsg.ok ? undefined : ''}>{saveMsg.text}</span>{/if}
    {#if testMsg}<span class="status" role="status" data-ok={testMsg.ok ? '' : undefined} data-err={testMsg.ok ? undefined : ''}>{testMsg.text}</span>{/if}
  </div>
</form>

<section class="card">
  <h2>API key</h2>
  <form class="stack" onsubmit={(e) => (e.preventDefault(), saveKey())}>
    <input type="password" autocomplete="off" aria-label="API key" bind:value={key} placeholder={hasKey ? 'A key is saved. Enter a new one to replace it.' : 'Paste your API key'} />
    <div class="inline">
      <button class="btn" type="submit" disabled={!key.trim()}>Save key</button>
      {#if hasKey}<button class="btn ghost" type="button" onclick={removeKey}>Remove</button>{/if}
      <span class="status" data-ok={hasKey ? '' : undefined}>{hasKey ? 'Saved in the system keychain' : 'Not saved yet'}</span>
    </div>
  </form>
</section>

{#if !draft.transcribe_shared}
  <section class="card">
    <h2>Transcription API key</h2>
    <form class="stack" onsubmit={(e) => (e.preventDefault(), saveTKey())}>
      <input type="password" autocomplete="off" aria-label="Transcription API key" bind:value={tKey} placeholder={hasTKey ? 'A key is saved. Enter a new one to replace it.' : 'Paste the transcription API key'} />
      <div class="inline">
        <button class="btn" type="submit" disabled={!tKey.trim()}>Save key</button>
        {#if hasTKey}<button class="btn ghost" type="button" onclick={removeTKey}>Remove</button>{/if}
        <span class="status" data-ok={hasTKey ? '' : undefined}>{hasTKey ? 'Saved in the system keychain' : 'Not saved yet'}</span>
      </div>
    </form>
  </section>
{/if}

<style>
  .conn { display: contents; }
  .field { display: grid; gap: 5px; margin-top: var(--s3); }
  .field > span { font-weight: 600; font-size: 12.5px; }
  .field small { color: var(--text-2); font-size: 11.5px; line-height: 1.4; }
  .field code { font-family: ui-monospace, 'SF Mono', 'Cascadia Code', monospace; font-size: 0.95em; }
  .field input { width: 100%; box-sizing: border-box; }
  .grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); column-gap: var(--s4); }
  .actions { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s3); margin: 0 0 var(--s4); }
  .btn.ghost { background: color-mix(in srgb, var(--text) 9%, transparent); color: var(--text); box-shadow: none; }
  .btn.ghost:hover:not(:disabled) { background: color-mix(in srgb, var(--text) 14%, transparent); }
  .switch-row { display: flex; align-items: center; gap: var(--s3); font-weight: 600; font-size: 12.5px; cursor: pointer; }
  .hint { display: block; color: var(--text-2); font-size: 11.5px; line-height: 1.4; margin: 4px 0 var(--s3); }
  .inline-actions { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s3); margin-top: var(--s3); }
  .status[data-err] { color: var(--critique); }
</style>
