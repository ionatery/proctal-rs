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
  for (const k of ['move', 'nudge', 'resize', 'opacity', 'text size', '[', ']', 'Enter', 'Esc']) expect(hint).toContain(k);
  expect(target.querySelector('main.overlay.adjusting')).not.toBeNull();
  window.dispatchEvent(new CustomEvent('proctal:adjust', { detail: { active: false } }));
  await expect.poll(() => target.querySelector('.adjust-hint'), { timeout: 2000 }).toBeNull();
  unmount(app);
});

it('follows opacity events in its slider without fading the page itself', async () => {
  const { target, app } = await open();
  window.dispatchEvent(new CustomEvent('proctal:opacity', { detail: 0.6 }));
  const slider = target.querySelector<HTMLInputElement>('.more-menu input[type="range"]')!;
  await expect.poll(() => slider.value).toBe('60');
  // Whole-window alpha is applied natively; the page must not fade on top of it.
  const main = target.querySelector<HTMLElement>('main.overlay')!;
  expect(main.style.opacity).toBe('');
  expect(main.style.getPropertyValue('--overlay-opacity')).toBe('');
  unmount(app);
});

it('applies answer and caption sizes live from prefs events and clamps the scale', async () => {
  const { target, app } = await open();
  const main = () => target.querySelector<HTMLElement>('main.overlay')!;
  window.dispatchEvent(new CustomEvent('proctal:prefs', { detail: { answer_font_px: 22, caption_font_px: 16, ui_scale_pct: 120 } }));
  await expect.poll(() => main().style.getPropertyValue('--answer-px')).toBe('22px');
  expect(main().style.getPropertyValue('--caption-px')).toBe('16px');
  expect(document.documentElement.style.getPropertyValue('--ui-scale')).toBe('1.2');
  // Out-of-range values (a stale or hostile event) are clamped, never applied raw.
  window.dispatchEvent(new CustomEvent('proctal:prefs', { detail: { answer_font_px: 99, caption_font_px: 2, ui_scale_pct: 500 } }));
  await expect.poll(() => main().style.getPropertyValue('--answer-px')).toBe('24px');
  expect(main().style.getPropertyValue('--caption-px')).toBe('11px');
  expect(document.documentElement.style.getPropertyValue('--ui-scale')).toBe('1.3');
  window.dispatchEvent(new CustomEvent('proctal:prefs', { detail: { answer_font_px: 17, caption_font_px: 13, ui_scale_pct: 100 } }));
  unmount(app);
});

it('A- / A+ in the More menu step the answer size and show it', async () => {
  const { target, app } = await open();
  const main = () => target.querySelector<HTMLElement>('main.overlay')!;
  const btn = (label: string) => target.querySelector<HTMLButtonElement>(`.more-menu button[aria-label="${label}"]`)!;
  await expect.poll(() => main().style.getPropertyValue('--answer-px')).toBe('17px');
  btn('Larger answer text').click();
  await expect.poll(() => main().style.getPropertyValue('--answer-px')).toBe('18px');
  expect(target.querySelector('.more-menu .textsize')?.textContent).toContain('18 px');
  btn('Smaller answer text').click();
  await expect.poll(() => main().style.getPropertyValue('--answer-px')).toBe('17px');
  btn('Smaller answer text').click();
  await expect.poll(() => main().style.getPropertyValue('--answer-px')).toBe('16px');
  btn('Larger answer text').click(); // back to 17 for later tests (the mock keeps prefs)
  await expect.poll(() => main().style.getPropertyValue('--answer-px')).toBe('17px');
  const items = [...target.querySelectorAll('.more-menu .item')].map((b) => b.textContent?.trim());
  expect(items).toContain('Open Proctal');
  expect(items).toContain('Quit Proctal');
  unmount(app);
});
