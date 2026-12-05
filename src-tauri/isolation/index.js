// Isolation hook: every IPC message passes through here before it reaches Rust.
// Deny by default: only the app's own command names, with a basic shape check on the
// arguments, get through. Rust still validates everything again; this is defence in depth.
// Keep COMMANDS in sync with `COMMANDS` in `src-tauri/build.rs`.
(() => {
  const COMMANDS = new Set([
    'perform',
    'subscribe_events',
    'subscribe_phase',
    'subscribe_levels',
    'get_prefs',
    'set_prefs',
    'open_link',
    'secret_set',
    'secret_has',
    'test_connection',
    'capture_screen',
    'add_image',
    'set_editor_focus',
    'hide_overlay',
    'show_main_window',
    'quit_app',
    'set_answer_font',
    'list_devices',
    'list_documents',
    'import_document',
    'save_document',
    'delete_document',
    'list_history',
    'delete_history',
    'clear_history',
    'permission_status',
    'request_permission',
    'set_overlay_opacity',
    'pick_documents',
    'show_context_menu',
    'get_image_bytes',
    'reorder_images',
    // Needed by `data-tauri-drag-region`.
    'plugin:window|start_dragging',
  ]);

  const MAX_DOC_BYTES = 10 * 1024 * 1024;
  const MAX_IMAGE_BYTES = 25 * 1024 * 1024;
  const MAX_TEXT = 1024 * 1024;
  const ACTION_KINDS = new Set([
    'ToggleListening',
    'Answer',
    'AnswerImages',
    'Cancel',
    'RemoveImage',
    'ClearImages',
    'ClearTranscript',
    'StartPractice',
    'SubmitPracticeAnswer',
    'NextQuestion',
    'EndPractice',
    'CopyAnswer',
    'FollowUp',
  ]);
  const SECRET_ACCOUNTS = new Set(['api-key', 'transcribe-api-key']);
  const PERMISSIONS = new Set(['Microphone', 'SystemAudio', 'ScreenRecording']);
  const SPEAKERS = new Set(['Interviewer', 'Candidate']);
  const UUID = /^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/;

  const fail = (why) => {
    throw new Error(`Blocked by isolation hook: ${why}`);
  };
  const isObj = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
  const isStr = (v, max = MAX_TEXT) => typeof v === 'string' && v.length <= max;
  const need = (ok, why) => ok || fail(why);
  const byteLength = (v) =>
    v instanceof ArrayBuffer || ArrayBuffer.isView(v) ? v.byteLength : Array.isArray(v) ? v.length : -1;

  const checkers = {
    perform: (a) => {
      need(isObj(a.action) && ACTION_KINDS.has(a.action.kind), 'unknown action');
      if (a.action.kind === 'RemoveImage') need(typeof a.action.id === 'string' && UUID.test(a.action.id), 'bad image id');
      if (a.action.kind === 'Answer') need(a.action.typed === null || isStr(a.action.typed), 'bad question');
      if (a.action.kind === 'FollowUp') need(isStr(a.action.text, 8192), 'bad follow-up');
    },
    subscribe_events: (a) => need(a.onEvent !== undefined, 'missing channel'),
    subscribe_phase: (a) => need(a.onEvent !== undefined, 'missing channel'),
    subscribe_levels: (a) => need(a.onEvent !== undefined, 'missing channel'),
    set_prefs: (a) => need(isObj(a.prefs), 'bad prefs'),
    open_link: (a) => need(isStr(a.url, 4096), 'bad url'),
    secret_set: (a) => {
      need(SECRET_ACCOUNTS.has(a.account), 'unknown secret');
      need(a.value === null || a.value === undefined || isStr(a.value, 8192), 'bad secret value');
    },
    secret_has: (a) => need(SECRET_ACCOUNTS.has(a.account), 'unknown secret'),
    test_connection: (a) => {
      need(isObj(a.prefs), 'bad prefs');
      need(a.target === 'answer' || a.target === 'transcription', 'bad target');
    },
    set_editor_focus: (a) => need(typeof a.focused === 'boolean', 'bad focus flag'),
    list_devices: (a) => need(SPEAKERS.has(a.speaker), 'bad speaker'),
    save_document: (a) => need(isObj(a.doc) && isStr(a.doc.text, 20 * 1024 * 1024) && isStr(a.doc.title, 4096), 'bad document'),
    delete_document: (a) => need(isStr(a.id, 64) && UUID.test(a.id), 'bad id'),
    list_history: (a) => need(a.query === null || a.query === undefined || isStr(a.query, 4096), 'bad query'),
    delete_history: (a) => need(isStr(a.id, 64) && UUID.test(a.id), 'bad id'),
    permission_status: (a) => need(PERMISSIONS.has(a.permission), 'bad permission'),
    request_permission: (a) => need(PERMISSIONS.has(a.permission), 'bad permission'),
    set_overlay_opacity: (a) => {
      need(typeof a.value === 'number' && a.value >= 0.35 && a.value <= 1, 'bad opacity');
      need(typeof a.save === 'boolean', 'bad save flag');
    },
    set_answer_font: (a) => need(Number.isInteger(a.px) && a.px >= 13 && a.px <= 24, 'bad font size'),
    show_context_menu: (a) => need(typeof a.hasSelection === 'boolean', 'bad selection flag'),
    get_image_bytes: (a) => need(isStr(a.id, 64) && UUID.test(a.id), 'bad image id'),
    reorder_images: (a) => need(Array.isArray(a.ids) && a.ids.length <= 64 && a.ids.every((x) => isStr(x, 64) && UUID.test(x)), 'bad image ids'),
  };

  window.__TAURI_ISOLATION_HOOK__ = (message) => {
    if (!isObj(message) || typeof message.cmd !== 'string') fail('malformed message');
    if (!COMMANDS.has(message.cmd)) fail(`command not allowed: ${message.cmd.slice(0, 64)}`);

    const body = message.payload;
    if (message.cmd === 'import_document' || message.cmd === 'add_image') {
      // Raw body: a byte buffer, size-capped before it reaches Rust.
      const n = byteLength(body);
      need(n > 0, 'empty body');
      need(n <= (message.cmd === 'add_image' ? MAX_IMAGE_BYTES : MAX_DOC_BYTES), 'body too large');
    } else {
      const args = body === undefined || body === null ? {} : body;
      need(isObj(args), 'bad arguments');
      checkers[message.cmd]?.(args);
    }
    return message;
  };
})();
