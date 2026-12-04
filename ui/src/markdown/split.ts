/**
 * Streaming block splitter.
 *
 * A block is "closed" only when later, complete input proves it can no longer change:
 *  - a fenced code block / `$$` block once its closing line has arrived, or
 *  - any other block once a *complete* line that starts a different block has arrived.
 * Everything after the last closed block is the open tail. A paragraph is never closed
 * by the line directly after it (setext `---` / `===`), nor by a blank line alone
 * (list continuation), so retroactive Markdown changes only ever touch the tail.
 *
 * Only newline-terminated lines are inspected; a partial last line is always tail,
 * so "1" -> "1." -> "1. item" cannot flip an earlier decision.
 */
export interface SplitResult {
  /** Source of each closed block, in order. */
  closed: string[];
  /** Number of characters of the input covered by `closed` (offset where the tail starts). */
  consumed: number;
  /** Open tail (the rest of the input). */
  tail: string;
}

const FENCE_OPEN = /^ *(`{3,}|~{3,})(.*)$/;
const LIST_MARKER = /^ {0,3}(?:[-*+]|\d{1,9}[.)])(?:\s|$)/;
const LIST_ANY = /^\s*(?:[-*+]|\d{1,9}[.)])(?:\s|$)/;

export function fenceOpen(line: string): { char: string; len: number } | null {
  const m = FENCE_OPEN.exec(line);
  if (!m) return null;
  const marker = m[1]!;
  // Backtick fences may not have backticks in the info string.
  if (marker[0] === '`' && m[2]!.includes('`')) return null;
  return { char: marker[0]!, len: marker.length };
}

export function fenceCloses(line: string, char: string, len: number): boolean {
  const t = line.trim();
  if (t.length < len) return false;
  for (let i = 0; i < t.length; i++) if (t[i] !== char) return false;
  return true;
}

/** `$$` opens a display-math block when the line starts with it and does not close itself. */
export function mathOpens(line: string): boolean {
  const t = line.trim();
  if (!t.startsWith('$$')) return false;
  return !t.slice(2).includes('$$');
}

export function mathCloses(line: string): boolean {
  return line.trimEnd().endsWith('$$');
}

type Mode = 'none' | 'text' | 'fence' | 'math';

export function splitBlocks(text: string, from = 0): SplitResult {
  const closed: string[] = [];
  let consumed = from;
  let blockStart = -1;
  let mode = 'none' as Mode;
  let listBlock = false;
  let pendingBlank = false;
  let fenceChar = '`';
  let fenceLen = 3;
  let fenceInText = false; // fence nested in a list item: the block continues after it closes
  let pos = from;

  const close = (end: number) => {
    if (blockStart >= 0 && end > blockStart) closed.push(text.slice(blockStart, end));
    consumed = end;
    blockStart = -1;
    mode = 'none';
    pendingBlank = false;
  };
  const enterFence = (f: { char: string; len: number }, nested: boolean) => {
    mode = 'fence';
    fenceChar = f.char;
    fenceLen = f.len;
    fenceInText = nested;
  };

  while (pos < text.length) {
    const nl = text.indexOf('\n', pos);
    if (nl < 0) break; // partial last line is always tail
    const start = pos;
    const end = nl + 1;
    pos = end;
    const line = text.slice(start, nl).replace(/\r$/, '');

    if (mode === 'fence') {
      if (fenceCloses(line, fenceChar, fenceLen)) {
        if (fenceInText) {
          mode = 'text';
          pendingBlank = false;
        } else close(end);
      }
      continue;
    }
    if (mode === 'math') {
      if (mathCloses(line)) close(end);
      continue;
    }

    if (line.trim() === '') {
      if (mode === 'text') pendingBlank = true;
      continue;
    }

    if (mode === 'text') {
      const f = fenceOpen(line);
      if (pendingBlank) {
        if (listBlock && (/^ {2,}\S/.test(line) || LIST_ANY.test(line))) {
          pendingBlank = false;
          if (f) enterFence(f, true);
          continue;
        }
        close(start);
      } else if ((f || mathOpens(line)) && !listBlock) {
        close(start); // a fence or `$$` interrupts a paragraph
      } else {
        if (f) enterFence(f, true);
        continue;
      }
    }

    // A new block starts at `start`.
    blockStart = start;
    pendingBlank = false;
    const f = fenceOpen(line);
    if (f) enterFence(f, false);
    else if (mathOpens(line)) mode = 'math';
    else {
      mode = 'text';
      listBlock = LIST_MARKER.test(line);
    }
  }

  return { closed, consumed, tail: text.slice(consumed) };
}
