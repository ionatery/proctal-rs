import { expect, it } from 'vitest';
import { EngineStore } from './engine.svelte';

it('keeps the partial answer when a cancelled answer ends with Done, with no notice', () => {
  const store = new EngineStore();
  store.apply({ kind: 'Answer', data: { kind: 'Start', answer_id: 1, question: 'Q?' } });
  store.apply({ kind: 'Answer', data: { kind: 'Delta', answer_id: 1, text: 'partial' } });
  store.apply({ kind: 'Answer', data: { kind: 'Done', answer_id: 1, usage: null, tier: null } });
  expect(store.streaming).toBe(false);
  expect(store.answer).toBe('partial');
  expect(store.notice).toBeNull();
});

it('shows a Failed message as a notice and stops streaming', () => {
  const store = new EngineStore();
  store.apply({ kind: 'Answer', data: { kind: 'Start', answer_id: 2, question: 'Q?' } });
  store.apply({ kind: 'Answer', data: { kind: 'Failed', answer_id: 2, message: 'Provider down.' } });
  expect(store.streaming).toBe(false);
  expect(store.notice).toBe('Provider down.');
});
