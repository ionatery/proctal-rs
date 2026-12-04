import { mount, unmount } from 'svelte';
import { expect, it } from 'vitest';
import type { PracticeFeedback } from '../bindings/PracticeFeedback';
import FeedbackView from './FeedbackView.svelte';
import Ring from './Ring.svelte';

const feedback: PracticeFeedback = {
  question_index: 0,
  scores: [
    { criterion: 'Structure', score: 4, note: 'Clear.' },
    { criterion: 'Specificity', score: 2, note: 'Vague.' },
  ],
  worked: ['Good opening.'],
  improve: ['Add a number.'],
  model_answer: '## Model\n\nUse a **hash map**.\n\n[x](javascript:alert(1)) <script>alert(1)</script>',
};

it('renders rubric bars, What worked, Improve (critique) and a safe markdown model answer', async () => {
  const target = document.createElement('div');
  document.body.append(target);
  const app = mount(FeedbackView, { target, props: { feedback } });
  const bars = [...target.querySelectorAll('.bar')];
  expect(bars.map((b) => b.getAttribute('aria-label'))).toEqual(['Structure: 4 out of 5', 'Specificity: 2 out of 5']);
  expect((target.querySelector('.scores li') as HTMLElement).style.getPropertyValue('--v')).toBe('0.8');
  expect(target.querySelector('h3.worked')?.textContent).toBe('What worked');
  expect(target.querySelector('h3.improve')?.textContent).toBe('Improve');
  expect(target.querySelector('.points.improve li')?.textContent).toBe('Add a number.');
  expect(target.querySelectorAll('.points:not(.improve) li')).toHaveLength(1);
  await expect.poll(() => target.querySelector('.md h2')?.textContent).toBe('Model');
  expect(target.querySelector('.md strong')?.textContent).toBe('hash map');
  expect(target.querySelector('.md a')).toBeNull();
  expect(target.querySelector('.md script')).toBeNull();
  unmount(app);
});

it('omits empty sections and shows the timer ring as a fraction', () => {
  const target = document.createElement('div');
  document.body.append(target);
  const a = mount(FeedbackView, { target, props: { feedback: { ...feedback, worked: [], improve: [] } } });
  expect(target.querySelector('h3.worked')).toBeNull();
  expect(target.querySelector('h3.improve')).toBeNull();
  unmount(a);
  const r = mount(Ring, { target, props: { remaining: 45, total: 90 } });
  const ring = target.querySelector('.ring') as HTMLElement;
  expect(ring.style.getPropertyValue('--p')).toBe('0.5');
  expect(ring.textContent).toContain('0:45');
  unmount(r);
});
