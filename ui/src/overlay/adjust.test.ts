import { mount, unmount } from 'svelte';
import { expect, it } from 'vitest';
import Overlay from './Overlay.svelte';

async function open() {
  const target = document.createElement('div');
  document.body.append(target);
  const app = mount(Overlay, { target });
  await new Promise((r) => setTimeout(r, 100));
  return { target, app };
}

it('shows follow-up chips after an answer and a chip click asks that follow-up', async () => {
  const { target, app } = await open();
  [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Answer')!.click();
  await expect.poll(() => target.querySelectorAll('.followups .fu-chip').length, { timeout: 8000 }).toBe(3);
  expect(target.querySelector('.followups .fake')?.textContent).toContain('Ask a follow-up');
  const chip = target.querySelector<HTMLButtonElement>('.followups .fu-chip')!;
  const text = chip.textContent!;
  chip.click();
  await expect.poll(() => target.querySelector('.question')?.textContent, { timeout: 4000 }).toContain(text);
  expect(target.querySelectorAll('.followups .fu-chip').length).toBe(0); // cleared while the follow-up streams
  unmount(app);
}, 20000);

it('shows the adjust-mode hint with its keys while Rust says the mode is active', async () => {
  const { target, app } = await open();
  expect(target.querySelector('.adjust-hint')).toBeNull();
  window.dispatchEvent(new CustomEvent('proctal:adjust', { detail: { active: true } }));
  await expect.poll(() => target.querySelector('.adjust-hint')?.textContent, { timeout: 2000 }).toContain('Adjust overlay');
  const hint = target.querySelector('.adjust-hint')!.textContent!;
  for (const k of ['move', 'nudge', 'resize', 'opacity', 'Enter', 'Esc']) expect(hint).toContain(k);
  expect(target.querySelector('main.overlay.adjusting')).not.toBeNull();
  window.dispatchEvent(new CustomEvent('proctal:adjust', { detail: { active: false } }));
  await expect.poll(() => target.querySelector('.adjust-hint'), { timeout: 2000 }).toBeNull();
  unmount(app);
});

it('applies opacity events to the overlay content only', async () => {
  const { target, app } = await open();
  window.dispatchEvent(new CustomEvent('proctal:opacity', { detail: 0.6 }));
  await expect.poll(() => target.querySelector<HTMLElement>('main.overlay')?.style.getPropertyValue('--overlay-opacity')).toBe('0.6');
  const slider = target.querySelector<HTMLInputElement>('.tray input[type="range"]')!;
  expect(slider.value).toBe('60');
  unmount(app);
});
