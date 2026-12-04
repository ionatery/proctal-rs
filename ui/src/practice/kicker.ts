import type { PracticeQuestion } from '../bindings/PracticeQuestion';

/**
 * The practice question's counter. `index` is 1-based and shown as-is; a follow-up keeps its
 * parent's number (it does not advance "n of total").
 */
export function practiceKicker(q: Pick<PracticeQuestion, 'index' | 'total' | 'category' | 'follow_up_of'>) {
  const followUp = q.follow_up_of !== null && q.follow_up_of !== undefined;
  const n = followUp ? q.follow_up_of! : q.index;
  return { text: `${q.category} · ${n} of ${q.total}`, followUp, last: n >= q.total };
}
