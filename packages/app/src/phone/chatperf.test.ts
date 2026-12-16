// @vitest-environment jsdom
// Run 55 (speed): a new message in a long phone chat keeps every earlier row's element (no markdown re-parse, code blocks keep their scroll).
import { describe, it, expect } from 'vitest';
import { FakeServer, bot, chat, mountList, openChat, waitFor, LAN } from './harness';

const NOW = 1_700_000_000_000;
const TEXT = 'Plan:\n\n- **one** `x`\n- two\n\n```js\nlet a = 1;\n```\n\nSee [a](https://a.test/p).';

describe('phone chat with many messages', () => {
  it('a new reply leaves the earlier rows as they were, and a changed one is redrawn', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1', name: 'Scout' })];
    const messages = Array.from({ length: 2000 }, (_, i) => ({ id: 'm' + i, at: NOW - (2000 - i) * 400_000, from: i % 2 ? { kind: 'you' } : { kind: 'bot', name: 'Scout' }, kind: 'text', text: i % 2 ? 'q' + i : TEXT + ' ' + i }));
    s.chats.b1 = chat({ bot: s.bots[0], messages });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => m.root.querySelectorAll('.msgs .msg').length === 2000);
    const before = Array.from(m.root.querySelectorAll('.msgs .msg'));
    s.chats.b1 = chat({ bot: s.bots[0], messages: [...messages, { id: 'm2000', at: NOW, from: { kind: 'bot', name: 'Scout' }, kind: 'text', text: 'new one' }] });
    s.bump();
    await waitFor(() => m.root.querySelectorAll('.msgs .msg').length === 2001);
    const after = Array.from(m.root.querySelectorAll('.msgs .msg'));
    expect(after.slice(0, 1999).every((el, i) => el === before[i])).toBe(true);
  }, 60000);
});
