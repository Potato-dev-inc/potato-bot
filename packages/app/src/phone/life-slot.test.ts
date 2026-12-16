// @vitest-environment jsdom
import { describe, it, expect } from 'vitest';
import { FakeServer, bot, chat, mountList, LAN } from './harness';

describe('life-base: the Life tab slot on the phone page', () => {
  it('shows the Life tab when the PC says life and watch are on', async () => {
    const s = new FakeServer([LAN]);
    s.me.life = true;
    s.me.watch = true;
    s.bots = [bot({ id: 'b1', name: 'Scout', computer: true })];
    s.chats.b1 = chat({ bot: s.bots[0] });
    const m = await mountList({ server: s });
    expect(m.root.querySelector('[data-tab="life"]')).not.toBeNull();
    expect(m.root.querySelector('.float-bar')).not.toBeNull();
  });
});
