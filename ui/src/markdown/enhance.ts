/**
 * Lazily-loaded renderers (KaTeX, Shiki). They live in their own chunks so the overlay's
 * first paint does not parse ~600 KB of JS it may never need. Until loaded, math shows
 * as its source and code as plain text; `loadEnhancers()` resolves once both are ready and
 * the owner re-renders (see StreamingMarkdown.reset).
 */
import type { HighlighterCore } from 'shiki/core';
import { resolveLang } from './langs';
import { normalizeFormula } from './normalize';

type Katex = typeof import('katex').default;

let katex: Katex | null = null;
let highlighter: HighlighterCore | null = null;
let loading: Promise<void> | null = null;
let loadGrammar: typeof import('./highlighter').loadGrammar | null = null;
const pending = new Map<string, Promise<void>>();
const listeners = new Set<() => void>();

/** Called whenever KaTeX or a grammar finishes loading, so owners can re-render. */
export function onEnhanced(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function enhancersReady(): boolean {
  return katex !== null && highlighter !== null;
}

export function loadEnhancers(): Promise<void> {
  loading ??= Promise.all([import('katex'), import('./highlighter'), import('katex/dist/katex.min.css')]).then(([k, h]) => {
    katex = k.default;
    highlighter = h.createHighlighter();
    loadGrammar = h.loadGrammar;
    listeners.forEach((cb) => cb());
  });
  return loading;
}

export function escapeHtml(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

const mathCache = new Map<string, string>();

export function renderMath(source: string, display: boolean): string {
  if (!katex) {
    return `<code class="math-pending">${escapeHtml(display ? `$$${source}$$` : `$${source}$`)}</code>`;
  }
  const key = (display ? 'D' : 'I') + source;
  const hit = mathCache.get(key);
  if (hit !== undefined) return hit;
  let html: string;
  try {
    html = katex.renderToString(normalizeFormula(source), {
      displayMode: display,
      throwOnError: false,
      trust: false,
      strict: 'ignore',
      maxSize: 40,
      maxExpand: 500,
      output: 'htmlAndMathml',
    });
  } catch {
    html = `<code>${escapeHtml(source)}</code>`;
  }
  if (mathCache.size > 256) mathCache.clear();
  mathCache.set(key, html);
  return html;
}

/** Load a grammar (idempotent). Resolves once highlight() can use it. */
export async function loadLanguage(lang: string): Promise<void> {
  await loadEnhancers();
  const name = resolveLang(lang);
  if (!name || !highlighter || !loadGrammar || highlighter.getLoadedLanguages().includes(name)) return;
  let p = pending.get(name);
  if (!p) {
    p = loadGrammar(highlighter, name)
      .then(() => listeners.forEach((cb) => cb()))
      .catch(() => {})
      .finally(() => pending.delete(name));
    pending.set(name, p);
  }
  await p;
}

/**
 * Highlighted <pre> HTML, or null when the highlighter / grammar is not loaded yet (a load is
 * started and listeners are notified when it lands) or the language is unsupported.
 */
export function highlight(code: string, lang: string): string | null {
  const name = resolveLang(lang);
  if (!name || !highlighter) return null;
  if (!highlighter.getLoadedLanguages().includes(name)) {
    void loadLanguage(name);
    return null;
  }
  try {
    return highlighter.codeToHtml(code, { lang: name, themes: { light: 'github-light', dark: 'github-dark' }, defaultColor: false });
  } catch {
    return null;
  }
}
