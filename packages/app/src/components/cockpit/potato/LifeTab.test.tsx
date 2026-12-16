// @vitest-environment jsdom
// The Life screens (notebooks, "What I know about you") and "Watches", against the fake transports: every action,
// plus the loading, empty, error and switched-off states, and the keyboard.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { LifeNotebook } from '../../../lib/potato-life';
import { fakeLifeTransport, fakeWatchTransport, type FakeLife, type FakeWatches } from '../../../lib/potato-life-screen';
import type { Watch } from '../../../lib/potato-watch';
import { LifeTab } from './LifeTab';
import { WatchesSection } from './WatchesSection';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const school: LifeNotebook = {
  id: 'nb-1', title: 'School', summary: 'Second year, three classes.', status: 'active', updatedAt: 1,
  todos: [
    { id: 't1', text: 'Hand in essay', due: '2026-12-14', done: false, source: 'chat 2026-12-03', guess: false },
    { id: 't2', text: 'Buy a textbook', done: false, source: 'chat after a notification 2026-12-05', guess: true },
  ],
  people: [{ id: 'p1', name: 'Ms Lin', note: 'Maths teacher', waitingFor: 'the grade' }],
  dates: [{ id: 'd1', date: '2026-12-20', text: 'Exam', source: 'notification: School 2026-12-04' }],
  notes: [{ id: 'n1', at: '2026-12-03', text: 'Library closes early', source: 'chat', guess: false }],
  sources: [], rules: [],
};
const old: LifeNotebook = { ...school, id: 'nb-2', title: 'Old job', status: 'archived', todos: [] };
const watch: Watch = { id: 'w1', bot: 'nimbus', package: 'tw.school', appName: 'Tronclass', keywords: [], job: 'Add new homework to my to-dos', maxPerDay: 5, enabled: true, wokeToday: 2, lastSeenAt: 1_000_000 - 180_000 };

let host: HTMLDivElement;
let root: Root;
beforeEach(() => { host = document.createElement('div'); document.body.append(host); root = createRoot(host); });
afterEach(() => { act(() => root.unmount()); host.remove(); });

const flush = () => act(async () => { await new Promise((r) => setImmediate(r)); });
const bot = { id: 'nimbus', name: 'Nimbus' };
async function life(tr: FakeLife) {
  await act(async () => { root.render(<LifeTab bot={bot} active transport={tr} />); });
  await flush();
}
async function watches(tr: FakeWatches) {
  await act(async () => { root.render(<WatchesSection bot={bot} transport={tr} now={1_000_000} />); });
  await flush();
}
const btn = (label: string) => [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim() === label || b.getAttribute('aria-label') === label);
const text = () => host.textContent ?? '';
async function click(el: HTMLElement | undefined) { expect(el, 'element to click').toBeDefined(); await act(async () => el!.click()); await flush(); }
function setField(el: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value')?.set?.call(el, value);
  el.dispatchEvent(new Event('input', { bubbles: true }));
}
async function type(el: Element | null, value: string) { await act(async () => setField(el as HTMLInputElement, value)); }
const open = async (tr: FakeLife) => { await life(tr); await click(btn('School') ?? host.querySelector<HTMLButtonElement>('.ck-life-rowbtn')!); };

describe('Life list', () => {
  it('shows loading, then notebooks with counts and next due; archived are folded', async () => {
    const tr = fakeLifeTransport({ notebooks: [school, old] });
    const real = tr.list;
    let release!: () => void;
    tr.list = (b) => new Promise((r) => { release = () => void real(b).then(r); });
    await act(async () => { root.render(<LifeTab bot={bot} active transport={tr} />); });
    expect(text()).toContain('Opening your notes…');
    await act(async () => release());
    await flush();
    expect(text()).toContain('2 to do · next due 2026-12-14');
    expect(host.querySelector('details')?.textContent).toContain('Archived (1)');
  });
  it('empty, error with retry, and switched-off', async () => {
    await life(fakeLifeTransport());
    expect(text()).toContain('No pages yet.');
    await life(fakeLifeTransport({}, 'disk broke'));
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
    expect(btn('Try again')).toBeDefined();
    await life(fakeLifeTransport({}, 'POTATO_LIFE_OFF: no'));
    expect(text()).toContain('switched off');
  });
  it('creates a notebook and opens it; Escape cancels the form', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    await life(tr);
    await click(btn('New page'));
    await act(async () => host.querySelector('input')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
    expect(host.querySelector('input[name="title"]')).toBeNull();
    await click(btn('New page'));
    await type(host.querySelector('input[name="title"]'), 'Moving house');
    await act(async () => host.querySelector('form')!.requestSubmit());
    await flush();
    expect(tr.calls.find((c) => c.method === 'create')?.args).toEqual(['nimbus', 'Moving house']);
    expect(text()).toContain('Moving house');
  });
  it('a failed create says so', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    tr.create = () => Promise.reject(new Error('nope'));
    await life(tr);
    await click(btn('New page'));
    await type(host.querySelector('input[name="title"]'), 'X');
    await act(async () => host.querySelector('form')!.requestSubmit());
    await flush();
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
  });
});

describe('one notebook', () => {
  it('shows summary, to-dos, dates, people, notes with sources and the guess tag', async () => {
    await open(fakeLifeTransport({ notebooks: [school] }));
    for (const s of ['Second year', 'Hand in essay', 'due 2026-12-14', 'Exam', 'Ms Lin', 'Waiting for: the grade', 'Library closes early', 'From a School notification 2026-12-04', 'From your chat 2026-12-03', 'From your chat, after reading a notification 2026-12-05', 'guess']) expect(text()).toContain(s);
    const order = ['Summary', 'To do', 'Dates', 'People', 'Other notes'].map((h) => text().indexOf(h));
    expect([...order].sort((a, b) => a - b)).toEqual(order);
  });
  it('ticks a to-do', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    await open(tr);
    await click(host.querySelector<HTMLInputElement>('input[type="checkbox"]')!);
    expect(tr.calls.find((c) => c.method === 'apply')?.args[2]).toEqual({ op: 'set_done', id: 't1', fields: { done: true } });
    expect(host.querySelector('.ck-life-line[data-done="true"]')).not.toBeNull();
  });
  it('adds, edits and removes a to-do, then undoes', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    await open(tr);
    await click(host.querySelector<HTMLButtonElement>('section[aria-label="To do"] .ck-potato-routines-head button')!);
    await type(host.querySelector('input[aria-label="To-do"]'), 'Call Ms Lin');
    await act(async () => host.querySelector('form')!.requestSubmit());
    await flush();
    expect(text()).toContain('Call Ms Lin');
    await click(btn('Edit Call Ms Lin'));
    await type(host.querySelector('input[aria-label="To-do"]'), 'Call Ms Lin today');
    await act(async () => host.querySelector('form')!.requestSubmit());
    await flush();
    expect(text()).toContain('Call Ms Lin today');
    await click(btn('Remove Call Ms Lin today'));
    expect(text()).not.toContain('Call Ms Lin today');
    await click(btn('Undo last change'));
    expect(text()).toContain('Call Ms Lin today');
  });
  it('adds a date, a person and a note; edits the summary and the title', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    await open(tr);
    const add = (section: string) => click(host.querySelector<HTMLButtonElement>(`section[aria-label="${section}"] .ck-potato-routines-head button`)!);
    await add('People');
    await type(host.querySelector('input[aria-label="Name"]'), 'Mr Wu');
    await act(async () => host.querySelector('form')!.requestSubmit()); await flush();
    await add('Other notes');
    await type(host.querySelector('input[aria-label="Note"]'), 'Bring ID');
    await act(async () => host.querySelector('form')!.requestSubmit()); await flush();
    await add('Dates');
    await type(host.querySelector('input[aria-label="What"]'), 'Trip');
    await act(async () => host.querySelector('form')!.requestSubmit()); await flush();
    for (const s of ['Mr Wu', 'Bring ID', 'Trip']) expect(text()).toContain(s);
    await click(host.querySelector<HTMLButtonElement>('section[aria-label="Summary"] button')!);
    await type(host.querySelector('textarea'), 'New summary');
    await act(async () => host.querySelector('form')!.requestSubmit()); await flush();
    expect(text()).toContain('New summary');
    await click(btn('School'));
    await type(host.querySelector('input[aria-label="Title"]'), 'Uni');
    await act(async () => host.querySelector('form')!.requestSubmit()); await flush();
    expect(host.querySelector('.ck-life-title')?.textContent).toBe('Uni');
  });
  it('archives, offers undo, and brings it back', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    await open(tr);
    await click(btn('Archive'));
    expect(text()).toContain('Page archived.');
    expect(host.querySelector('details')?.textContent).toContain('School');
    await click(btn('Undo'));
    expect(host.querySelector('details')).toBeNull();
    expect(text()).toContain('2 to do');
  });
  it('a failed change shows one plain sentence and keeps the screen', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    await open(tr);
    tr.apply = () => Promise.reject(new Error('boom'));
    await click(host.querySelector<HTMLInputElement>('input[type="checkbox"]')!);
    expect(host.querySelector('[role="alert"]')?.textContent).toBeTruthy();
    expect(text()).toContain('Hand in essay');
  });
  it('a notebook that will not open shows the error with a way back', async () => {
    const tr = fakeLifeTransport({ notebooks: [school] });
    await life(tr);
    tr.get = () => Promise.reject(new Error('gone'));
    await click(host.querySelector<HTMLButtonElement>('.ck-life-rowbtn')!);
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
    await click(btn('← All notebooks'));
    expect(text()).toContain('School');
  });
});

describe('What I know about you', () => {
  const seed = {
    facts: [{ id: 'f1', text: 'Studies at Tamkang', kind: 'school' as const, source: 'chat 2026-12-03', savedAt: Date.UTC(2026, 11, 3) }],
    sites: [{ app: 'tw.school', label: 'Tronclass', site: 'https://tronclass.example/login', confirmedAt: Date.UTC(2026, 11, 4) }],
  };
  it('shows facts with date and source and confirmed sites, each removable', async () => {
    const tr = fakeLifeTransport(seed);
    await life(tr);
    await click(btn('What I know about you'));
    for (const s of ['Studies at Tamkang', 'Saved 2026-12-03', 'From your chat 2026-12-03', 'https://tronclass.example/login', 'Confirmed 2026-12-04', 'never proof']) expect(text()).toContain(s);
    await click(btn('Remove Studies at Tamkang'));
    await click(btn('Remove Tronclass'));
    expect(text()).not.toContain('Studies at Tamkang');
    expect(text()).not.toContain('tronclass.example');
    expect(tr.calls.map((c) => c.method)).toEqual(expect.arrayContaining(['removeFact', 'removeSite']));
    expect(text()).toContain('Removed.');
  });
  it('empty, error, off, and a failed remove', async () => {
    const view = async (tr: FakeLife) => { await life(tr); await click(btn('What I know about you')); };
    await view(fakeLifeTransport());
    expect(text()).toContain("I haven't saved anything");
    await view(fakeLifeTransport({}, 'bad'));
    expect(btn('Try again')).toBeDefined();
    await view(fakeLifeTransport({}, 'POTATO_LIFE_OFF'));
    expect(text()).toContain('switched off');
    const tr = fakeLifeTransport(seed);
    await view(tr);
    tr.removeFact = () => Promise.reject(new Error('no'));
    await click(btn('Remove Studies at Tamkang'));
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
    expect(text()).toContain('Studies at Tamkang');
  });
});

describe('Watches', () => {
  it('lists the watch and explains where to make one when empty', async () => {
    await watches(fakeWatchTransport([watch]));
    for (const s of ['Tronclass', 'Asks first: Add new homework', '2 of 5 looks today', 'last seen 3 min ago']) expect(text()).toContain(s);
    await watches(fakeWatchTransport([]));
    expect(text()).toContain('set up on your phone');
  });
  it('turns off, changes the limit and quiet hours, deletes', async () => {
    const tr = fakeWatchTransport([watch]);
    await watches(tr);
    await click(host.querySelector<HTMLButtonElement>('[role="switch"]')!);
    expect(tr.calls.find((c) => c.method === 'save')?.args[0]).toMatchObject({ enabled: false });
    const limit = host.querySelector<HTMLInputElement>('input[type="number"]')!;
    await act(async () => { setField(limit, '9'); limit.dispatchEvent(new FocusEvent('focusout', { bubbles: true })); });
    await flush();
    expect(tr.calls.filter((c) => c.method === 'save').pop()?.args[0]).toMatchObject({ maxPerDay: 9 });
    const quiet = host.querySelector<HTMLInputElement>('input[type="time"]')!;
    await act(async () => { setField(quiet, '22:00'); quiet.dispatchEvent(new FocusEvent('focusout', { bubbles: true })); });
    await flush();
    expect(tr.calls.filter((c) => c.method === 'save').pop()?.args[0]).toMatchObject({ quietFrom: '22:00' });
    await click(btn('Delete Tronclass'));
    expect(text()).toContain('Watch deleted.');
    expect(text()).toContain('set up on your phone');
  });
  it('changes the orders, sends only what changed, and an old watch becomes an order on request', async () => {
    const tr = fakeWatchTransport([{ ...watch, wokeToday: 4, dismissedToday: 3, askedToday: 1, roomName: 'Weekend' }]);
    await watches(tr);
    for (const s of ['4 of 5 looks today · 3 dismissed · 1 asked', 'For the team Weekend']) expect(text()).toContain(s);
    await click(btn('Do it without asking'));
    expect(tr.calls.filter((c) => c.method === 'save').pop()?.args[0]).toEqual({ id: 'w1', orders: 'Add new homework to my to-dos', job: '' });
    expect(text()).not.toContain('Asks first');
    const box = host.querySelector('textarea')!;
    await act(async () => { box.value = ''; box.dispatchEvent(new FocusEvent('focusout', { bubbles: true })); });
    await flush();
    expect(tr.calls.filter((c) => c.method === 'save').pop()?.args[0]).toEqual({ id: 'w1', orders: '' });
  });
  it('a watch made in chat waits for the phone', async () => {
    await watches(fakeWatchTransport([{ ...watch, package: '' }]));
    expect(text()).toContain('Waiting for the phone');
    expect(text()).not.toContain('looks today');
  });
  it('error with retry, off, limit reached, a failed save', async () => {
    await watches(fakeWatchTransport([], 'x'));
    expect(btn('Try again')).toBeDefined();
    await watches(fakeWatchTransport([], 'POTATO_WATCH_OFF'));
    expect(text()).toContain('switched off');
    const tr = fakeWatchTransport([{ ...watch, wokeToday: 5 }]);
    await watches(tr);
    expect(text()).toContain('Limit reached');
    tr.save = () => Promise.reject(new Error('no'));
    await click(host.querySelector<HTMLButtonElement>('[role="switch"]')!);
    expect(host.querySelector('[role="alert"]')).not.toBeNull();
  });
});
