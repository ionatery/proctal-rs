/**
 * Model-output repairs applied per block before parsing (reference: MathMarkdown.cs).
 *  - `\( .. \)` -> `$..$`, `\[ .. \]` -> `$$ .. $$`, outside code.
 */
const CODE_SPANS = /(`{3,}|~{3,})[\s\S]*?(?:\1[`~]*|$)|`[^`\n]*`/g;

export function normalizeMath(src: string): string {
  if (!src.includes('\\(') && !src.includes('\\[')) return src;
  let out = '';
  let last = 0;
  const convert = (s: string) =>
    s
      .replace(/(?<!\\)\\\[([\s\S]*?)(?<!\\)\\\]/g, (_m, body: string) => `\n$$\n${body.trim()}\n$$\n`)
      .replace(/(?<!\\)\\\(([\s\S]*?)(?<!\\)\\\)/g, (_m, body: string) => `$${body.trim()}$`);
  for (const m of src.matchAll(CODE_SPANS)) {
    out += convert(src.slice(last, m.index)) + m[0];
    last = m.index + m[0].length;
  }
  return out + convert(src.slice(last));
}

/** Repair model typos inside equations only: `/frac` -> `\frac`, `\dfrac` -> `\frac`. */
export function normalizeFormula(src: string): string {
  return src
    .replace(/(?<![\\\p{L}])\/(text|frac|dfrac|tfrac|sqrt|times|cdot)(?![A-Za-z])/gu, '\\$1')
    .replace(/(?<!\\)\\(?:dfrac|tfrac)(?![A-Za-z])/g, '\\frac');
}
