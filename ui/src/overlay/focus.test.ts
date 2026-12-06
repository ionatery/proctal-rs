import { mount, tick, unmount } from 'svelte';
import { expect, it } from 'vitest';
import Overlay from './Overlay.svelte';

// jsdom has no matchMedia; the Ask box opens through a view transition that reads it.
globalThis.matchMedia ??= ((q: string) => ({ matches: false, media: q, addEventListener() {}, removeEventListener() {} })) as unknown as typeof matchMedia;

async function open() {
  const target = document.createElement('div');
  document.body.append(target);
  const app = mount(Overlay, { target });
  await new Promise((r) => setTimeout(r, 100));
  return { target, app };
}
const button = (t: HTMLElement, label: string) => [...t.querySelectorAll('button')].find((b) => b.textContent?.trim() === label)!;
const focusMode = (on: boolean) => window.dispatchEvent(new CustomEvent('proctal:focus-mode', { detail: { active: on } }));

it('a click on Ask opens the box without taking focus and points at the focus-mode key', async () => {
  const { target, app } = await open();
  button(target, 'Ask').click();
  await expect.poll(() => target.querySelector('.ask textarea')).toBeTruthy();
  const ta = target.querySelector<HTMLTextAreaElement>('.ask textarea')!;
  await tick();
  expect(document.activeElement).not.toBe(ta);
  expect(ta.placeholder).toContain('Press F4 to type');
  expect(target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(false);
  unmount(app);
});

it('focus mode opens Ask and focuses it; Esc ends the mode and closes the box', async () => {
  const { target, app } = await open();
  focusMode(true);
  await expect.poll(() => document.activeElement === target.querySelector('.ask textarea')).toBe(true);
  expect(target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(true);
  const ta = target.querySelector<HTMLTextAreaElement>('.ask textarea')!;
  ta.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await expect.poll(() => target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(false);
  await expect.poll(() => target.querySelector('.ask')).toBeNull();
  unmount(app);
});

it('Enter on Ask in navigate mode starts focus mode', async () => {
  const { target, app } = await open();
  window.dispatchEvent(new CustomEvent('proctal:nav-mode', { detail: { active: true } }));
  for (let i = 0; i < 10 && !target.querySelector('.nav-focus')?.textContent?.includes('Ask'); i++) {
    window.dispatchEvent(new CustomEvent('proctal:nav', { detail: { cmd: 'next' } }));
    await tick();
  }
  window.dispatchEvent(new CustomEvent('proctal:nav', { detail: { cmd: 'activate' } }));
  await expect.poll(() => document.activeElement === target.querySelector('.ask textarea')).toBe(true);
  expect(target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(true);
  focusMode(false);
  unmount(app);
});

it('Esc ends focus mode even when a button has the keyboard focus', async () => {
  const { target, app } = await open();
  focusMode(true);
  await expect.poll(() => target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(true);
  button(target, 'Capture').focus();
  window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
  await expect.poll(() => target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(false);
  unmount(app);
});

it('opening the follow-up box types there in focus mode, and a blur keeps the mode', async () => {
  const { target, app } = await open();
  button(target, 'Answer').click();
  await expect.poll(() => target.querySelector('.followups .fake'), { timeout: 8000 }).toBeTruthy();
  target.querySelector<HTMLButtonElement>('.followups .fake')!.click();
  const input = () => target.querySelector<HTMLInputElement>('.ask-fu input');
  await expect.poll(() => document.activeElement === input()).toBe(true);
  expect(target.querySelector('.ask')).toBeNull(); // the follow-up field, not the Ask box
  expect(target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(true);
  input()!.blur();
  await expect.poll(() => input()).toBeNull();
  expect(target.querySelector('main.overlay')!.classList.contains('focus-mode')).toBe(true);
  focusMode(false);
  unmount(app);
}, 15000);
