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
