// @vitest-environment jsdom
// Phone flows from run 27: card answers keep their look, error bubble, group send, notification tap.
import { describe, it, expect } from 'vitest';
import { FakeServer, bot, chat, mountList, openChat, waitFor, sleep } from './harness';

const q = (m: { root: HTMLElement }, sel: string) => m.root.querySelector(sel) as HTMLElement;
const qa = (m: { root: HTMLElement }, sel: string) => Array.from(m.root.querySelectorAll(sel)) as HTMLElement[];
const NOW = 1_700_000_000_000;
const card = (id: string, over: any = {}) => ({ id, kind: 'question', action: 'Which area?', why: '', choices: ['Ximending', 'Daan'], state: 'open', keepGoing: null, connector: null, login: null, mcpAdd: null, ...over });

function one(over: any = {}) {
  const s = new FakeServer();
  s.bots = [bot({ id: 'b1', name: 'Scout' })];
  s.chats = { b1: chat({ bot: s.bots[0], ...over }) };
  return s;
}

describe('cards', () => {
  it('an answered card turns into a quiet line with the time, and stays', async () => {
    const s = one({ cards: [card('c1'), card('c2', { kind: 'approval', action: 'Run: npm install', choices: [] })] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => qa(m, '.card').length === 2);
    qa(m, '.card[data-card="c2"] button').find((b) => b.textContent === 'Deny')!.click();
    await waitFor(() => qa(m, '.card-done').length === 1);
    expect(q(m, '.card-done').textContent).toMatch(/^Denied\./);
    expect(q(m, '.card-done .when').textContent).toMatch(/\d/);
    await sleep(50);
    expect(qa(m, '.card').length).toBe(1);
    expect(qa(m, '.card-done').length).toBe(1); // still there after the refresh
  });
  it('an answered line from another day shows the date too', async () => {
    const s = one({ cards: [card('c1', { kind: 'approval', action: 'Run: ls', choices: [] })] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => qa(m, '.card').length === 1);
    qa(m, '.card button').find((b) => b.textContent === 'Deny')!.click();
    await waitFor(() => qa(m, '.card-done').length === 1);
    expect(q(m, '.card-done .when').textContent).not.toMatch(/Nov|Dec/);
    q(m, '.card-done').dataset.at = String(NOW - 3 * 86400000);
    s.bump();
    await waitFor(() => /Nov/.test(q(m, '.card-done .when').textContent || ''));
  });
  it('a streaming reply gets a Stop button that stops it and keeps the box usable', async () => {
    const s = one({ typing: true });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !(q(m, '[data-act="stop-reply"]') as HTMLElement).hidden);
    expect((q(m, '.composer .send:not(.stop)') as HTMLElement).hidden).toBe(true);
    const ta = q(m, '.composer textarea') as HTMLTextAreaElement;
    ta.value = 'wait'; ta.dispatchEvent(new Event('input'));
    expect((q(m, '[data-act="stop-reply"]') as HTMLElement).hidden).toBe(true); // words in the box: Send comes back
    ta.value = ''; ta.dispatchEvent(new Event('input'));
    q(m, '[data-act="stop-reply"]').click();
    await waitFor(() => s.callsTo('/api/bots/b1/stop', 'POST').length === 1);
    s.chats.b1.typing = false; s.bump();
    await waitFor(() => (q(m, '[data-act="stop-reply"]') as HTMLElement).hidden);
  });
  it('a phone without control gets no Stop button', async () => {
    const s = one({ typing: true });
    s.me.caps = ['watch', 'answer', 'type'];
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !(q(m, '.typing') as HTMLElement).hidden);
    expect((q(m, '[data-act="stop-reply"]') as HTMLElement).hidden).toBe(true);
  });
  it('a choice card says which choice was made', async () => {
    const s = one({ cards: [card('c1')] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => qa(m, '.card').length === 1);
    qa(m, '.card button').find((b) => b.textContent === 'Daan')!.click();
    await waitFor(() => qa(m, '.card-done').length === 1);
    expect(q(m, '.card-done').textContent).toContain('You chose: Daan.');
  });
  it('says "1 thing needs you" for one card', async () => {
    const s = one({ cards: [card('c1')] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => qa(m, '.card').length === 1);
    expect(q(m, '.needs-pill').textContent).toBe('1 thing needs you');
  });
});

describe('error bubble', () => {
  it('shows what went wrong with Try again, which sends the last thing you wrote again', async () => {
    const s = one({
      bot: bot({ id: 'b1', name: 'Scout', state: 'problem', stateText: 'Had an error' }),
      messages: [{ id: 'm1', at: NOW - 1000, from: { kind: 'you' }, kind: 'text', text: 'Check the invoices' }]
    });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '.card-problem'));
    expect(q(m, '.card-problem').textContent).toContain('That did not work.');
    (q(m, '.card-problem [data-act="retry"]')).click();
    // The PC decides what is sent (the same line, or "continue" when steps may have run): the phone sends no text.
    await waitFor(() => s.callsTo('/api/bots/b1/retry', 'POST').length === 1);
    expect(s.callsTo('/api/bots/b1/send', 'POST')).toEqual([]);
  });
  it('a stopped job offers Continue; a missing key has no button', async () => {
    const s = one({ bot: bot({ id: 'b1', name: 'Scout', state: 'problem', stateText: 'Stopped' }) });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '.card-problem'));
    expect(q(m, '[data-act="retry"]').textContent).toBe('Continue');
    const s2 = one({ bot: bot({ id: 'b1', name: 'Scout', state: 'problem', stateText: 'Needs a key' }) });
    const m2 = await mountList({ server: s2 });
    await openChat(m2);
    await sleep(50);
    expect(q(m2, '.card-problem')).toBeNull();
  });
  it('a line you stopped is not an error: quiet Try again', async () => {
    const s = one({ bot: bot({ id: 'b1', name: 'Scout', state: 'idle', stateText: 'You stopped this' }) });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '.card-problem'));
    expect(q(m, '.card-problem').textContent).toContain('You stopped this.');
    expect(q(m, '.card-problem [data-act="retry"]').textContent).toBe('Try again');
    expect(q(m, '.card-problem [data-act="retry"]').className).toBe('btn');
  });
  it('the bot state words follow the phone language', async () => {
    const s = one({ bot: bot({ id: 'b1', name: 'Scout', state: 'problem', stateText: 'Had an error' }) });
    const m = await mountList({ server: s, lang: 'zh-TW' });
    await openChat(m);
    await waitFor(() => !!q(m, '.bar-title .sub'));
    expect(q(m, '.bar-title .sub').textContent).toBe('發生錯誤');
  });
});

describe('group chat', () => {
  function room() {
    const s = one();
    s.me.groups = true;
    s.rooms = [{ id: 'r1', name: 'Team', bots: ['Scout'], lastMs: NOW, unread: 0, typing: [] }];
    s.roomData.r1 = { room: { id: 'r1', name: 'Team', bots: ['Scout'] }, lines: [{ id: 'l1', from: { kind: 'bot', id: 'b1', name: 'Scout' }, text: 'On it', at: NOW }], work: [{ bot: 'Scout', run: { steps: [{ id: 's1', tool: 'search', status: 'running' }], endedMs: null } }], typing: [] };
    return s;
  }
  it('your line shows at once while it is sent, with the Sending label', async () => {
    const s = room();
    const m = await mountList({ server: s });
    q(m, '[data-room="r1"]').click();
    await waitFor(() => qa(m, '.msg').length === 1);
    const ta = q(m, '.composer textarea') as HTMLTextAreaElement;
    ta.value = 'And the totals'; ta.dispatchEvent(new Event('input'));
    (q(m, '.composer .send') as HTMLButtonElement).click();
    await waitFor(() => qa(m, '.msg.mine').length === 1);
    expect(q(m, '.msg.mine .badge.sending')).not.toBeNull();
  });
  it('a steps block you closed stays closed when the room refreshes', async () => {
    const s = room();
    const m = await mountList({ server: s });
    q(m, '[data-room="r1"]').click();
    await waitFor(() => !!q(m, '.steps'));
    const det = q(m, '.steps') as HTMLDetailsElement;
    expect(det.open).toBe(true);
    q(m, '.steps summary').click();
    det.open = false;
    window.dispatchEvent(new Event('online'));
    await sleep(60);
    expect((q(m, '.steps') as HTMLDetailsElement).open).toBe(false);
  });
});

describe('notification tap', () => {
  it('moves the open page to that chat without a reload', async () => {
    const s = one();
    s.bots.push(bot({ id: 'b2', name: 'Writer' }));
    s.chats.b2 = chat({ bot: s.bots[1] });
    const listeners: Record<string, (e: any) => void> = {};
    const m = await mountList({ server: s, nav: { serviceWorker: { register: () => Promise.resolve(), addEventListener: (t: string, f: any) => { listeners[t] = f; }, removeEventListener: () => {} } } });
    expect(typeof listeners.message).toBe('function');
    listeners.message({ data: { type: 'potato-open', hash: '#/bot/b2' } });
    await waitFor(() => q(m, '.bar-title h1')?.textContent === 'Writer');
  });
  it('a tap with a room id opens that group', async () => {
    const s = one();
    s.me.groups = true;
    s.rooms = [{ id: 'r1', name: 'Team', bots: ['Scout'], lastMs: NOW, unread: 0, typing: [] }];
    s.roomData.r1 = { room: { id: 'r1', name: 'Team', bots: ['Scout'] }, lines: [], work: [], typing: [] };
    const listeners: Record<string, (e: any) => void> = {};
    const m = await mountList({ server: s, nav: { serviceWorker: { register: () => Promise.resolve(), addEventListener: (t: string, f: any) => { listeners[t] = f; }, removeEventListener: () => {} } } });
    listeners.message({ data: { type: 'potato-open', hash: '#/room/r1' } });
    await waitFor(() => q(m, '.bar-title h1')?.textContent === 'Team');
  });
});

describe('pull to refresh', () => {
  it('pulling the list down and letting go loads the bots again', async () => {
    const s = one();
    const m = await mountList({ server: s });
    const sc = q(m, '.screen.list .scroll');
    const touch = (type: string, y: number) => { const e = new Event(type, { bubbles: true }); (e as any).touches = type === 'touchend' ? [] : [{ clientY: y }]; sc.dispatchEvent(e); };
    s.bots.push(bot({ id: 'b2', name: 'Writer' }));
    touch('touchstart', 100); touch('touchmove', 300);
    expect(q(m, '.ptr').textContent).toBe('Release to refresh');
    touch('touchend', 300);
    await waitFor(() => qa(m, '.row').length === 2);
  });
  it('a short pull does nothing', async () => {
    const s = one();
    const m = await mountList({ server: s });
    const sc = q(m, '.screen.list .scroll');
    const touch = (type: string, y: number) => { const e = new Event(type, { bubbles: true }); (e as any).touches = type === 'touchend' ? [] : [{ clientY: y }]; sc.dispatchEvent(e); };
    s.bots.push(bot({ id: 'b2', name: 'Writer' }));
    touch('touchstart', 100); touch('touchmove', 140); touch('touchend', 140);
    await sleep(100);
    expect(qa(m, '.row').length).toBe(1);
    expect(q(m, '.ptr').textContent).toBe('');
  });
});
