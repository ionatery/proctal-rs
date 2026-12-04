import type { HistoryEntry } from '../bindings/HistoryEntry';

export type DayGroup = { key: string; label: string; entries: HistoryEntry[] };

const pad = (n: number) => String(n).padStart(2, '0');
export const dayKey = (ms: number): string => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
};

/** Groups entries by local calendar day, newest day first, newest entry first within a day. */
export function groupByDay(entries: HistoryEntry[], now: number = Date.now(), locale?: string): DayGroup[] {
  const today = dayKey(now);
  const yesterday = dayKey(new Date(new Date(now).getFullYear(), new Date(now).getMonth(), new Date(now).getDate() - 1, 12).getTime());
  const map = new Map<string, HistoryEntry[]>();
  for (const e of [...entries].sort((a, b) => b.at_ms - a.at_ms)) {
    const k = dayKey(e.at_ms);
    (map.get(k) ?? map.set(k, []).get(k)!).push(e);
  }
  return [...map].map(([key, list]) => ({
    key,
    label: key === today ? 'Today' : key === yesterday ? 'Yesterday' : new Date(list[0]!.at_ms).toLocaleDateString(locale, { weekday: 'long', month: 'long', day: 'numeric' }),
    entries: list,
  }));
}

export const timeOf = (ms: number, locale?: string) => new Date(ms).toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' });
