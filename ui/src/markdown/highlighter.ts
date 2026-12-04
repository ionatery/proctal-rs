import { createHighlighterCoreSync, type HighlighterCore, type LanguageRegistration } from 'shiki/core';
import { createJavaScriptRegexEngine } from 'shiki/engine/javascript';
import githubLight from '@shikijs/themes/github-light';
import githubDark from '@shikijs/themes/github-dark';


/**
 * Only these grammars ship (PLAN section 2), and each is its own chunk loaded on first use:
 * cpp alone (with its embedded grammars) is ~1 MB, so a Python-only session never pays for it.
 */
const LOADERS: Record<string, () => Promise<{ default: LanguageRegistration[] }>> = {
  python: () => import('@shikijs/langs/python'),
  javascript: () => import('@shikijs/langs/javascript'),
  typescript: () => import('@shikijs/langs/typescript'),
  java: () => import('@shikijs/langs/java'),
  cpp: () => import('@shikijs/langs/cpp'),
  c: () => import('@shikijs/langs/c'),
  go: () => import('@shikijs/langs/go'),
  sql: () => import('@shikijs/langs/sql'),
  bash: () => import('@shikijs/langs/bash'),
  json: () => import('@shikijs/langs/json'),
};

export function createHighlighter(): HighlighterCore {
  return createHighlighterCoreSync({
    themes: [githubLight, githubDark],
    langs: [],
    engine: createJavaScriptRegexEngine({ forgiving: true }),
  });
}

export async function loadGrammar(hl: HighlighterCore, name: string): Promise<void> {
  const mod = await LOADERS[name]!();
  await hl.loadLanguage(...mod.default);
}
