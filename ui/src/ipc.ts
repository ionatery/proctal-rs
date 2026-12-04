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
import type { EngineEvent } from './bindings/EngineEvent';
import type { Levels } from './bindings/Levels';
import type { SessionPhase } from './bindings/SessionPhase';
import type { UserAction } from './bindings/UserAction';
import { validateLink } from './markdown/links';

export type { AppPreferences, EngineEvent, Levels, SessionPhase, UserAction };

export const COMMANDS = {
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
  setEditorFocus: 'set_editor_focus', // { focused: boolean } toggles overlay key-ability
  hideOverlay: 'hide_overlay',
  showMainWindow: 'show_main_window',
} as const;

export type Unsubscribe = () => void;

export function inTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

/** The mock backend is a separate chunk; it is never loaded inside Tauri. */
type Mocks = typeof import('./mocks');
let mocks: Promise<Mocks> | null = null;
const mock = () => (mocks ??= import('./mocks'));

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

export type TestTarget = 'answer' | 'transcription';

/** Tests unsaved connection settings against the saved key. Resolves to ms (first token / first session event). */
export async function testConnection(prefs: AppPreferences, target: TestTarget): Promise<number> {
  if (!inTauri()) return (await mock()).testConnection(prefs, target);
  return invoke<number>(COMMANDS.testConnection, { prefs, target });
}

export async function captureScreen(): Promise<void> {
  if (!inTauri()) return (await mock()).captureScreen();
  await invoke(COMMANDS.captureScreen);
}

export async function setEditorFocus(focused: boolean): Promise<void> {
  if (!inTauri()) return;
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
