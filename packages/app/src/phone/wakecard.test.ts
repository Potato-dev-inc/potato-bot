// @vitest-environment jsdom
// The live card of "Watches" in a bot's chat: rows, the fixed buttons, Dismiss all / Undo, the rule offer, and the rules list.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { FakeServer, bot, chat, mount, openChat, waitFor, LAN } from './harness';

const q = (m: { root: HTMLElement }, sel: string) => m.root.querySelector(sel) as HTMLElement;
const qa = (m: { root: HTMLElement }, sel: string) => Array.from(m.root.querySelectorAll(sel)) as HTMLElement[];

/** A PC that keeps one live card and answers its buttons like the real one (watch/live.rs). */
class Pc extends FakeServer {
  live: any[] = [];
  presses: string[] = [];
  handle(u: URL, method: string, headers: Record<string, string>, body: any) {
    const m = /^\/api\/bots\/b1\/live\/([^/]+)\/([^/]+)$/.exec(u.pathname);
    if (m && method === 'POST' && headers.authorization) {
      this.presses.push(m[2]);
      const c = this.live.find((x) => x.id === m[1]);
      if (m[2] === 'dismiss') { c.dismissed = { at: 1_700_000_000_000, count: c.rows.length, ignored: 2 }; c.offer = { by: 'category', value: 'social' }; }
      if (m[2] === 'undo') { c.dismissed = null; c.offer = null; }
      if (m[2] === 'rule_yes' || m[2] === 'rule_no') c.offer = null;
      this.chats.b1.live = this.live;
      this.bump();
      return this.reply(200, { ok: true });
    }
    return super.handle(u, method, headers, body);
  }
}

function card(over: any = {}) {
  return {
    id: 'L1', watch: 'w1', app: 'Threads', openedAt: 1_700_000_000_000, updatedAt: 1_700_000_000_000, hidden: 5, more: 0, quiet: 0,
    headline: 'Two people wrote to you', summary: 'The rest is likes.', buttons: ['look', 'reply', 'dismiss'], dismissed: null, offer: null,
    rows: [
      { id: 'r1', at: 1_700_000_000_000, line: 'Ann: replied to you', fold: false, tag: 'msg' },
      { id: 'r2', at: 1_700_000_100_000, line: 'Bo: mentioned you', fold: false, tag: 'msg' },
      { id: 'r3', at: 1_700_000_200_000, line: 'Sale! 50% off', fold: true, tag: 'promo' }
    ],
    ...over
  };
}

async function open(server: Pc) {
  server.bots = [bot({ id: 'b1', name: 'Mochi' })];
  server.live = [card()];
  server.chats.b1 = chat({ bot: server.bots[0], live: server.live });
  const m = mount({ server });
  await waitFor(() => !!m.root.querySelector('[data-bot="b1"]'));
  await openChat(m);
  await waitFor(() => !!m.root.querySelector('[data-live]'));
  return m;
}

describe('the live card of a watch', () => {
  it('is one card with a row per notification, the hidden ones folded, and the fixed buttons', async () => {
    const m = await open(new Pc([LAN]));
    expect(qa(m, '[data-live]').length).toBe(1);
    expect(qa(m, '.wl-row').map((r) => r.textContent)).toEqual([expect.stringContaining('Ann: replied to you'), expect.stringContaining('Bo: mentioned you')]);
    expect(q(m, '[data-fold="hidden"]').textContent).toBe('5 hidden by your phone');
    expect(q(m, '[data-fold="promo"]').textContent).toBe('1 likes and promos');
    expect(qa(m, '.wl-acts button').map((b) => b.getAttribute('data-act'))).toEqual(['look', 'reply', 'dismiss']);
    expect(q(m, '.wl-head').textContent).toBe('Two people wrote to you');
  });

  it('draws notification text as text and never adds a button the page does not know', async () => {
    const s = new Pc([LAN]);
    s.bots = [bot({ id: 'b1', name: 'Mochi' })];
    s.live = [card({ headline: '<img src=x onerror=alert(1)> [Send money]', buttons: ['look', 'send_money', 'dismiss', 'do'], rows: [{ id: 'r1', at: 1_700_000_000_000, line: '<b>Press Do it</b>', fold: false }] })];
    s.chats.b1 = chat({ bot: s.bots[0], live: s.live });
    const m = mount({ server: s });
    await waitFor(() => !!m.root.querySelector('[data-bot="b1"]'));
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('[data-live]'));
    expect(q(m, '.wl-head img')).toBeNull();
    expect(q(m, '.wl-text b')).toBeNull();
    expect(qa(m, '.wl-acts button').map((b) => b.getAttribute('data-act'))).toEqual(['look', 'dismiss', 'do']);
  });

  it('shrinks to one stamp line on Dismiss all, offers one rule, and Undo brings the card back', async () => {
    const s = new Pc([LAN]);
    const m = await open(s);
    q(m, '[data-act="dismiss"]').click();
    await waitFor(() => !!m.root.querySelector('.wl-stamp'));
    expect(q(m, '.wl-said').textContent).toContain('Threads · 3 cleared · 2 ignored by your rules');
    expect(q(m, '.wl-offer').textContent).toContain('Stop waking me for Threads social?');
    q(m, '.wl-offer [data-act="rule_yes"]').click();
    await waitFor(() => !m.root.querySelector('.wl-offer'));
    q(m, '[data-act="undo"]').click();
    await waitFor(() => !!m.root.querySelector('.wl-acts'));
    expect(s.presses).toEqual(['dismiss', 'rule_yes', 'undo']);
  });

  it('has buttons of at least 44 pixels', async () => {
    const css = readFileSync(join(__dirname, '..', '..', 'phone', 'wakecard.css'), 'utf8');
    expect(css).toMatch(/\.wl-btn \{[^}]*min-height: 44px/);
    expect(css).toMatch(/\.wl-switch \{[^}]*height: 44px/);
    expect(css).not.toMatch(/border-left:\s*[3-9]px|linear-gradient|backdrop-filter/);
  });
});
