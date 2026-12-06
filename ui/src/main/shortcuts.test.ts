import { expect, it } from 'vitest';
import { captureAccelerator, findConflicts, formatAccelerator, type KeyInput } from './shortcuts';

const ev = (code: string, mods: Partial<KeyInput> = {}): KeyInput => ({ code, key: '', ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...mods });

it('records Ctrl+Shift+L as CmdOrCtrl+Shift+L on Windows/Linux', () => {
  expect(captureAccelerator(ev('KeyL', { ctrlKey: true, shiftKey: true }), false)).toEqual({ ok: true, accelerator: 'CmdOrCtrl+Shift+L' });
});

it('records Cmd+Shift+Space on macOS and keeps Ctrl distinct', () => {
  expect(captureAccelerator(ev('Space', { metaKey: true, shiftKey: true }), true)).toEqual({ ok: true, accelerator: 'CmdOrCtrl+Shift+Space' });
  expect(captureAccelerator(ev('Digit1', { metaKey: true, ctrlKey: true }), true)).toEqual({ ok: true, accelerator: 'CmdOrCtrl+Ctrl+1' });
});

it('maps the Windows key to Super and arrows to Up/Down', () => {
  expect(captureAccelerator(ev('ArrowUp', { metaKey: true }), false)).toEqual({ ok: true, accelerator: 'Super+Up' });
});

it('records a bare function key on macOS and keeps the Windows modifier requirement', () => {
  for (const key of ['F8', 'F9', 'F10', 'F11', 'F12']) {
    expect(captureAccelerator(ev(key), true)).toEqual({ ok: true, accelerator: key });
    expect(captureAccelerator(ev(key), false).ok).toBe(false);
  }
});

it('rejects Option/Alt-only combinations and unmodified keys', () => {
  for (const mac of [true, false]) {
    expect(captureAccelerator(ev('KeyL', { altKey: true }), mac).ok).toBe(false);
    expect(captureAccelerator(ev('KeyL', { altKey: true, shiftKey: true }), mac).ok).toBe(false);
    expect(captureAccelerator(ev('KeyL', { shiftKey: true }), mac).ok).toBe(false);
    expect(captureAccelerator(ev('KeyL'), mac).ok).toBe(false);
  }
  expect(captureAccelerator(ev('KeyL', { ctrlKey: true, altKey: true }), false)).toEqual({ ok: true, accelerator: 'CmdOrCtrl+Alt+L' });
});

it('waits on bare modifiers and cancels on Escape', () => {
  expect(captureAccelerator(ev('ShiftLeft', { shiftKey: true }), false)).toEqual({ ok: 'pending' });
  expect(captureAccelerator(ev('Escape'), false)).toEqual({ ok: 'cancel' });
});

it('formats accelerators per platform', () => {
  expect(formatAccelerator('CmdOrCtrl+Shift+L', true)).toBe('⌘⇧L');
  expect(formatAccelerator('CmdOrCtrl+Shift+L', false)).toBe('Ctrl+Shift+L');
});

it('detects duplicates and reserved combinations', () => {
  const map = { show_hide: 'CmdOrCtrl+Shift+Space', listen: 'cmdorctrl+shift+space', answer: 'CmdOrCtrl+C', capture: null, practice: 'CmdOrCtrl+Shift+P', adjust_overlay: null };
  const c = findConflicts(map);
  expect(Object.keys(c).sort()).toEqual(['answer', 'listen', 'show_hide']);
});
