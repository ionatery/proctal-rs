import { mount, unmount } from 'svelte';
import { expect, it } from 'vitest';
import Overlay from './Overlay.svelte';

it('streams the mock answer into the answer surface (heading, list, code, math)', async () => {
  const target = document.createElement('div');
  document.body.append(target);
  const app = mount(Overlay, { target });
  await new Promise((r) => setTimeout(r, 100)); // let the mock subscriptions attach
  const answer = [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === 'Answer')!;
  answer.click();
  await expect.poll(() => target.querySelector('.md h2')?.textContent, { timeout: 8000 }).toBe('Use a hash map');
  await expect.poll(() => target.querySelector('.md .math-block .katex') !== null, { timeout: 8000 }).toBe(true);
  await expect.poll(() => target.querySelector('button.md-link')?.getAttribute('data-url'), { timeout: 8000 }).toBe('https://en.wikipedia.org/wiki/Hash_table');
  expect(target.querySelector('.md ul li')).not.toBeNull();
  expect(target.querySelector('.md .code-block')).not.toBeNull();
  expect(target.querySelector('.md a')).toBeNull();
  unmount(app);
}, 15000);

it('runs the practice flow in the overlay: question, submit, feedback, next, end', async () => {
  const target = document.createElement('div');
  document.body.append(target);
  const app = mount(Overlay, { target });
  await new Promise((r) => setTimeout(r, 100));
  const btn = (label: string) => [...target.querySelectorAll('button')].find((b) => b.textContent?.trim() === label);
  btn('Practice')!.click();
  await expect.poll(() => target.querySelector('.practice-text p')?.textContent, { timeout: 4000 }).toContain('disagreed');
  await expect.poll(() => btn('Submit answer') !== undefined, { timeout: 4000 }).toBe(true);
  btn('Submit answer')!.click();
  await expect.poll(() => target.querySelector('.feedback .scores li') !== null, { timeout: 4000 }).toBe(true);
  expect(target.querySelector('h3.improve')).not.toBeNull();
  btn('Next question')!.click();
  await expect.poll(() => target.querySelector('.practice-text p')?.textContent, { timeout: 4000 }).toContain('URL shortener');
  btn('End session')!.click();
  await expect.poll(() => target.querySelector('.practice-text'), { timeout: 4000 }).toBeNull();
  unmount(app);
}, 20000);
