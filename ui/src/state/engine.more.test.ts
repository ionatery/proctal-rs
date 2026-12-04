import { expect, it } from 'vitest';
import { EngineStore } from './engine.svelte';

it('keeps suggestion chips for the current answer only', () => {
  const store = new EngineStore();
  store.apply({ kind: 'Answer', data: { kind: 'Start', answer_id: 5, question: 'Q?' } });
  store.apply({ kind: 'Suggestions', data: { answer_id: 4, items: ['stale'] } });
  expect(store.suggestions).toEqual([]);
  store.apply({ kind: 'Suggestions', data: { answer_id: 5, items: ['What about O(n)?', 'Why a map?'] } });
  expect(store.suggestions).toEqual(['What about O(n)?', 'Why a map?']);
  store.apply({ kind: 'Answer', data: { kind: 'Start', answer_id: 6, question: 'Follow-up' } });
  expect(store.suggestions).toEqual([]);
});

it('a new practice question clears the stale answer, error and chips; clear transcript empties the rail', () => {
  const store = new EngineStore();
  store.apply({ kind: 'Answer', data: { kind: 'Start', answer_id: 1, question: 'Old Q' } });
  store.apply({ kind: 'Answer', data: { kind: 'Delta', answer_id: 1, text: 'old answer' } });
  store.apply({ kind: 'Answer', data: { kind: 'Failed', answer_id: 1, message: 'Old error.' } });
  store.apply({ kind: 'Practice', data: { kind: 'Question', index: 1, total: 2, text: 'New?', category: 'Coding', follow_up_of: null } });
  expect(store.answer).toBe('');
  expect(store.question).toBe('');
  expect(store.notice).toBeNull();
  store.apply({ kind: 'Caption', data: { id: 2, speaker: 'Candidate', text: 'mine', is_final: true, started_at_ms: 0 } });
  store.clearCaptions();
  expect(store.captions).toEqual([]);
  store.notice = 'No answer was captured.';
  store.apply({ kind: 'Practice', data: { kind: 'Finished' } });
  expect(store.notice).toBeNull();
});

it('a follow-up on practice feedback streams inline and gets its own chips', () => {
  const store = new EngineStore();
  store.apply({ kind: 'Practice', data: { kind: 'Question', index: 1, total: 2, text: 'Q', category: 'Coding', follow_up_of: null } });
  store.apply({ kind: 'Practice', data: { kind: 'Feedback', question_index: 1, scores: [], worked: [], improve: [], model_answer: 'm' } });
  store.apply({ kind: 'Answer', data: { kind: 'Start', answer_id: 7, question: 'Why?' } });
  store.apply({ kind: 'Answer', data: { kind: 'Delta', answer_id: 7, text: 'Because.' } });
  store.apply({ kind: 'Answer', data: { kind: 'Done', answer_id: 7, usage: null, tier: null } });
  store.apply({ kind: 'Suggestions', data: { answer_id: 7, items: ['Ask about trade-offs'] } });
  expect(store.feedback).not.toBeNull();
  expect(store.answer).toBe('Because.');
  expect(store.suggestions).toEqual(['Ask about trade-offs']);
});

it('captions render in turn-id order even when an older turn first shows up late', () => {
  const store = new EngineStore();
  const cap = (id: number, text: string, is_final: boolean) =>
    store.apply({ kind: 'Caption', data: { id, speaker: 'Interviewer', text, is_final, started_at_ms: id } });
  cap(2, 'Please solve', false);
  cap(1, 'What is the derivative', true);
  expect(store.captions.map((c) => c.id)).toEqual([1, 2]);
});
