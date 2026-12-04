import { beforeAll, describe, expect, it } from 'vitest';
import { loadEnhancers, loadLanguage } from './enhance';
import { remend } from './remend';
import { renderMarkdown } from './render';
import { splitBlocks } from './split';
import { StreamingMarkdown } from './stream';
import { validateLink } from './links';

beforeAll(async () => {
  await loadEnhancers();
  await loadLanguage('python');
});

describe('splitBlocks', () => {
  it('keeps an unterminated fence in the tail', () => {
    const r = splitBlocks('Intro\n\n```python\nprint(1)\n');
    expect(r.closed).toEqual(['Intro\n\n']);
    expect(r.tail).toBe('```python\nprint(1)\n');
  });

  it('closes a fence once its closing line arrives', () => {
    const r = splitBlocks('```js\nx\n```\n');
    expect(r.closed).toEqual(['```js\nx\n```\n']);
    expect(r.tail).toBe('');
  });

  it('blank lines inside a fence do not split it', () => {
    const r = splitBlocks('```\na\n\nb\n```\nafter\n');
    expect(r.closed).toHaveLength(1);
    expect(r.tail).toBe('after\n');
  });

  it('keeps an open $$ block in the tail', () => {
    const r = splitBlocks('Text\n\n$$\nx = 1\n\ny = 2\n');
    expect(r.closed).toEqual(['Text\n\n']);
    expect(r.tail.startsWith('$$')).toBe(true);
  });

  it('list items separated by blank lines stay one block (list continuation)', () => {
    const r = splitBlocks('- one\n\n- two\n\n  more of two\n\nPara\n');
    expect(r.closed).toEqual(['- one\n\n- two\n\n  more of two\n\n']);
    expect(r.tail).toBe('Para\n');
  });

  it('a setext underline directly after a paragraph keeps them together', () => {
    const r = splitBlocks('Title\n---\nbody\n');
    expect(r.closed).toEqual([]);
    expect(r.tail).toBe('Title\n---\nbody\n');
  });

  it('does not inspect a partial last line', () => {
    const r = splitBlocks('Para\n\n1');
    expect(r.closed).toEqual([]);
  });
});

describe('remend', () => {
  it('closes an unterminated fence and renders it as code', () => {
    const html = renderMarkdown(remend('```python\nprint(1)\nprint('));
    expect(html).toContain('code-block');
    expect(html.match(/class="line"/g)).toHaveLength(2);
    expect(html).not.toContain('```');
  });

  it('drops a partial closing fence from the code', () => {
    expect(remend('```py\nx = 1\n``')).toBe('```py\nx = 1\n```');
  });

  it('closes an open $$ block', () => {
    const html = renderMarkdown(remend('$$\n\\frac{a}{b}'));
    expect(html).toContain('math-block');
    expect(html).toContain('katex');
  });

  it('renders a table that is cut mid-row', () => {
    const html = renderMarkdown(remend('| a | b |\n|---|---|\n| 1 | 2 |\n| 3'));
    expect(html).toContain('<table>');
    expect(html.match(/<tr>/g)).toHaveLength(3);
  });

  it('completes a half-typed delimiter row', () => {
    const html = renderMarkdown(remend('| a | b |\n|--'));
    expect(html).toContain('<table>');
  });

  it('closes dangling bold and inline code', () => {
    expect(renderMarkdown(remend('some **bold'))).toContain('<strong>bold</strong>');
    expect(renderMarkdown(remend('use `foo'))).toContain('<code>foo</code>');
  });
});

describe('StreamingMarkdown', () => {
  const doc = [
    '# Title\n\n',
    'First paragraph.\n\n',
    '- a\n- b\n\n',
    '```python\nprint("hi")\n```\n',
    'Last para with $x^2$ inline.\n\n',
    '$$\nE = mc^2\n$$\n',
    'The end',
  ].join('');

  it('never re-renders a block after it froze, streaming char by char', () => {
    let calls: string[] = [];
    let longest = 0;
    const sm = new StreamingMarkdown((src) => {
      calls.push(src);
      longest = Math.max(longest, src.length);
      return renderMarkdown(src);
    });
    const frozen = new Set<string>();
    let frozenCount = 0;
    for (let i = 1; i <= doc.length; i++) {
      calls = [];
      const view = sm.update(doc.slice(0, i));
      for (const src of calls) expect(frozen.has(src)).toBe(false);
      const { closed } = splitBlocks(doc.slice(0, i));
      closed.forEach((c) => frozen.add(c));
      frozenCount = view.frozen.length;
    }
    expect(frozenCount).toBe(splitBlocks(doc).closed.length);
    // Work per update is bounded by the open tail, never the whole answer.
    expect(longest).toBeLessThan(doc.length / 2);
  });

  it('frozen html entries keep identity across updates', () => {
    const sm = new StreamingMarkdown();
    const a = sm.update('# A\n\nB\n\nC');
    const frozen0 = a.frozen[0];
    const b = sm.update('# A\n\nB\n\nC more\n\nD');
    expect(b.frozen[0]).toBe(frozen0);
    expect(b.frozen.length).toBeGreaterThan(a.frozen.length);
  });

  it('re-renders only the tail when the tail changes, never when nothing changed', () => {
    const sm = new StreamingMarkdown();
    sm.update('One\n\nTwo');
    const n = sm.renderCount;
    sm.update('One\n\nTwo');
    expect(sm.renderCount).toBe(n);
    sm.update('One\n\nTwo three');
    expect(sm.renderCount).toBe(n + 1);
  });

  it('setext heading retro-changes the tail only', () => {
    const sm = new StreamingMarkdown();
    expect(sm.update('Intro\n\nTitle\n').tail).toContain('<p>Title</p>');
    const v = sm.update('Intro\n\nTitle\n---\n');
    expect(v.tail).toContain('<h2>Title</h2>');
  });

  it('rebuilds when the text is replaced rather than appended', () => {
    const sm = new StreamingMarkdown();
    sm.update('# A\n\nB\n\nC');
    const v = sm.update('# X\n\nY\n\nZ');
    expect(v.frozen[0]).toContain('X');
  });
});

describe('safety', () => {
  it('turns links into buttons without href', () => {
    const html = renderMarkdown('[docs](https://example.com/a?b=1&c=2) and <https://example.org>');
    expect(html).toContain('<button type="button" class="md-link" data-url="https://example.com/a?b=1&amp;c=2"');
    expect(html).not.toMatch(/<a[\s>]/);
    expect(html).not.toContain('href=');
  });

  it('rejects javascript: and other schemes', () => {
    for (const url of ['javascript:alert(1)', 'JaVaScRiPt:alert(1)', 'data:text/html,x', 'file:///etc/passwd', 'http://example.com', 'vbscript:x']) {
      const html = renderMarkdown(`[x](${url})`);
      expect(html).not.toContain('md-link"');
      expect(html).not.toContain('href');
    }
    expect(validateLink('https://user:pw@example.com')).toBe(false);
    expect(validateLink('mailto:a@b.co')).toBe(true);
  });

  it('escapes raw HTML and does not load images', () => {
    const html = renderMarkdown('<img src=x onerror=alert(1)> ![cat](https://example.com/c.png)');
    expect(html).not.toContain('<img');
    expect(html).toContain('&lt;img');
    expect(html).toContain('[image: cat]');
  });

  it('highlights supported languages and falls back for others', () => {
    expect(renderMarkdown('```python\ndef f(): pass\n```')).toContain('shiki');
    expect(renderMarkdown('```brainfuck\n+++\n```')).toContain('<pre><code>');
  });

  it('converts \\( \\) and \\[ \\] math outside code', () => {
    const html = renderMarkdown('Inline \\(a+b\\) and\n\n\\[x^2\\]\n\n`\\(keep\\)`');
    expect(html.match(/class="katex"/g)?.length).toBeGreaterThanOrEqual(2);
    expect(html).toContain('\\(keep\\)');
  });

  it('does not treat prices as math', () => {
    const html = renderMarkdown('It costs $5 and $6 total.');
    expect(html).not.toContain('katex');
  });
});
