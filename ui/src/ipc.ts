/**
 * Typed IPC wrappers. The UI holds no business logic: it sends `UserAction`s and renders
 * what the engine streams back. Streams use one Tauri `Channel` per subscription (never
 * global events). Outside Tauri (plain `vite dev`, vitest, previews) every call is routed
 * to `src/mocks/`.
 *
 * Command names are the contract with `src-tauri/src/commands.rs`; they are all listed in
 * `COMMANDS` so the Rust side can be checked against one place.
 */
import { Channel, invoke } from '@tauri-apps/api/core';
import type { AppPreferences } from './bindings/AppPreferences';
import type { AudioDevice } from './bindings/AudioDevice';
import type { ContextDocument } from './bindings/ContextDocument';
import type { HistoryEntry } from './bindings/HistoryEntry';
import type { Permission } from './bindings/Permission';
import type { PermissionStatus } from './bindings/PermissionStatus';
import type { Speaker } from './bindings/Speaker';
import type { EngineEvent } from './bindings/EngineEvent';
import type { Levels } from './bindings/Levels';
import type { SessionPhase } from './bindings/SessionPhase';
import type { UserAction } from './bindings/UserAction';
import { validateLink } from './markdown/links';

export type { AppPreferences, AudioDevice, ContextDocument, EngineEvent, HistoryEntry, Levels, Permission, PermissionStatus, SessionPhase, Speaker, UserAction };

const COMMANDS = {
  perform: 'perform', // { action: UserAction }
  subscribeEvents: 'subscribe_events', // { onEvent: Channel<EngineEvent> }
  subscribePhase: 'subscribe_phase', // { onEvent: Channel<SessionPhase> }
  subscribeLevels: 'subscribe_levels', // { onEvent: Channel<Levels> }
  getPrefs: 'get_prefs', // -> AppPreferences
  setPrefs: 'set_prefs', // { prefs: AppPreferences }
  openLink: 'open_link', // { url: string } (Rust re-validates and confirms)
  secretSet: 'secret_set', // { account: string, value: string | null }
  secretHas: 'secret_has', // { account: string } -> boolean
  testConnection: 'test_connection', // { prefs, target } -> ms (unsaved settings, saved key)
  captureScreen: 'capture_screen', // () ; result arrives as EngineEvent::Images
  addImage: 'add_image', // RAW BODY: the image bytes (PNG, JPEG or WebP, <= 25 MB) from a paste or drop; the thumbnail arrives as EngineEvent::Images
  setEditorFocus: 'set_editor_focus', // { focused: boolean } turns overlay focus mode on/off (transient)
  hideOverlay: 'hide_overlay',
  showMainWindow: 'show_main_window',
  quitApp: 'quit_app', // (): cancels the engine, then exits the app
  setAnswerFont: 'set_answer_font', // { px: 13..24 }: Rust clamps, saves and pushes `proctal:prefs` to both windows
  listDevices: 'list_devices', // { speaker: Speaker } -> AudioDevice[]. Interviewer = system-audio (output/loopback) devices -> prefs.output_device; Candidate = microphones -> prefs.input_device. Default device first or flagged is_default.
  listDocuments: 'list_documents', // () -> ContextDocument[] (oldest first)
  importDocument: 'import_document', // RAW BODY: invoke(cmd, Uint8Array, { headers: { 'x-doc-name': encodeURIComponent(fileName) } }). Rust parses (pdf/docx/txt/md; <= 10 MB), guesses `kind` from the name (resume/cv -> Resume, jd/job -> JobDescription, else Notes), stores it, returns ContextDocument. Read with tauri::ipc::Request: body is InvokeBody::Raw.
  saveDocument: 'save_document', // { doc: ContextDocument } -> ContextDocument. doc.id === '' creates (Rust assigns id and imported_at); otherwise replaces the document with that id. Text is stored as given.
  deleteDocument: 'delete_document', // { id: string }
  listHistory: 'list_history', // { query: string | null } -> HistoryEntry[] newest first; query = case-insensitive substring over question + answer + feedback text; null/'' = all
  deleteHistory: 'delete_history', // { id: string }
  clearHistory: 'clear_history', // ()
  permissionStatus: 'permission_status', // { permission: Permission } -> PermissionStatus (no prompt)
  requestPermission: 'request_permission', // { permission: Permission } -> PermissionStatus (may show the OS prompt / open settings)
  setOverlayOpacity: 'set_overlay_opacity', // { value: 0.35..1, save: boolean }: live preview (save false) or final value; Rust saves it and pushes it to both windows
  pickDocuments: 'pick_documents', // () -> ContextDocument[]: system file picker (dialog plugin); Rust reads and imports the files; [] = cancelled
  showContextMenu: 'show_context_menu', // { hasSelection: boolean }: native Copy / Select all menu
  getImageBytes: 'get_image_bytes', // { id: string } -> raw bytes (the stored original behind a thumbnail)
  reorderImages: 'reorder_images', // { ids: string[] }: re-attach the images in this order
} as const;

export type Unsubscribe = () => void;

function inTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** The mock backend is a separate chunk for dev and tests only: the production build drops it. */
type Mocks = typeof import('./mocks');
let mocks: Promise<Mocks> | null = null;
const mock = (): Promise<Mocks> =>
  import.meta.env.DEV ? (mocks ??= import('./mocks')) : Promise.reject(new Error('The Proctal backend is not available.'));

function channelFor<T>(command: string, onEvent: (e: T) => void): Unsubscribe {
  const channel = new Channel<T>();
  let live = true;
  channel.onmessage = (e) => {
    if (live) onEvent(e);
  };
  void invoke(command, { onEvent: channel }).catch((err) => console.error(`${command} failed`, err));
  return () => {
    live = false;
    channel.onmessage = () => {};
  };
}

function mockSubscribe<T>(pick: (m: Mocks) => (cb: (e: T) => void) => Unsubscribe, onEvent: (e: T) => void): Unsubscribe {
  let off: Unsubscribe | null = null;
  let cancelled = false;
  void mock().then((m) => {
    if (!cancelled) off = pick(m)(onEvent);
  });
  return () => {
    cancelled = true;
    off?.();
  };
}

export async function perform(action: UserAction): Promise<void> {
  if (!inTauri()) return (await mock()).perform(action);
  await invoke(COMMANDS.perform, { action });
}

export function subscribe(onEvent: (e: EngineEvent) => void): Unsubscribe {
  return inTauri() ? channelFor(COMMANDS.subscribeEvents, onEvent) : mockSubscribe((m) => m.subscribeEvents, onEvent);
}

export function phase(onPhase: (p: SessionPhase) => void): Unsubscribe {
  return inTauri() ? channelFor(COMMANDS.subscribePhase, onPhase) : mockSubscribe((m) => m.subscribePhase, onPhase);
}

export function levels(onLevels: (l: Levels) => void): Unsubscribe {
  return inTauri() ? channelFor(COMMANDS.subscribeLevels, onLevels) : mockSubscribe((m) => m.subscribeLevels, onLevels);
}

export async function getPrefs(): Promise<AppPreferences> {
  if (!inTauri()) return (await mock()).getPrefs();
  return invoke<AppPreferences>(COMMANDS.getPrefs);
}

export async function setPrefs(prefs: AppPreferences): Promise<void> {
  if (!inTauri()) return (await mock()).setPrefs(prefs);
  await invoke(COMMANDS.setPrefs, { prefs });
}

/** Defence in depth: validate here too; Rust re-validates and asks for confirmation. */
export async function openLink(url: string): Promise<void> {
  if (!validateLink(url)) return;
  if (!inTauri()) return (await mock()).openLink(url);
  await invoke(COMMANDS.openLink, { url });
}

export async function secretSet(account: string, value: string | null): Promise<void> {
  if (!inTauri()) return (await mock()).secretSet(account, value);
  await invoke(COMMANDS.secretSet, { account, value });
}

export async function secretHas(account: string): Promise<boolean> {
  if (!inTauri()) return (await mock()).secretHas(account);
  return invoke<boolean>(COMMANDS.secretHas, { account });
}

type TestTarget = 'answer' | 'transcription';

/** Tests unsaved connection settings against the saved key. Resolves to ms (first token / first session event). */
export async function testConnection(prefs: AppPreferences, target: TestTarget): Promise<number> {
  if (!inTauri()) return (await mock()).testConnection(prefs, target);
  return invoke<number>(COMMANDS.testConnection, { prefs, target });
}

export async function captureScreen(): Promise<void> {
  if (!inTauri()) return (await mock()).captureScreen();
  await invoke(COMMANDS.captureScreen);
}

export const MAX_IMAGE_BYTES = 25 * 1024 * 1024;
export const IMAGE_TYPES = ['image/png', 'image/jpeg', 'image/webp'];

/** Sends a pasted or dropped image's raw bytes to Rust, which decodes it and answers with `EngineEvent::Images`. */
export async function addImage(bytes: Uint8Array): Promise<void> {
  if (bytes.byteLength === 0) throw new Error('That image is empty.');
  if (bytes.byteLength > MAX_IMAGE_BYTES) throw new Error('That image is larger than 25 MB. Use a smaller one.');
  if (!inTauri()) return (await mock()).addImage(bytes);
  await invoke(COMMANDS.addImage, bytes);
}

/** The overlay accepts this many attached images (the UI enforces it so the limit is visible). */
export const MAX_IMAGES = 6;

/** Full-size bytes behind a thumbnail, or null when Rust no longer has them (the UI then uses the thumbnail). */
export async function getImageBytes(id: string): Promise<Uint8Array | null> {
  if (!inTauri()) return (await mock()).getImageBytes(id);
  try {
    return new Uint8Array(await invoke<ArrayBuffer>(COMMANDS.getImageBytes, { id }));
  } catch {
    return null;
  }
}

export async function reorderImages(ids: string[]): Promise<void> {
  if (!inTauri()) return (await mock()).reorderImages(ids);
  await invoke(COMMANDS.reorderImages, { ids });
}

/** Live preview (`save: false`) or final value (`save: true`) of the overlay opacity. */
export async function setOverlayOpacity(value: number, save: boolean): Promise<void> {
  if (!inTauri()) return (await mock()).setOverlayOpacity(value, save);
  await invoke(COMMANDS.setOverlayOpacity, { value, save });
}

export async function showContextMenu(hasSelection: boolean): Promise<void> {
  if (!inTauri()) return;
  await invoke(COMMANDS.showContextMenu, { hasSelection });
}

/** Copies text to the clipboard through Rust (works without webview focus). */
export async function copyText(text: string): Promise<void> {
  if (!inTauri()) return navigator.clipboard.writeText(text);
  await invoke('copy_text', { text });
}

/** Turns overlay focus mode on or off; Rust answers with a `proctal:focus-mode` event. */
export async function setEditorFocus(focused: boolean): Promise<void> {
  if (!inTauri()) {
    window.dispatchEvent(new CustomEvent('proctal:focus-mode', { detail: { active: focused } }));
    return;
  }
  await invoke(COMMANDS.setEditorFocus, { focused });
}

export async function hideOverlay(): Promise<void> {
  if (!inTauri()) return;
  await invoke(COMMANDS.hideOverlay);
}

export async function showMainWindow(): Promise<void> {
  if (!inTauri()) return;
  await invoke(COMMANDS.showMainWindow);
}

/** Quit Proctal (the only way to exit now that there is no tray icon). */
export async function quitApp(): Promise<void> {
  if (!inTauri()) return (await mock()).quitApp();
  await invoke(COMMANDS.quitApp);
}

/** Overlay A-/A+ and the adjust keys: set the answer text size (clamped by Rust). */
export async function setAnswerFont(px: number): Promise<void> {
  if (!inTauri()) return (await mock()).setAnswerFont(px);
  await invoke(COMMANDS.setAnswerFont, { px });
}

// ---- Audio ----

export async function listDevices(speaker: Speaker): Promise<AudioDevice[]> {
  if (!inTauri()) return (await mock()).listDevices(speaker);
  return invoke<AudioDevice[]>(COMMANDS.listDevices, { speaker });
}

// ---- Context documents ----

const MAX_DOCUMENT_BYTES = 10 * 1024 * 1024;

export async function listDocuments(): Promise<ContextDocument[]> {
  if (!inTauri()) return (await mock()).listDocuments();
  return invoke<ContextDocument[]>(COMMANDS.listDocuments);
}

/** Sends the file's raw bytes to Rust (never parsed in the UI) as a raw request body; the name travels percent-encoded in `x-doc-name`. */
export async function importDocument(name: string, bytes: Uint8Array): Promise<ContextDocument> {
  if (bytes.byteLength > MAX_DOCUMENT_BYTES) throw new Error('That file is larger than 10 MB. Choose a smaller file or paste the text instead.');
  if (!inTauri()) return (await mock()).importDocument(name, bytes);
  return invoke<ContextDocument>(COMMANDS.importDocument, bytes, { headers: { 'x-doc-name': encodeURIComponent(name) } });
}

/** Opens the system file picker; Rust reads and imports the chosen files. Resolves to [] when cancelled. */
export async function pickDocuments(): Promise<ContextDocument[]> {
  if (!inTauri()) return (await mock()).pickDocuments();
  return invoke<ContextDocument[]>(COMMANDS.pickDocuments);
}

export async function saveDocument(doc: ContextDocument): Promise<ContextDocument> {
  if (!inTauri()) return (await mock()).saveDocument(doc);
  return invoke<ContextDocument>(COMMANDS.saveDocument, { doc });
}

export async function deleteDocument(id: string): Promise<void> {
  if (!inTauri()) return (await mock()).deleteDocument(id);
  await invoke(COMMANDS.deleteDocument, { id });
}

// ---- History ----

export async function listHistory(query: string | null = null): Promise<HistoryEntry[]> {
  if (!inTauri()) return (await mock()).listHistory(query);
  return invoke<HistoryEntry[]>(COMMANDS.listHistory, { query });
}

export async function deleteHistory(id: string): Promise<void> {
  if (!inTauri()) return (await mock()).deleteHistory(id);
  await invoke(COMMANDS.deleteHistory, { id });
}

export async function clearHistory(): Promise<void> {
  if (!inTauri()) return (await mock()).clearHistory();
  await invoke(COMMANDS.clearHistory);
}

// ---- Permissions ----

export async function permissionStatus(permission: Permission): Promise<PermissionStatus> {
  if (!inTauri()) return (await mock()).permissionStatus(permission);
  return invoke<PermissionStatus>(COMMANDS.permissionStatus, { permission });
}

export async function requestPermission(permission: Permission): Promise<PermissionStatus> {
  if (!inTauri()) return (await mock()).requestPermission(permission);
  return invoke<PermissionStatus>(COMMANDS.requestPermission, { permission });
}

// ---- Practice ----

/** Category -> weight (0..10). Rust normalises. */
export type PracticeMix = Record<string, number>;

/** Ask a follow-up about the current answer (typed, or a suggestion chip). */
export async function followUp(text: string): Promise<void> {
  const t = text.trim();
  if (t) await perform({ kind: 'FollowUp', text: t });
}

export async function startPractice(count: number, mix: PracticeMix): Promise<void> {
  await perform({ kind: 'StartPractice', count, mix });
}
