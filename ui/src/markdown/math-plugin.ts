import type { MarkdownIt } from 'markdown-it';
import { renderMath } from './enhance';

const DOLLAR = 0x24;
const BACKSLASH = 0x5c;

/** `$..$`, inline `$$..$$` and block `$$ .. $$` for markdown-it. Output goes through enhance.renderMath. */
export function mathPlugin(md: MarkdownIt): void {
  md.inline.ruler.before('escape', 'math_inline', (state, silent) => {
    const src = state.src;
    const pos = state.pos;
    if (src.charCodeAt(pos) !== DOLLAR) return false;
    const display = src.charCodeAt(pos + 1) === DOLLAR;
    const delim = display ? '$$' : '$';
    const start = pos + delim.length;
    if (start >= state.posMax) return false;
    if (!display && /[\s$]/.test(src[start]!)) return false;
    let end = start;
    for (;;) {
      end = src.indexOf(delim, end);
      if (end < 0 || end + delim.length > state.posMax) return false;
      if (src.charCodeAt(end - 1) === BACKSLASH) {
        end++;
        continue;
      }
      break;
    }
    if (end === start) return false;
    if (!display) {
      if (/\s/.test(src[end - 1]!)) return false; // "$ x $" is not math
      if (/\d/.test(src[end + 1] ?? '')) return false; // "$5 and $6"
    }
    if (!silent) {
      const token = state.push(display ? 'math_inline_display' : 'math_inline', 'span', 0);
      token.content = src.slice(start, end);
    }
    state.pos = end + delim.length;
    return true;
  });

  md.block.ruler.before(
    'fence',
    'math_block',
    (state, startLine, endLine, silent) => {
      if (state.sCount[startLine]! - state.blkIndent >= 4) return false;
      const bStart = state.bMarks[startLine]! + state.tShift[startLine]!;
      const max = state.eMarks[startLine]!;
      if (state.src.slice(bStart, bStart + 2) !== '$$') return false;
      const first = state.src.slice(bStart + 2, max).trimEnd();
      let content = first;
      let next = startLine + 1;
      if (first.endsWith('$$')) {
        content = first.slice(0, -2);
      } else if (first.includes('$$')) {
        return false; // "$$x$$ and text": inline rule handles it
      } else {
        for (; next < endLine; ) {
          const ls = state.bMarks[next]! + state.tShift[next]!;
          const line = state.src.slice(ls, state.eMarks[next]!).trimEnd();
          next++;
          if (line.endsWith('$$')) {
            content += '\n' + line.slice(0, -2);
            break;
          }
          content += '\n' + line;
        }
      }
      if (silent) return true;
      const token = state.push('math_block', 'div', 0);
      token.content = content.trim();
      token.map = [startLine, next];
      state.line = next;
      return true;
    },
    { alt: ['paragraph', 'reference', 'blockquote', 'list'] },
  );

  md.renderer.rules.math_inline = (tokens, i) => renderMath(tokens[i]!.content, false);
  md.renderer.rules.math_inline_display = (tokens, i) => renderMath(tokens[i]!.content, true);
  md.renderer.rules.math_block = (tokens, i) => `<div class="math-block">${renderMath(tokens[i]!.content, true)}</div>\n`;
}
