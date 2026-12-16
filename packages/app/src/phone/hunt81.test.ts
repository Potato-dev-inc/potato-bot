// @vitest-environment jsdom
// Run 81: the phone UX hunt fixes (retry on a load error, Back, tiles, unreachable words, chart, markdown, hold-to-copy).
import { describe, it, expect, vi } from 'vitest';
import { FakeServer, bot, chat, mount, mountList, openChat, waitFor, hasText, btn, sleep, LAN } from './harness';
// @ts-ignore plain JS module
import { renderMarkdown } from '../../phone/md.js';

const NOW = 1_700_000_000_000;
const q = (m: { root: HTMLElement }, sel: string) => m.root.querySelector(sel) as HTMLElement;
const qa = (m: { root: HTMLElement }, sel: string) => Array.from(m.root.querySelectorAll(sel)) as HTMLElement[];
const md = (s: string) => renderMarkdown(s, document) as HTMLElement;

describe('load errors', () => {
  it('a 500 on the first load shows a message with Try again, and Try again loads it', async () => {
    const s = new FakeServer([LAN]);
    s.errors['GET /api/bots'] = { status: 500, error: 'boom', message: 'The PC had a problem.' };
    const m = mount({ server: s });
    await waitFor(() => !!m.root.querySelector('.retry-row'));
    expect(q(m, '.retry-row').textContent).toContain('The PC had a problem.');
    expect(m.root.querySelector('.loading')).toBeNull();
    delete s.errors['GET /api/bots'];
    q(m, '[data-act="load-retry"]').click();
    await waitFor(() => !!m.root.querySelector('.row'));
    expect(m.root.querySelector('.retry-row')).toBeNull();
  });
  it('a 500 when a chat opens does the same', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1' })];
    const m = await mountList({ server: s });
    s.errors['GET /api/bots/b1'] = { status: 500, error: 'boom', message: 'Chat failed.' };
    q(m, '[data-bot="b1"]').click();
    await waitFor(() => !!m.root.querySelector('.retry-row'));
    delete s.errors['GET /api/bots/b1'];
    q(m, '[data-act="load-retry"]').click();
    await waitFor(() => !m.root.querySelector('.retry-row'));
  });
});

describe('Back', () => {
  it('the in-app Back is one browser step: the address returns to the list and a sheet closes with it', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1' })];
    s.chats.b1 = chat({ bot: s.bots[0] });
    const m = await mountList({ server: s });
    const before = window.history.length;
    await openChat(m);
    expect(window.location.hash).toBe('#/bot/b1');
    expect(window.history.length).toBe(before + 1);
    q(m, '[data-act="back"]').click();
    await waitFor(() => !!m.root.querySelector('[data-bot="b1"]'));
    expect(window.location.hash).toBe('#/');
    expect(window.history.length).toBe(before + 1); // nothing was replaced or added: Back just stepped back
  });
  it('the browser Back closes an open sheet', async () => {
    const m = await mountList({ server: new FakeServer([LAN]) });
    await openChat(m);
    q(m, '[data-act="info"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet'));
    window.history.back();
    await waitFor(() => !m.root.querySelector('.sheet'));
    await waitFor(() => !!m.root.querySelector('[data-bot="b1"]'));
  });
});

describe('home tiles and unreachable', () => {
  it('Spaces has a text label on home', async () => {
    const s = new FakeServer([LAN]);
    s.me = { ...s.me, spaces: true };
    s.spaces = { online: true, spaces: [] };
    const m = await mountList({ server: s });
    await waitFor(() => !!m.root.querySelector('[data-tab="spaces"]'));
    expect(q(m, '[data-tab="spaces"] .tab-label').textContent).toBe('Spaces');
  });
  it('an unreachable PC says it may be asleep and offers Try again, Pair again and Sign out', async () => {
    const m = mount({ server: new FakeServer([]) });
    await waitFor(() => hasText(m.root, 'Your PC may be asleep, or Potato Bot is closed on it'));
    expect(btn(m.root, 'Try again')).toBeTruthy();
    btn(m.root, 'Sign out').click();
    await waitFor(() => !!m.root.querySelector('.sheet [data-act="confirm"]'));
    q(m, '.sheet [data-act="confirm"]').click();
    await waitFor(() => hasText(m.root, 'This phone is not paired yet'));
    expect(m.storage.getItem('potato.phone.v1')).toBeNull();
  });
  it('Pair again goes to the pair screen', async () => {
    const m = mount({ server: new FakeServer([]) });
    await waitFor(() => hasText(m.root, 'Pair again'));
    btn(m.root, 'Pair again').click();
    await waitFor(() => hasText(m.root, 'This phone is not paired yet'));
  });
});

describe('chart', () => {
  it('draws bars from the points, with a list of the numbers', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1' })];
    s.chats.b1 = chat({ bot: s.bots[0], messages: [{ id: 'c1', at: NOW, from: { kind: 'bot', id: 'b1', name: 'Scout' }, kind: 'text', text: 'Chart: Sales', chart: { kind: 'bar', title: 'Sales', points: [{ label: 'Jan', value: 3 }, { label: 'Feb', value: 7 }, { label: 'Mar', value: 5 }] } }] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('.chart'));
    expect(qa(m, '.chart svg rect.c-bar').length).toBe(3);
    expect(q(m, '.chart figcaption').textContent).toBe('Sales');
    expect(q(m, '.chart-legend').textContent).toContain('Feb');
  });
  it('a line chart draws a line; a chart with no numbers keeps the title line', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1' })];
    s.chats.b1 = chat({ bot: s.bots[0], messages: [
      { id: 'c1', at: NOW, from: { kind: 'bot', id: 'b1', name: 'Scout' }, kind: 'text', text: '', chart: { kind: 'line', title: 'Trend', points: [{ label: 'a', value: 1 }, { label: 'b', value: 4 }] } },
      { id: 'c2', at: NOW + 1, from: { kind: 'bot', id: 'b1', name: 'Scout' }, kind: 'text', text: '', chart: { title: 'Old one' } }] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('.chart'));
    expect(qa(m, '.chart polyline.c-line').length).toBe(1);
    expect(hasText(m.root, 'Chart: Old one')).toBe(true);
  });
});

describe('markdown', () => {
  it('nests a list one level deeper and keeps the start number of a numbered list', () => {
    const el = md('- one\n  - nested\n    - deeper\n- two\n\n3. three\n4. four');
    expect(el.querySelectorAll('ul').length).toBe(3);
    expect(el.querySelector('ul > li > ul > li')!.textContent).toContain('nested');
    expect(el.querySelector('ol')!.getAttribute('start')).toBe('3');
  });
  it('a year at the start of a line is not a numbered list', () => {
    const el = md('2026. Great year for us');
    expect(el.querySelector('ol')).toBeNull();
    expect(el.textContent).toBe('2026. Great year for us');
  });
  it('code and tables scroll inside their own box', () => {
    const el = md('```js\nconst a = 1;\n```\n\n| A | B |\n|---|---|\n| 1 | 2 |');
    expect(el.querySelector('.code pre')).toBeTruthy();
    expect(el.querySelector('.md-table')).toBeTruthy();
  });
});

describe('hold to copy', () => {
  it('shows a visible Copy button on a hold', async () => {
    const writeText = vi.fn(() => Promise.resolve());
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1' })];
    s.chats.b1 = chat({ bot: s.bots[0], messages: [{ id: 'm1', at: NOW, from: { kind: 'bot', id: 'b1', name: 'Scout' }, kind: 'text', text: 'Hello there' }] });
    const m = await mountList({ server: s, nav: { clipboard: { writeText } } });
    await openChat(m);
    await waitFor(() => hasText(m.root, 'Hello there'));
    qa(m, '.msg .bubble')[0].dispatchEvent(new Event('touchstart'));
    await sleep(700);
    expect(q(m, '[data-act="copy-msg"]').textContent).toBe('Copy message');
  });
});

const withChat = (b: any, over: any = {}, extra: any = {}) => {
  const s = new FakeServer([LAN]);
  s.bots = [b];
  s.chats[b.id] = chat({ bot: b, ...over });
  Object.assign(s, extra);
  return s;
};
const mine = (id: string, text: string, at = NOW) => ({ id, at, from: { kind: 'you' }, kind: 'text', text });
const theirs = (id: string, text: string, at = NOW) => ({ id, at, from: { kind: 'bot', id: 'b1', name: 'Scout' }, kind: 'text', text });

describe('bugs', () => {
  it('Try again on "That did not work." says which message it sends again', async () => {
    const b = bot({ id: 'b1', state: 'problem', stateText: 'Had an error' });
    const s = withChat(b, { messages: [mine('m1', 'Please make the report')] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('.card-problem'));
    expect(q(m, '.retry-quote').textContent).toContain('Please make the report');
    expect(q(m, '[data-act="retry"]').textContent).toBe('Send it again');
    expect(s.callsTo('/api/bots/b1/send', 'POST').length).toBe(0); // nothing is sent until the tap
  });
  it('"N things need you" goes to the first card, not the last', async () => {
    const cards = ['c1', 'c2', 'c3'].map((id) => ({ id, kind: 'question', action: 'Q ' + id, why: '', choices: ['a', 'b'], state: 'open', keepGoing: null, connector: null, login: null, mcpAdd: null }));
    const s = withChat(bot({ id: 'b1' }), { cards, messages: [mine('m1', 'hi')] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => qa(m, '.card').length === 3);
    const seen: string[] = [];
    (window.HTMLElement.prototype as any).scrollIntoView = function () { seen.push(this.getAttribute('data-card')); };
    const pill = q(m, '.needs-pill') as HTMLButtonElement;
    pill.setAttribute('data-kind', 'needs');
    pill.click();
    expect(seen).toEqual(['c1']);
  });
  it('Send looks switched off when the box is empty', () => {
    const css = require('node:fs').readFileSync(require('node:path').join(__dirname, '..', '..', 'phone', 'style.css'), 'utf8');
    expect(css).toMatch(/\.send:disabled \{[^}]*--send-bg: var\(--bg3\)/);
  });
});

describe('cheap UX', () => {
  it('Pause all is in Settings, not on the home bar', async () => {
    const m = await mountList({ server: new FakeServer([LAN]) });
    expect(m.root.querySelector('.bar [data-act="pause"]')).toBeNull();
    q(m, '[data-act="settings"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet [data-act="pause"]'));
  });
  it('bots take the colours in list order', async () => {
    const s = new FakeServer([LAN]);
    s.bots = ['aa', 'ab', 'ac', 'ad', 'ae', 'af', 'ag'].map((id) => bot({ id, name: id, state: 'idle' }));
    const m = await mountList({ server: s });
    expect(qa(m, '.row svg.pf').map((e) => e.getAttribute('data-color'))).toEqual(['1', '2', '3', '4', '5', '6', '1']);
  });
  it('a bot with an error gets a clear tag, not a grey word', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1', state: 'problem', stateText: 'Had an error' })];
    const m = await mountList({ server: s });
    expect(q(m, '.row .tag.tag-err').textContent).toBe('Had an error');
    expect(m.root.querySelector('.row-state')).toBeNull();
  });
  it('the name pill opens the profile', async () => {
    const s = withChat(bot({ id: 'b1', name: 'Scout' }), { messages: [mine('m1', 'hi')] });
    const m = await mountList({ server: s });
    await openChat(m);
    q(m, '.bar-title').click();
    await waitFor(() => !!m.root.querySelector('.sheet .profile-head'));
    expect(q(m, '.sheet h2').textContent).toBe('Scout');
    expect(m.root.querySelector('.sheet')!.textContent).toContain('Status');
  });
  it('a connector card says it once and keeps Skip', async () => {
    const card = { id: 'c1', kind: 'question', action: 'Connect Google Drive', why: '', choices: ['Open settings', "I'm done", 'Skip'], state: 'open', keepGoing: null, connector: 'Google Drive', login: null, mcpAdd: null };
    const m = await mountList({ server: withChat(bot({ id: 'b1' }), { cards: [card], messages: [mine('m1', 'hi')] }) });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('.card'));
    expect(((q(m, '.card').textContent || '').match(/Google Drive/g) || []).length).toBe(1);
    expect(btn(m.root, 'Skip')).toBeTruthy();
  });
  it('a long chat offers Show earlier messages and asks for more', async () => {
    const msgs = Array.from({ length: 200 }, (_, i) => mine('m' + i, 'm' + i, NOW + i));
    const s = withChat(bot({ id: 'b1' }), { messages: msgs });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !(q(m, '[data-act="earlier"]') as HTMLElement).hidden);
    q(m, '[data-act="earlier"]').click();
    await waitFor(() => s.calls.some((c) => c.path.includes('limit=350')));
  });
  it('photos being sent say "Photo x2" in the language of the phone', async () => {
    const js = require('node:fs').readFileSync(require('node:path').join(__dirname, '..', '..', 'phone', 'app.js'), 'utf8');
    expect(js).not.toContain("t('chat.photo') + ' x'");
  });
  it('while a job runs there is one Stop: the job bar, not the composer', async () => {
    const b = bot({ id: 'b1', state: 'working', typing: true });
    const s = withChat(b, { typing: true, job: { state: 'running', goal: 'Write', step: 'x', spendNano: 0 }, messages: [mine('m1', 'go')] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !(q(m, '.jobbar') as HTMLElement).hidden);
    expect((q(m, '[data-act="stop-reply"]') as HTMLElement).hidden).toBe(true);
    expect(qa(m, '[data-act="stop"]').length).toBe(1);
  });
  it('steps show plain tool names and a failed step says so', async () => {
    const work = { endedMs: 1, steps: [{ tool: 'read_file', detail: 'a.txt', status: 'done' }, { tool: 'run_thing', detail: '', status: 'error' }] };
    const m = await mountList({ server: withChat(bot({ id: 'b1' }), { work, messages: [mine('m1', 'go')] }) });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('details.steps'));
    expect(q(m, 'details.steps summary').textContent).toBe('2 steps · 1 failed');
    expect(qa(m, '.step-tool').map((e) => e.textContent)).toEqual(['Read a file', 'Run thing']);
  });
  it('Find says how many messages match', async () => {
    const s = withChat(bot({ id: 'b1' }), { messages: [mine('m1', 'apple pie'), theirs('m2', 'an apple a day'), theirs('m3', 'banana')] });
    const m = await mountList({ server: s });
    await openChat(m);
    q(m, '[data-act="info"]').click();
    await waitFor(() => !!m.root.querySelector('[data-act="menu-find"]'));
    q(m, '[data-act="menu-find"]').click();
    await waitFor(() => !!m.root.querySelector('.find-input'));
    const input = q(m, '.find-input') as HTMLInputElement;
    input.value = 'apple'; input.dispatchEvent(new Event('input'));
    expect(q(m, '.find-count').textContent).toBe('2 matches');
  });
  it('Settings: Appearance and Colour sit in one group; the Sign out button has a border; zh has the full-width colon', async () => {
    const m = await mountList({ server: new FakeServer([LAN]), lang: 'zh-TW' });
    q(m, '[data-act="settings"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet .look-group'));
    expect(qa(m, '.look-group .seg, .look-group .theme-list').length).toBe(2);
    expect(q(m, '.sheet .profile-text .sub').textContent).toBe('電腦：Home PC');
  });
  it('first screen: the potato logo, no connected dot while unpaired, and Discord behind Advanced', async () => {
    const m = mount({ stored: null });
    await waitFor(() => hasText(m.root, 'This phone is not paired yet'));
    expect(m.root.querySelector('img.logo')).toBeTruthy();
    expect(m.root.querySelector('.conn')).toBeNull();
    expect(q(m, 'details.discord-box > summary').textContent).toBe('Advanced');
    expect(hasText(m.root, 'pairing link')).toBe(true);
  });
  it('the first load asks for /api/me and the list at the same time', async () => {
    const s = new FakeServer([LAN]);
    let meEnd = 0, botsStart = 0;
    const real = s.fetch;
    (s as any).fetch = async (url: any, init: any) => {
      const u = String(url);
      if (u.endsWith('/api/bots')) botsStart = Date.now();
      const r = await real(url, init);
      if (u.endsWith('/api/me')) { await sleep(120); meEnd = Date.now(); }
      return r;
    };
    mount({ server: s });
    await waitFor(() => botsStart > 0 && meEnd > 0);
    expect(botsStart).toBeLessThan(meEnd);
  });
});

describe('rooms', () => {
  const roomServer = () => {
    const s = new FakeServer([LAN]);
    s.me.groups = true;
    s.bots = [bot({ id: 'b1', name: 'Scout' })];
    s.rooms = [{ id: 'r1', name: 'Team', bots: ['Scout', 'Writer'], botIds: ['b1', 'b2'], lastMs: NOW, unread: 0, typing: [] }];
    s.roomData.r1 = { room: { id: 'r1', name: 'Team', bots: ['Scout', 'Writer'], botIds: ['b1', 'b2'] }, typing: [], work: [], lines: [
      { id: 'l1', at: NOW, from: { kind: 'person', name: 'Ren' }, text: 'Hey @Scout and @Nobody' },
      { id: 'l2', at: NOW + 1, from: { kind: 'note', name: 'Potato' }, text: "Scout's job was stopped." },
      { id: 'l3', at: NOW + 2, from: { kind: 'bot', id: 'b2', name: 'Writer' }, text: 'On it @Scout' }] };
    return s;
  };
  it('@mentions of a bot in the room are highlighted; the system line is a quiet note; there is a jump arrow', async () => {
    const m = await mountList({ server: roomServer() });
    q(m, '[data-room="r1"]').click();
    await waitFor(() => hasText(m.root, 'Hey'));
    expect(qa(m, '.mention').map((e) => e.textContent)).toEqual(['@Scout', '@Scout']);
    const note = q(m, '.msg[data-id="l2"]');
    expect(note.classList.contains('note')).toBe(true);
    expect(note.querySelector('.who')).toBeNull();
    expect(q(m, '.screen.room .needs-pill[data-kind="jump"]')).toBeTruthy();
    expect(q(m, '.screen.room .bar-title').getAttribute('role')).toBe('button');
  });
});
