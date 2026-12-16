import { describe, expect, it } from 'vitest';
import type { PotatoMessage } from '../../../lib/potato';
import { unansweredAsk } from './ThreadView';

const m = (kind: 'you' | 'bot', text: string): PotatoMessage => ({ id: text, at: 1, from: { kind }, kind: 'text', text });

describe('unansweredAsk', () => {
  it('gives the last words only while the bot has said nothing after them', () => {
    expect(unansweredAsk([m('bot', 'hi'), m('you', 'do it')])).toBe('do it');
    expect(unansweredAsk([m('you', 'do it'), m('bot', 'working')])).toBeNull();
    expect(unansweredAsk([])).toBeNull();
  });
});
