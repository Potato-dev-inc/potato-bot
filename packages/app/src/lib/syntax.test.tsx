// @vitest-environment jsdom
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { highlight, HIGHLIGHT_MAX } from './syntax';

const html = (s: string) => renderToStaticMarkup(<code>{highlight(s)}</code>);

describe('highlight', () => {
  it('marks comments, strings, numbers, keywords, calls and types, and keeps the text', () => {
    const src = 'const x = foo("a", 42); // note\nclass Dog {}';
    const out = html(src);
    for (const k of ['comment', 'string', 'number', 'keyword', 'fn', 'type']) expect(out).toContain(`ck-syn-${k}`);
    expect(out.replace(/<[^>]+>/g, '').replace(/&quot;/g, '"')).toBe(src);
  });
  it('leaves a very long block plain', () => {
    const big = 'const a = 1;\n'.repeat(HIGHLIGHT_MAX);
    expect(highlight(big)).toBe(big);
  });
});
