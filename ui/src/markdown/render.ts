import MarkdownItImpl, { type MarkdownIt } from 'markdown-it';
import { escapeHtml, highlight, renderMath } from './enhance';
import { validateLink } from './links';
import { mathPlugin } from './math-plugin';
import { normalizeMath } from './normalize';

/**
 * Safe, synchronous Markdown -> HTML for untrusted LLM text.
 *  - html:false (raw HTML is escaped), linkify off
 *  - links: https:/mailto: only, rendered as <button data-url> (never <a href>)
 *  - images are never loaded; alt text is shown instead
 */
function createMd(): MarkdownIt {
  const md = new MarkdownItImpl({ html: false, linkify: false, typographer: false, breaks: false });
  md.validateLink = validateLink;
  md.use(mathPlugin);

  md.renderer.rules.link_open = (tokens, i) => {
    const href = String(tokens[i]!.attrGet('href') ?? '');
    // markdown-it percent-encodes/normalises href; re-validate the final string.
    if (!validateLink(href)) return '<span class="md-link-invalid">';
    return `<button type="button" class="md-link" data-url="${escapeHtml(href)}" title="${escapeHtml(href)}">`;
  };
  md.renderer.rules.link_close = (tokens, i) => {
    // Matching open decided validity; closing tag is derived from the open token's href.
    let depth = 0;
    for (let j = i - 1; j >= 0; j--) {
      const t = tokens[j]!;
      if (t.type === 'link_close') depth++;
      else if (t.type === 'link_open') {
        if (depth === 0) return validateLink(String(t.attrGet('href') ?? '')) ? '</button>' : '</span>';
        depth--;
      }
    }
    return '</button>';
  };
  md.renderer.rules.image = (tokens, i) => {
    const alt = tokens[i]!.content;
    return `<span class="md-image">${alt ? `[image: ${escapeHtml(alt)}]` : '[image]'}</span>`;
  };

  md.renderer.rules.fence = (tokens, i) => {
    const tok = tokens[i]!;
    const lang = (tok.info.trim().split(/\s+/)[0] ?? '').replace(/[^\w+#.-]/g, '');
    const code = tok.content.replace(/\n$/, '');
    if (/^(math|latex|tex)$/i.test(lang)) {
      return `<div class="math-block">${renderMath(code, true)}</div>\n`;
    }
    const hl = lang ? highlight(code, lang) : null;
    const body = hl ?? `<pre><code>${escapeHtml(code)}</code></pre>`;
    return `<div class="code-block">${codeHead(lang)}${body}</div>
`;
  };
  md.renderer.rules.code_block = (tokens, i) =>
    `<div class="code-block">${codeHead('')}<pre><code>${escapeHtml(tokens[i]!.content)}</code></pre></div>
`;
  return md;
}

/** Header: language label + copy button (handled by event delegation in Markdown.svelte). */
function codeHead(lang: string): string {
  return `<div class="code-head"><span class="code-lang">${escapeHtml(lang || 'text')}</span><button type="button" class="code-copy" aria-label="Copy code">Copy</button></div>`;
}

let instance: MarkdownIt | null = null;

export function renderMarkdown(source: string): string {
  instance ??= createMd();
  return instance.render(normalizeMath(source));
}
