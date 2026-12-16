// @vitest-environment jsdom
// The Today desk above the phone's chat list: topic cards, the "need you" count, tap to open, the close note, and the old home when off.
import { describe, it, expect } from 'vitest';
import { FakeServer, bot, chat, mount, waitFor, LAN } from './harness';

const q = (m: { root: HTMLElement }, sel: string) => m.root.querySelector(sel) as HTMLElement;
const qa = (m: { root: HTMLElement }, sel: string) => Array.from(m.root.querySelectorAll(sel)) as HTMLElement[];

function pc(on = true) {
  const s = new FakeServer([LAN]);
  s.bots = [bot({ id: 'b1', name: 'Mochi', state: 'needs_you' }), bot({ id: 'b2', name: 'Miso' })];
  s.chats.b1 = chat({ bot: s.bots[0] });
  s.me = { ...s.me, today: on };
  s.today = {
    day: '2026-12-12',
    topics: [
      { bot: 'b1', name: 'Mochi', area: 'Shop', line: '3 orders came in', need: 3, live: 1, quiet: false, at: 2 },
      { bot: 'b2', name: 'Miso', area: 'Money', line: null, need: 0, live: 0, quiet: true, at: 1 }
    ],
    done: [{ bot: 'b2', name: 'Miso', text: 'Sorted the receipts', at: 1 }],
    close: { day: '2026-12-11', lines: [{ k: 'looked', a: { name: 'Mochi', n: 12, app: 'Shopee Seller', asked: 3, dropped: 9, worked: 0 } }, { k: 'wait1', a: {} }], summary: null }
  };
  return s;
}

describe('the Today desk', () => {
  it('shows two topic cards above the list with the need count, a done row and the close note', async () => {
    const m = mount({ server: pc() });
    await waitFor(() => !!m.root.querySelector('[data-today]'));
    expect(qa(m, '.today-card').map((c) => c.textContent)).toEqual([expect.stringContaining('Shop · Mochi'), expect.stringContaining('Miso')]);
    expect(q(m, '.today-need').textContent).toBe('3 need you');
    expect(q(m, '[data-topic="b2"]').getAttribute('data-quiet')).toBe('1');
    expect(q(m, '.today-stamp').textContent).toBe('Done');
    expect(q(m, '.today-close summary').textContent).toBe("Yesterday's close");
    expect(qa(m, '.today-close li').map((l) => l.textContent)).toEqual(['Mochi looked at 12 Shopee Seller notifications: asked you 3, dropped 9.', '1 thing still needs you.']);
    // Today sits above the chat list, and the big tiles are gone.
    const scroll = q(m, '.scroll');
    expect(scroll.querySelector('.today')!.compareDocumentPosition(scroll.querySelector('ul.rows')!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(m.root.querySelector('.tiles')).toBeNull();
  });

  it('opens that helper’s chat when a card is tapped', async () => {
    const m = mount({ server: pc() });
    await waitFor(() => !!m.root.querySelector('[data-topic="b1"]'));
    q(m, '[data-topic="b1"]').click();
    await waitFor(() => !!m.root.querySelector('.screen.chat'));
    expect(m.root.querySelector('[data-today]')).toBeNull();
  });

  it('is the old home when the PC has Today off', async () => {
    const m = mount({ server: pc(false) });
    await waitFor(() => !!m.root.querySelector('[data-bot="b1"]'));
    expect(m.root.querySelector('[data-today]')).toBeNull();
    expect(m.root.querySelector('.tiles')).not.toBeNull();
  });
});
