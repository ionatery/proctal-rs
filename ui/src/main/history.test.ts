import { expect, it } from 'vitest';
import type { HistoryEntry } from '../bindings/HistoryEntry';
import { groupByDay } from './history';

const at = (y: number, m: number, d: number, h: number) => new Date(y, m - 1, d, h).getTime();
const entry = (id: string, at_ms: number): HistoryEntry => ({ id, at_ms, kind: 'Answer', question: id, answer: '', feedback: null });

it('groups by local day, newest first, with Today and Yesterday labels', () => {
  const now = at(2026, 12, 4, 15);
  const groups = groupByDay([entry('old', at(2026, 11, 20, 9)), entry('a', at(2026, 12, 4, 9)), entry('y', at(2026, 12, 3, 23)), entry('b', at(2026, 12, 4, 14))], now, 'en-US');
  expect(groups.map((g) => g.label.split(',')[0])).toEqual(['Today', 'Yesterday', 'Friday']);
  expect(groups.map((g) => g.entries.map((e) => e.id))).toEqual([['b', 'a'], ['y'], ['old']]);
  expect(groups[2]!.key).toBe('2026-11-20');
});

it('returns no groups for no entries and does not mutate its input', () => {
  expect(groupByDay([])).toEqual([]);
  const input = [entry('a', 1), entry('b', 2)];
  groupByDay(input);
  expect(input.map((e) => e.id)).toEqual(['a', 'b']);
});
