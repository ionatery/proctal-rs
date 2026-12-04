import { escapeHtml, renderMath } from './enhance';

/**
 * Light inline rendering for short spoken text (captions, questions): plain text with inline
 * `$..$` (or `$$..$$`) maths through KaTeX, and nothing else. No Markdown, no block elements,
 * so a caption can never grow headings or lists. The same guards as the full maths plugin
 * apply ("$ x $" and "$5 and $6" are not maths). Output is escaped HTML.
 */
export function renderInline(text: string): string {
  let out = '';
  let i = 0;
  while (i < text.length) {
    const d = text.indexOf('$', i);
    if (d < 0) break;
    const delim = text[d + 1] === '$' ? '$$' : '$';
    const start = d + delim.length;
    let end = -1;
    if (start < text.length && !/\s/.test(text[start]!) && text[start] !== '$') {
      let from = start;
      for (;;) {
        const e = text.indexOf(delim, from);
        if (e < 0) break;
        if (text[e - 1] === '\\') {
          from = e + 1;
          continue;
        }
        end = e;
        break;
      }
    }
    if (end > start && !/\s/.test(text[end - 1]!) && !/\d/.test(text[end + delim.length] ?? '')) {
      out += escapeHtml(text.slice(i, d)) + renderMath(text.slice(start, end), false);
      i = end + delim.length;
    } else {
      out += escapeHtml(text.slice(i, d + 1));
      i = d + 1;
    }
  }
  return out + escapeHtml(text.slice(i));
}
