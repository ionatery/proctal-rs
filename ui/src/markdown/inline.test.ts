import { mount, unmount } from 'svelte';
import { beforeAll, describe, expect, it } from 'vitest';
import { loadEnhancers } from './enhance';
import InlineMath from './InlineMath.svelte';
import { renderInline } from './inline';

beforeAll(async () => {
  await loadEnhancers();
});

describe('renderInline (captions and questions)', () => {
  it('renders spoken-maths LaTeX as KaTeX', () => {
    const html = renderInline('Solve $x^2 + 1 = 5$ for x');
    expect(html).toContain('class="katex"');
    expect(html).toContain('Solve ');
    expect(html).not.toContain('$x^2');
  });

  it('escapes everything else and never produces block elements', () => {
    const html = renderInline('# Heading <b>bold</b> *em* - item $a$');
    expect(html).not.toMatch(/<(h1|ul|li|b|em|p)\b/);
    expect(html).toContain('&lt;b&gt;bold&lt;/b&gt;');
    expect(html).toContain('# Heading');
  });

  it('leaves prices and lone dollars alone', () => {
    expect(renderInline('It costs $5 and $6 today')).toBe('It costs $5 and $6 today');
    expect(renderInline('a $ b $ c')).toBe('a $ b $ c');
    expect(renderInline('no maths here')).toBe('no maths here');
  });

  it('renders inside the InlineMath component', () => {
    const target = document.createElement('div');
    document.body.append(target);
    const app = mount(InlineMath, { target, props: { text: 'what is $\\frac{x}{2}$?' } });
    expect(target.querySelector('.inline-math .katex')).not.toBeNull();
    expect(target.textContent).toContain('what is');
    unmount(app);
  });
});
