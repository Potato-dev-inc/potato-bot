// Bare web addresses become links, and a picture is shown as a link named by its alt text.
import { describe, expect, it } from 'vitest';
import { parseChatMarkdown, type Inline } from './chatMarkdown';

const inlines = (md: string): Inline[] => {
  const block = parseChatMarkdown(md)[0];
  return block && block.kind === 'paragraph' ? block.children : [];
};

describe('bare addresses', () => {
  it('links a bare address and leaves the sentence\'s full stop out of it', () => {
    expect(inlines('See https://example.com/a_b_c. Next')).toEqual([
      { kind: 'text', text: 'See ' },
      { kind: 'link', url: 'https://example.com/a_b_c', children: [{ kind: 'text', text: 'https://example.com/a_b_c' }] },
      { kind: 'text', text: '. Next' },
    ]);
  });

  it('does not link inside a word or inside a link\'s own text, and leaves a [text](url) link alone', () => {
    expect(inlines('xhttps://a.com')).toEqual([{ kind: 'text', text: 'xhttps://a.com' }]);
    const out = inlines('[https://a.com/x](https://a.com/y)');
    expect(out).toHaveLength(1);
    expect(out[0]).toMatchObject({ kind: 'link', url: 'https://a.com/y', children: [{ kind: 'text', text: 'https://a.com/x' }] });
  });
});

describe('pictures', () => {
  it('shows ![alt](url) as a link named by the alt text, with no stray "!"', () => {
    expect(inlines('Look: ![chart](https://example.com/c.png)')).toEqual([
      { kind: 'text', text: 'Look: ' },
      { kind: 'link', url: 'https://example.com/c.png', children: [{ kind: 'text', text: 'chart' }] },
    ]);
  });
});
