import { mount, unmount } from 'svelte';
import { expect, it } from 'vitest';
import Overlay from './Overlay.svelte';

const nav = (cmd: string) => window.dispatchEvent(new CustomEvent('proctal:nav', { detail: { cmd } }));
const mode = (active: boolean) => window.dispatchEvent(new CustomEvent('proctal:nav-mode', { detail: { active } }));

it('navigate mode shows the hint, highlights Answer, moves, activates and clears', async () => {
  const target = document.createElement('div');
  document.body.append(target);
  const app = mount(Overlay, { target });
  await new Promise((r) => setTimeout(r, 100));
  const focused = () => target.querySelector('.nav-focus');
  expect(target.querySelector('.nav-hint')).toBeNull();
  mode(true);
  await expect.poll(() => target.querySelector('.nav-hint')?.textContent).toContain('Navigate overlay');
  expect(focused()?.textContent).toContain('Answer');
  nav('next');
  await expect.poll(() => focused()?.textContent).toContain('Capture');
  expect(target.querySelectorAll('.nav-focus').length).toBe(1);
  nav('prev');
  await expect.poll(() => focused()?.textContent).toContain('Answer');
  nav('prev');
  await expect.poll(() => focused()?.textContent).toContain('Listen');
  nav('next');
  await expect.poll(() => focused()?.textContent).toContain('Answer');
  nav('activate');
  await expect.poll(() => target.querySelector('.question, .answer .skeleton, .answer p'), { timeout: 8000 }).not.toBeNull();
  mode(false);
  await expect.poll(() => target.querySelector('.nav-hint')).toBeNull();
  expect(focused()).toBeNull();
  unmount(app);
}, 20000);
