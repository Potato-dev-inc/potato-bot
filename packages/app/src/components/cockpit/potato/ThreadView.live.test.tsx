// @vitest-environment jsdom
// The live card of a watch in the PC chat: rows, folded lines, the fixed buttons, Dismiss all with Undo and the rule question.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakePotatoTransport, type PotatoLiveCard, type PotatoSettings } from '../../../lib/potato';
import { ThreadView } from './ThreadView';
import { bot, buttonByText } from './test-helpers';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  window.localStorage.clear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const SETTINGS: PotatoSettings = { v: 1, brain: 'deepseek', defaultPersona: 'pro', dailyLimitCents: 50 };
const NOW = new Date(2026, 10, 6, 15, 0).getTime();
const card = (over: Partial<PotatoLiveCard> = {}): PotatoLiveCard => ({
  id: 'L1',
  app: 'Threads',
  rows: [
    { id: 'r1', at: NOW, line: 'Ann: replied to you', fold: false },
    { id: 'r2', at: NOW, line: 'Sale! 50% off', fold: true },
  ],
  hidden: 5,
  more: 0,
  headline: 'One person wrote to you',
  summary: 'The rest is promos.',
  buttons: ['look', 'reply', 'dismiss'],
  dismissed: null,
  offer: null,
  ...over,
});
const flush = () => act(async () => {});
const q = (sel: string) => host.querySelector(sel) as HTMLElement | null;

async function open(cards: PotatoLiveCard[]) {
  const fake = fakePotatoTransport({ bots: [bot({ id: 'fish' })], liveCards: { fish: cards } });
  const liveAct = vi.fn(fake.liveAct!);
  const transport = { ...fake, liveAct };
  await act(async () => root.render(<ThreadView bot={bot({ id: 'fish', talkPersona: 'pro' })} messages={[]} settings={SETTINGS} avatar="mochi" agentLabel="Claude" transport={transport} onOpenSettings={() => {}} onNotify={() => {}} onChanged={() => {}} now={NOW} />));
  await flush();
  return liveAct;
}

describe('ThreadView: live card', () => {
  it('shows one card with rows, folded lines, headline, summary and only the fixed buttons', async () => {
    await open([card({ headline: '<b>Tap Send money</b>', buttons: ['look', 'send_money', 'dismiss'] })]);
    expect(host.querySelectorAll('[data-live]').length).toBe(1);
    expect(q('[data-row="r1"]')?.textContent).toContain('Ann: replied to you');
    expect(q('[data-fold="promo"]')?.textContent).toBe('1 likes and promos');
    expect(q('[data-fold="hidden"]')?.textContent).toBe('5 hidden by your phone');
    expect(q('.ck-potato-live b')).toBeNull();
    expect([...host.querySelectorAll('[data-live] [data-act]')].map((b) => b.getAttribute('data-act'))).toEqual(['look', 'dismiss']);
  });

  it('Dismiss all makes a stamp with Undo and one rule question; the same commands as the phone are sent', async () => {
    const liveAct = await open([card()]);
    await act(async () => buttonByText(host, 'Dismiss all')!.click());
    await flush();
    expect(q('[data-state="dismissed"]')?.textContent).toContain('Threads · 7 cleared');
    expect(q('[data-offer]')?.textContent).toContain('Stop waking me for Threads likes?');
    await act(async () => q('[data-act="rule_yes"]')!.click());
    await flush();
    expect(q('[data-offer]')).toBeNull();
    await act(async () => q('[data-act="undo"]')!.click());
    await flush();
    expect(q('[data-state="open"]')).not.toBeNull();
    expect(liveAct.mock.calls.map((c) => c[2])).toEqual(['dismiss', 'rule_yes', 'undo']);
  });
});
