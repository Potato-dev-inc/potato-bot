// @vitest-environment jsdom
import { describe, it, expect } from 'vitest';
import { FakeServer, bot, chat, mountList, openChat, waitFor, LAN } from './harness';

const q = (m: any, sel: string) => m.root.querySelector(sel) as HTMLElement;
const qa = (m: any, sel: string) => Array.from(m.root.querySelectorAll(sel)) as HTMLElement[];

function server(over: (s: FakeServer) => void = () => {}) {
  const s = new FakeServer([LAN]);
  s.bots = [bot({ id: 'b1', name: 'Scout' })];
  s.chats.b1 = chat({ bot: s.bots[0], messages: [] });
  over(s);
  return s;
}

describe('phone chat header model chip', () => {
  it('shows the saved size, saves a picked size and lists the exact names under Advanced', async () => {
    const s = server();
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '[data-act="model"]'));
    expect(q(m, '[data-act="model"]').textContent).toBe('Medium');
    q(m, '[data-act="model"]').click();
    await waitFor(() => qa(m, '[data-size]').length === 3);
    expect(q(m, '[data-size="medium"]').getAttribute('aria-checked')).toBe('true');
    expect(qa(m, '[data-model]').map((e) => e.textContent)).toEqual(['Haiku', 'Sonnet', 'Opus', 'Odd One']);
    q(m, '[data-size="large"]').click();
    await waitFor(() => s.callsTo('/api/bots/b1/model', 'POST').length === 1);
    expect((s.callsTo('/api/bots/b1/model', 'POST')[0].body as any).model).toBe('opus');
    await waitFor(() => q(m, '[data-act="model"]').textContent === 'Large');
    // An exact model the size table does not know is "Other".
    q(m, '[data-model="odd-1"]').click();
    await waitFor(() => q(m, '[data-act="model"]').textContent === 'Other');
  });
  it('says plainly when the saved model is gone', async () => {
    const s = server((x) => { x.modelSaved = 'gone'; });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '[data-act="model"]'));
    q(m, '[data-act="model"]').click();
    await waitFor(() => (m.root.textContent || '').includes('is not offered any more'));
  });
  it('hides the chip when the PC has no models yet or is older', async () => {
    for (const set of [(x: FakeServer) => { x.modelAgent = null; }, (x: FakeServer) => { x.model404 = true; }]) {
      const s = server(set);
      const m = await mountList({ server: s });
      await openChat(m);
      await waitFor(() => s.callsTo('/api/bots/b1/model', 'GET').length === 1);
      expect(q(m, '[data-act="model"]')).toBeNull();
    }
  });
});
