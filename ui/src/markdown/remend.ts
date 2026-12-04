import { fenceCloses, fenceOpen, mathCloses, mathOpens } from './split';

/**
 * "remend": make an unfinished tail renderable. Closes open fences, `$$` blocks,
 * half-typed table rows and dangling inline code / bold. Only ever applied to the
 * open tail, never to frozen blocks.
 */
export function remend(tail: string): string {
  const lines = tail.split('\n');
  let fence: { char: string; len: number } | null = null;
  let inMath = false;
  let lastBlank = -1;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!.replace(/\r$/, '');
    if (fence) {
      if (fenceCloses(line, fence.char, fence.len)) fence = null;
      continue;
    }
    if (inMath) {
      if (mathCloses(line)) inMath = false;
      continue;
    }
    const f = fenceOpen(line);
    if (f) {
      fence = f;
      continue;
    }
    if (mathOpens(line)) {
      inMath = true;
      continue;
    }
    if (line.trim() === '') lastBlank = i;
  }

  if (fence) {
    // A partial closing fence ("``" when 3 are needed) should not show up as code content.
    const last = lines[lines.length - 1]!.trim();
    if (lines.length > 1 && last.length > 0 && last.length < fence.len && [...last].every((c) => c === fence!.char)) {
      lines.pop();
      return lines.join('\n').replace(/\n*$/, '') + '\n' + fence.char.repeat(fence.len);
    }
    return tail.replace(/\n*$/, '') + '\n' + fence.char.repeat(fence.len);
  }
  if (inMath) return tail.replace(/\n*$/, '') + '\n$$';

  return closeInline(fixTable(lines), lastBlank);
}

const DELIM_ROW = /^\s*\|?\s*:?-*:?\s*(\|\s*:?-*:?\s*)*$/;
const isPipeLine = (s: string) => s.trimStart().startsWith('|');
const cellCount = (s: string) => s.trim().replace(/^\||\|$/g, '').split('|').length;

/** Complete a half-typed table: header + partial delimiter row, or a row missing its closing pipe. */
function fixTable(lines: string[]): string {
  const n = lines.length;
  const last = lines[n - 1]!;
  const prev = n >= 2 ? lines[n - 2]! : '';

  // Header followed by a partial delimiter row ("|---" or "| --- | -").
  if (n >= 2 && isPipeLine(prev) && isPipeLine(last) && last.includes('-') && DELIM_ROW.test(last) && !isPipeLine(n >= 3 ? lines[n - 3]! : '')) {
    let fixed = last.replace(/\s+$/, '');
    if (!fixed.endsWith('|')) fixed += '|';
    for (let i = cellCount(last); i < cellCount(prev); i++) fixed += '---|';
    return [...lines.slice(0, n - 1), fixed].join('\n');
  }
  // Mid-row: close it so the cell count is stable.
  if (n >= 3 && isPipeLine(last) && !/\|\s*$/.test(last) && isPipeLine(prev)) {
    return [...lines.slice(0, n - 1), last.replace(/\s+$/, '') + ' |'].join('\n');
  }
  return lines.join('\n');
}

function closeInline(text: string, lastBlank: number): string {
  // Only the trailing paragraph-ish segment can have a dangling inline mark.
  const seg = text.split('\n').slice(lastBlank + 1).join('\n');
  if (seg.includes('```') || seg.includes('~~~')) return text;
  const ticks = (seg.match(/(?<!\\)`/g) ?? []).length;
  if (ticks % 2 === 1) return text + '`';
  const bold = (seg.replace(/`[^`]*`/g, '').match(/(?<!\\)\*\*/g) ?? []).length;
  if (bold % 2 === 1) return text.endsWith('**') ? text.slice(0, -2) : text + '**';
  return text;
}
