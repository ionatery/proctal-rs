/** Key capture → Tauri accelerator strings (e.g. `CmdOrCtrl+Shift+L`). Presentation-only: Rust validates and registers. */
import type { HotkeyMap } from '../bindings/HotkeyMap';

export type KeyInput = Pick<KeyboardEvent, 'code' | 'key' | 'ctrlKey' | 'metaKey' | 'shiftKey' | 'altKey'>;
type Captured = { ok: true; accelerator: string } | { ok: false; reason: string } | { ok: 'pending' } | { ok: 'cancel' };

const MODIFIER_CODES = /^(Control|Shift|Alt|Meta|OS)(Left|Right)?$/;
const FUNCTION_CODE = /^F([1-9]|1[0-9]|2[0-4])$/;

const NAMED: Record<string, string> = {
  Space: 'Space', Enter: 'Enter', Tab: 'Tab', Backspace: 'Backspace', Delete: 'Delete', Insert: 'Insert',
  Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown',
  ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right',
  Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Backslash: String.fromCharCode(92), Semicolon: ';', Quote: "'", Comma: ',', Period: '.', Slash: '/', Backquote: '`',
};

/** The physical key (layout- and Shift-independent), or null for keys we don't accept. */
function keyName(code: string): string | null {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3);
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  if (FUNCTION_CODE.test(code)) return code;
  return NAMED[code] ?? null;
}

/** `mac`: ⌘ is the primary modifier (`CmdOrCtrl`); elsewhere Ctrl is, and the Windows key is `Super`. */
export function captureAccelerator(e: KeyInput, mac: boolean): Captured {
  if (e.code === 'Escape') return { ok: 'cancel' };
  if (MODIFIER_CODES.test(e.code)) return { ok: 'pending' };
  const key = keyName(e.code);
  if (!key) return { ok: false, reason: 'That key can’t be used in a shortcut.' };
  // Windows reserves F12 for the debugger, so RegisterHotKey can't use it, with or without modifiers.
  if (!mac && key === 'F12') return { ok: false, reason: 'Windows reserves F12, pick another key.' };
  const parts: string[] = [];
  const primary = mac ? e.metaKey : e.ctrlKey;
  if (primary) parts.push('CmdOrCtrl');
  if (mac ? e.ctrlKey : false) parts.push('Ctrl');
  if (!mac && e.metaKey) parts.push('Super');
  if (e.altKey) parts.push('Alt');
  if (e.shiftKey) parts.push('Shift');
  // A function key may stand alone on both platforms.
  if (parts.length === 0 && FUNCTION_CODE.test(key)) return { ok: true, accelerator: key };
  // Option/Alt (with or without Shift) types characters on macOS and AltGr on Windows: it needs a real modifier too.
  const strong = primary || (mac ? e.ctrlKey : e.metaKey);
  if (!strong) {
    return { ok: false, reason: e.altKey ? 'Option or Alt alone types characters. Add Command or Control.' : 'Add Command or Control (or the Windows key) to the combination.' };
  }
  return { ok: true, accelerator: [...parts, key].join('+') };
}

export function formatAccelerator(acc: string, mac: boolean): string {
  const sym: Record<string, string> = mac
    ? { CmdOrCtrl: '⌘', Ctrl: '⌃', Alt: '⌥', Shift: '⇧', Super: '⌘' }
    : { CmdOrCtrl: 'Ctrl', Ctrl: 'Ctrl', Alt: 'Alt', Shift: 'Shift', Super: 'Win' };
  return acc.split('+').map((p) => sym[p] ?? p).join(mac ? '' : '+');
}

/** Combinations the OS or common apps already own. A warning only; Rust still has the final say on registration. */
const RESERVED = new Set(['CmdOrCtrl+C', 'CmdOrCtrl+V', 'CmdOrCtrl+X', 'CmdOrCtrl+Z', 'CmdOrCtrl+A', 'CmdOrCtrl+S', 'CmdOrCtrl+Q', 'CmdOrCtrl+W', 'CmdOrCtrl+Tab', 'Alt+Tab', 'Alt+F4', 'CmdOrCtrl+Space', 'Super+L', 'Super+D']);

export type HotkeyId = keyof HotkeyMap;

/** Returns a message per conflicting shortcut id: duplicates within the map, or a reserved system combination. */
export function findConflicts(map: HotkeyMap): Partial<Record<HotkeyId, string>> {
  const out: Partial<Record<HotkeyId, string>> = {};
  const ids = Object.keys(map) as HotkeyId[];
  for (const id of ids) {
    const acc = map[id];
    if (!acc) continue;
    const other = ids.find((o) => o !== id && map[o]?.toLowerCase() === acc.toLowerCase());
    if (other) out[id] = `Already used by another Proctal shortcut.`;
    else if (RESERVED.has(acc)) out[id] = 'The system or most apps already use this combination.';
  }
  return out;
}
