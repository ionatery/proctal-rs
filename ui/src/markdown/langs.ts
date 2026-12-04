/** Grammar names and aliases we ship (PLAN section 2). Tiny on purpose: no shiki import. */
export const GRAMMARS = ['python', 'javascript', 'typescript', 'java', 'cpp', 'c', 'go', 'sql', 'bash', 'json'] as const;

const ALIASES: Record<string, string> = {
  py: 'python', python3: 'python',
  js: 'javascript', jsx: 'javascript', mjs: 'javascript', node: 'javascript',
  ts: 'typescript', tsx: 'typescript',
  'c++': 'cpp', cc: 'cpp', cxx: 'cpp', hpp: 'cpp', h: 'c',
  golang: 'go',
  sh: 'bash', shell: 'bash', zsh: 'bash', console: 'bash',
  jsonc: 'json',
};

/** Canonical grammar name for a fence info string, or null when we do not ship that grammar. */
export function resolveLang(lang: string): string | null {
  const id = lang.toLowerCase();
  const name = ALIASES[id] ?? id;
  return (GRAMMARS as readonly string[]).includes(name) ? name : null;
}
