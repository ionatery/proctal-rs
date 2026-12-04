import { expect, it } from 'vitest';
import { practiceKicker } from './kicker';

const q = { index: 1, total: 3, category: 'Behavioural', follow_up_of: null };

it('shows the 1-based index as-is, not index + 1', () => {
  expect(practiceKicker(q).text).toBe('Behavioural · 1 of 3');
  expect(practiceKicker({ ...q, index: 2 }).text).toBe('Behavioural · 2 of 3');
});

it('is last only on the final question', () => {
  expect(practiceKicker(q).last).toBe(false);
  expect(practiceKicker({ ...q, index: 3 }).last).toBe(true);
});

it('a follow-up keeps its parent counter, carries a badge, and does not advance', () => {
  const k = practiceKicker({ ...q, index: 2, follow_up_of: 1 });
  expect(k.followUp).toBe(true);
  expect(k.text).toBe('Behavioural · 1 of 3');
  expect(k.last).toBe(false);
  expect(practiceKicker(q).followUp).toBe(false);
});
