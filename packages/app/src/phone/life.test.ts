// @vitest-environment jsdom
import { describe, it, expect, vi } from 'vitest';
import { FakeServer, bot, chat, mount, mountList, openChat, waitFor, sleep, LAN } from './harness';

const q = (m: { root: HTMLElement }, sel: string) => m.root.querySelector(sel) as HTMLElement;
const qa = (m: { root: HTMLElement }, sel: string) => Array.from(m.root.querySelectorAll(sel)) as HTMLElement[];
const type = (el: HTMLElement, text: string) => { (el as HTMLInputElement).value = text; el.dispatchEvent(new Event('input', { bubbles: true })); };
const calls = (s: FakeServer, suffix: string, method = 'POST') => s.calls.filter((c) => c.method === method && c.path.endsWith(suffix));
const ticked = (m: any, id: string) => q(m, `[data-todo="${id}"] [data-act="tick"]`).getAttribute('aria-checked') === 'true';

function nb(over: any = {}) {
  return {
    id: 'school', title: 'School', summary: 'Second year, three classes.', status: 'active', updatedAt: 1_700_000_000_000,
    todos: [
      { id: 't1', text: 'Hand in essay', due: '2023-11-01', done: false, source: 'Tronclass', guess: false },
      { id: 't2', text: 'Buy a calculator', done: false, source: 'chat', guess: true },
      { id: 't3', text: 'Pick classes', done: true, source: 'you', guess: false }
    ],
    people: [{ id: 'p1', name: 'Ms Lin', note: 'Maths teacher', waitingFor: 'grades' }],
    dates: [{ id: 'd1', date: '2023-12-20', text: 'Exam week', source: 'school site' }],
    notes: [{ id: 'n1', at: '2023-11-02', text: 'Exam is open book', source: 'chat', guess: true }],
    sources: [{ id: 's1', kind: 'site', value: 'https://school.example', label: 'School site' }],
    rules: [{ id: 'r1', text: 'Never email teachers' }],
    ...over
  };
}
function withLife(over: { life?: boolean; watch?: boolean; books?: any[]; caps?: string[] } = {}) {
  const s = new FakeServer([LAN]);
  s.me.life = over.life ?? true;
  s.me.watch = over.watch ?? true;
  if (over.caps) s.me.caps = over.caps;
  s.bots = [bot({ id: 'b1', name: 'Scout', computer: true })];
  s.chats.b1 = chat({ bot: s.bots[0] });
  s.notebooks.b1 = over.books ?? [nb(), nb({ id: 'agency', title: 'My web dev agency', summary: '', todos: [] }), nb({ id: 'old', title: 'Old stuff', status: 'archived' })];
  return s;
}
async function openLife(m: ReturnType<typeof mount>) {
  await waitFor(() => !!m.root.querySelector('[data-tab="life"]'));
  q(m, '[data-tab="life"]').click();
  await waitFor(() => !!m.root.querySelector('.screen.life'));
}
async function openBook(m: ReturnType<typeof mount>, id = 'school') {
  await openLife(m);
  await waitFor(() => !!m.root.querySelector(`[data-notebook="${id}"]`));
  q(m, `[data-notebook="${id}"]`).click();
  await waitFor(() => !!m.root.querySelector('.screen.notebook .lf-item'));
}

describe('Life tab and list', () => {
  it('shows the tab only while a Labs switch is on and the list opens from it', async () => {
    const off = await mountList({ server: withLife({ life: false, watch: false }) });
    expect(off.root.querySelector('[data-tab="life"]')).toBeNull();
    const m = await mountList({ server: withLife() });
    await openLife(m);
    expect(q(m, '.bar-title h1').textContent).toBe('Notes');
    await waitFor(() => qa(m, '[data-notebook]').length === 3);
    expect(q(m, '[data-notebook="school"] .row-name').textContent).toBe('School');
    expect(q(m, '[data-notebook="school"]').textContent).toContain('2 to do');
    expect(q(m, '[data-notebook="school"]').textContent).toContain('next due');
    expect(q(m, '.lf-archived').textContent).toContain('Old stuff'); // archived ones sit in their own fold
  });
  it('shows a loading state first', async () => {
    const m = await mountList({ server: withLife() });
    q(m, '[data-tab="life"]').click();
    expect(m.root.querySelector('.screen.life .loading')).not.toBeNull();
    await waitFor(() => !!m.root.querySelector('[data-notebook]'));
  });
  it('shows an empty state with what to do', async () => {
    const m = await mountList({ server: withLife({ books: [] }) });
    await openLife(m);
    await waitFor(() => !!m.root.querySelector('[data-state="empty"]'));
    expect(q(m, '[data-state="empty"]').textContent).toContain('Ask your helper in chat');
  });
  it('shows an error with a working Try again', async () => {
    const s = withLife();
    s.errors['GET /api/bots/b1/life'] = { status: 500, error: 'broken', message: 'The notebooks could not be read.' };
    const m = await mountList({ server: s });
    await openLife(m);
    await waitFor(() => !!m.root.querySelector('[data-state="error"]'));
    expect(q(m, '[data-state="error"]').textContent).toContain('The notebooks could not be read.');
    delete s.errors['GET /api/bots/b1/life'];
    q(m, '[data-act="life-retry"]').click();
    await waitFor(() => qa(m, '[data-notebook]').length === 3);
  });
  it('says the PC cannot be reached when it is offline, then loads when it is back', async () => {
    const s = withLife();
    s.behaviors[LAN] = 'ok';
    const m = await mountList({ server: s });
    await waitFor(() => !!m.root.querySelector('[data-tab="life"]'));
    s.behaviors[LAN] = 'down';
    q(m, '[data-tab="life"]').click();
    await waitFor(() => !!m.root.querySelector('.screen.life [data-state="offline"]'));
    expect(q(m, '[data-state="offline"]').textContent).toContain('cannot be reached');
    s.behaviors[LAN] = 'ok';
    q(m, '[data-act="life-retry"]').click();
    await waitFor(() => qa(m, '[data-notebook]').length === 3);
  });
  it('goes to the wake-ups list from its row, only while that switch is on', async () => {
    const m = await mountList({ server: withLife() });
    await openLife(m);
    await waitFor(() => !!m.root.querySelector('[data-act="wake"]'));
    q(m, '[data-act="wake"]').click();
    await waitFor(() => !!m.root.querySelector('.screen.watchscreen'));
    const only = await mountList({ server: withLife({ watch: false }) });
    await openLife(only);
    await waitFor(() => qa(only, '[data-notebook]').length === 3);
    expect(only.root.querySelector('[data-act="wake"]')).toBeNull();
  });
  it('is reachable from a #/notebook link and falls back to the list when Life is off', async () => {
    const m = mount({ server: withLife(), hash: '#/notebook/b1/school' });
    await waitFor(() => !!m.root.querySelector('.screen.notebook .lf-item'));
    const off = mount({ server: withLife({ life: false, watch: false }), hash: '#/notebook/b1/school' });
    await waitFor(() => !!off.root.querySelector('[data-bot="b1"]'));
  });
});

describe('one notebook', () => {
  it('shows summary, to-dos with due date, guess mark and source, then the other sections', async () => {
    const m = await mountList({ server: withLife() });
    await openBook(m);
    const text = m.root.querySelector('.screen.notebook')!.textContent!;
    expect(q(m, '.bar-title h1').textContent).toBe('School');
    for (const s of ['Second year, three classes.', 'Hand in essay', 'From: Tronclass', 'Guess', 'Ms Lin', 'Maths teacher', 'waiting for grades', 'Exam week', 'Exam is open book', 'Never email teachers', 'School site']) expect(text).toContain(s);
    expect(qa(m, '[data-todo]').map((x) => x.querySelector('.lf-text')!.textContent)).toEqual(['Hand in essay', 'Buy a calculator', 'Pick classes']); // done ones last
    expect(q(m, '[data-todo="t3"] .lf-text').classList.contains('done')).toBe(true);
  });
  it('ticks a to-do, with the done flag in the op', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    q(m, '[data-todo="t1"] [data-act="tick"]').click();
    await waitFor(() => calls(s, '/life/school/ops').length === 1);
    expect(calls(s, '/life/school/ops')[0]!.body).toEqual({ op: 'set_done', section: 'todos', id: 't1', fields: { done: true } });
    await waitFor(() => ticked(m, 't1'));
    expect(q(m, '.lf-undobar').hidden).toBe(false);
  });
  it('sends two quick ticks one after the other and keeps both', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    q(m, '[data-todo="t1"] [data-act="tick"]').click();
    q(m, '[data-todo="t2"] [data-act="tick"]').click();
    await waitFor(() => calls(s, '/life/school/ops').length === 2);
    await waitFor(() => qa(m, '[data-act="tick"][aria-checked="true"]').length === 3);
  });
  it('adds a to-do from the box (Enter submits) and clears it', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    expect((q(m, '[data-act="add-todo"]') as HTMLButtonElement).disabled).toBe(true);
    type(q(m, '[data-form="add-todo"] input'), 'Email the library');
    q(m, '[data-form="add-todo"]').dispatchEvent(new Event('submit', { cancelable: true, bubbles: true }));
    await waitFor(() => calls(s, '/life/school/ops').length === 1);
    expect(calls(s, '/life/school/ops')[0]!.body).toEqual({ op: 'add', section: 'todos', fields: { text: 'Email the library' } });
    await waitFor(() => qa(m, '[data-todo]').length === 4);
    expect((q(m, '[data-form="add-todo"] input') as HTMLInputElement).value).toBe('');
  });
  it('edits a to-do in a sheet, and removes one', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    q(m, '[data-todo="t1"] [data-act="edit-todo"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet'));
    const [text, due] = qa(m, '.sheet input') as HTMLInputElement[];
    expect(text!.value).toBe('Hand in essay');
    type(text!, 'Hand in the essay'); type(due!, '2023-11-05');
    q(m, '.sheet [data-act="save"]').click();
    await waitFor(() => calls(s, '/life/school/ops').length === 1);
    expect(calls(s, '/life/school/ops')[0]!.body).toEqual({ op: 'edit', section: 'todos', id: 't1', fields: { text: 'Hand in the essay', due: '2023-11-05' } });
    await waitFor(() => q(m, '[data-todo="t1"] .lf-text').textContent === 'Hand in the essay');
    q(m, '[data-todo="t2"] [data-act="edit-todo"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet'));
    q(m, '.sheet [data-act="remove"]').click();
    await waitFor(() => calls(s, '/life/school/ops').length === 2);
    expect(calls(s, '/life/school/ops')[1]!.body).toEqual({ op: 'remove', section: 'todos', id: 't2' });
    await waitFor(() => !m.root.querySelector('[data-todo="t2"]'));
  });
  it('adds a person and a rule with the right fields', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    q(m, '[data-act="add-people"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet'));
    type(q(m, '.sheet input'), 'Sam');
    q(m, '.sheet [data-act="save"]').click();
    await waitFor(() => calls(s, '/ops').length === 1);
    expect(calls(s, '/ops')[0]!.body).toEqual({ op: 'add', section: 'people', fields: { name: 'Sam' } });
    await waitFor(() => !m.root.querySelector('.sheet'));
    q(m, '[data-act="add-rules"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet textarea'));
    type(q(m, '.sheet textarea'), 'Ask first');
    q(m, '.sheet [data-act="save"]').click();
    await waitFor(() => calls(s, '/ops').length === 2);
    expect(calls(s, '/ops')[1]!.body).toEqual({ op: 'add', section: 'rules', fields: { text: 'Ask first' } });
  });
  it('keeps the sheet open and sends nothing when a required field is empty', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    q(m, '[data-act="add-dates"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet'));
    q(m, '.sheet [data-act="save"]').click();
    await sleep(20);
    expect(calls(s, '/ops').length).toBe(0);
    expect(m.root.querySelector('.sheet')).not.toBeNull();
  });
  it('undoes the last change from the bar', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    // open from the start: the last change may be the bot's, made in chat before this screen opened
    expect((q(m, '[data-act="undo"]') as HTMLButtonElement).disabled).toBe(false);
    q(m, '[data-todo="t1"] [data-act="tick"]').click();
    await waitFor(() => ticked(m, 't1') && !q(m, '.lf-undobar').hidden);
    q(m, '[data-act="undo-bar"]').click();
    await waitFor(() => calls(s, '/life/school/undo').length === 1);
    await waitFor(() => !ticked(m, 't1'));
    expect(q(m, '.lf-undobar').hidden).toBe(true);
  });
  it('edits the summary and the name, and archives', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    q(m, '[data-act="edit-summary"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet textarea'));
    type(q(m, '.sheet textarea'), 'Third year now.');
    q(m, '.sheet [data-act="save"]').click();
    await waitFor(() => calls(s, '/ops').length === 1);
    expect(calls(s, '/ops')[0]!.body).toEqual({ op: 'set_summary', fields: { text: 'Third year now.' } });
    await waitFor(() => q(m, '[data-act="edit-summary"]').textContent === 'Third year now.');
    q(m, '[data-act="rename"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet input'));
    type(q(m, '.sheet input'), 'University');
    q(m, '.sheet [data-act="save"]').click();
    await waitFor(() => q(m, '.bar-title h1').textContent === 'University');
    q(m, '[data-act="archive"]').click();
    await waitFor(() => !!m.root.querySelector('[data-act="restore"]'));
  });
  it('puts the screen back as the PC has it when a change fails, and says so', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    s.errors['POST /api/bots/b1/life/school/ops'] = { status: 500, error: 'broken', message: 'Could not write the file.' };
    q(m, '[data-todo="t1"] [data-act="tick"]').click();
    await waitFor(() => !q(m, '.toast').hidden);
    expect(q(m, '.toast').textContent).toContain('Could not write the file.');
    await waitFor(() => !ticked(m, 't1'));
  });
  it('is read only without the typing ability', async () => {
    const m = await mountList({ server: withLife({ caps: ['watch', 'answer'] }) });
    await openBook(m);
    expect(q(m, '[data-state="readonly"]').textContent).toContain('only look');
    expect((q(m, '[data-todo="t1"] [data-act="tick"]') as HTMLButtonElement).disabled).toBe(true);
    expect((q(m, '[data-act="add-people"]') as HTMLButtonElement).disabled).toBe(true);
    expect((q(m, '[data-form="add-todo"] input') as HTMLInputElement).disabled).toBe(true);
  });
  it('goes back to the list when the notebook is gone on the PC', async () => {
    const s = withLife();
    const m = await mountList({ server: s });
    await openBook(m);
    s.notebooks.b1 = [];
    s.bump();
    await waitFor(() => !m.root.querySelector('.screen.notebook'));
  });
});

function android(over: any = {}) {
  const b: any = {
    access: { supported: true, granted: true, connected: true },
    apps: [{ package: 'com.school.app', label: 'School app' }, { package: 'com.chat', label: 'Chat' }, { package: 'a.bank', label: 'Bank' }],
    set: vi.fn(), opened: vi.fn(),
    notifAccess() { return JSON.stringify(this.access); },
    notifApps() { return JSON.stringify(this.apps); },
    openNotifAccess() { this.opened(); },
    setNotifPackages(j: string) { this.set(j); },
    ...over
  };
  return b;
}
const watch = (over: any = {}) => ({ id: 'w1', bot: 'b1', package: 'com.school.app', appName: 'School app', keywords: ['homework'], job: 'Check homework', maxPerDay: 5, enabled: true, wokeToday: 1, ...over });
async function openWatch(m: ReturnType<typeof mount>) {
  await openLife(m);
  await waitFor(() => !!m.root.querySelector('[data-act="wake"]'));
  q(m, '[data-act="wake"]').click();
  await waitFor(() => !!m.root.querySelector('.screen.watchscreen'));
  await waitFor(() => !m.root.querySelector('.screen.watchscreen .loading'));
}

describe('Watches', () => {
  it("lists wake-ups with the app, the job, the words and today's count, and tells the Android app the allowed apps", async () => {
    const s = withLife();
    s.watches = [watch(), watch({ id: 'w3', notebook: 'school', appName: 'Mail', package: 'com.mail' }), watch({ id: 'w2', appName: 'Chat', package: 'com.chat', keywords: [], enabled: false, job: 'Tell me' })];
    s.watchPackages = ['com.school.app'];
    const a = android();
    const m = await mountList({ server: s, android: a });
    await openWatch(m);
    expect(qa(m, '[data-watch]').length).toBe(3);
    expect(q(m, '[data-watch="w1"]').textContent).toContain('Check homework');
    expect(q(m, '[data-watch="w1"]').textContent).toContain('words: homework');
    expect(q(m, '[data-watch="w1"]').textContent).toContain('1 of 5 looks today');
    expect(q(m, '[data-watch="w3"]').textContent).toContain('into School');
    expect(q(m, '[data-watch="w2"] .switch').getAttribute('aria-checked')).toBe('false');
    expect(a.set).toHaveBeenCalledWith('["com.school.app"]');
  });
  it('turns one off, and deletes after a confirm', async () => {
    const s = withLife();
    s.watches = [watch()];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    q(m, '[data-watch="w1"] .switch').click();
    await waitFor(() => calls(s, '/api/watches/w1').length === 1);
    expect(calls(s, '/api/watches/w1')[0]!.body).toEqual({ enabled: false });
    await waitFor(() => q(m, '[data-watch="w1"] .switch').getAttribute('aria-checked') === 'false' && !(q(m, '[data-watch="w1"] .switch') as HTMLButtonElement).disabled);
    q(m, '[data-watch="w1"] [data-act="delete-watch"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet'));
    expect(calls(s, '/api/watches/w1', 'DELETE').length).toBe(0); // not before the confirm
    q(m, '.sheet [data-act="confirm-delete"]').click();
    await waitFor(() => calls(s, '/api/watches/w1', 'DELETE').length === 1);
    await waitFor(() => !!m.root.querySelector('[data-state="empty"]'));
  });
  it('shows loading, empty and error states', async () => {
    const m = await mountList({ server: withLife(), android: android() });
    await openLife(m);
    await waitFor(() => !!m.root.querySelector('[data-act="wake"]'));
    q(m, '[data-act="wake"]').click();
    expect(m.root.querySelector('.screen.watchscreen .loading')).not.toBeNull();
    await waitFor(() => !!m.root.querySelector('[data-state="empty"]'));
    const bad = withLife();
    bad.errors['GET /api/watches'] = { status: 500, error: 'x', message: 'Wake-ups are not available.' };
    const m2 = await mountList({ server: bad, android: android() });
    await openLife(m2);
    await waitFor(() => !!m2.root.querySelector('[data-act="wake"]'));
    q(m2, '[data-act="wake"]').click();
    await waitFor(() => !!m2.root.querySelector('[data-state="error"]'));
    expect(q(m2, '[data-state="error"]').textContent).toContain('not available');
  });
  it('adds one with the app alone: the bot is chosen, and nothing has to be typed', async () => {
    const s = withLife();
    const a = android();
    const m = await mountList({ server: s, android: a });
    await openWatch(m);
    q(m, '[data-act="add-watch"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet [data-pkg]'));
    expect(qa(m, '[data-pkg]').map((x) => x.textContent)).toEqual(['Bank', 'Chat', 'School app']); // sorted by name
    expect(q(m, '.sheet').textContent).not.toContain('null');
    expect(q(m, '[data-privacy]').textContent).toContain("read by the helper's AI");
    expect(q(m, '[data-who="bot:b1"]').getAttribute('aria-pressed')).toBe('true');
    expect((q(m, '.sheet details') as HTMLDetailsElement).open).toBe(false);
    expect((q(m, '[data-act="save-watch"]') as HTMLButtonElement).disabled).toBe(true);
    type(q(m, '.sheet input[type="search"]'), 'sch');
    expect(qa(m, '[data-pkg]').length).toBe(1);
    q(m, '[data-pkg="com.school.app"]').click();
    q(m, '[data-act="save-watch"]').click();
    await waitFor(() => calls(s, '/api/watches').length === 1);
    expect(calls(s, '/api/watches')[0]!.body).toEqual({ bot: 'b1', package: 'com.school.app', appName: 'School app', enabled: true });
    await waitFor(() => !!m.root.querySelector('[data-watch]'));
    expect(q(m, '[data-watch] .lf-what').textContent).toBe('Drops the boring ones, asks about the rest');
    expect(a.set).toHaveBeenLastCalledWith('["com.school.app"]');
    expect(m.root.querySelector('.sheet')).toBeNull();
  });
  it('adds orders, words, quiet hours, a limit and a notebook when they are filled in', async () => {
    const s = withLife();
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    q(m, '[data-act="add-watch"]').click();
    await waitFor(() => qa(m, '.sheet select option').length === 3);
    q(m, '[data-pkg="com.school.app"]').click();
    type(q(m, '.sheet textarea'), ' Check my homework ');
    (q(m, '.sheet select') as HTMLSelectElement).value = 'school';
    type(q(m, '.sheet input[aria-label="Words to look for"]'), 'homework, due');
    type(q(m, '.sheet input[aria-label="Quiet from"]'), '22:00');
    type(q(m, '.sheet input[aria-label="Quiet until"]'), '07:00');
    type(q(m, '.sheet input[type="number"]'), '99');
    q(m, '[data-act="save-watch"]').click();
    await waitFor(() => calls(s, '/api/watches').length === 1);
    expect(calls(s, '/api/watches')[0]!.body).toEqual({ bot: 'b1', package: 'com.school.app', appName: 'School app', enabled: true, orders: 'Check my homework', keywords: ['homework', 'due'], quietFrom: '22:00', quietTo: '07:00', maxPerDay: 50, notebook: 'school' });
  });
  it('wakes several bots and a group: one watch each, and no notebook for more than one', async () => {
    const s = withLife();
    s.bots.push(bot({ id: 'b2', name: 'Mochi' }));
    s.rooms = [{ id: 'r1', name: 'Weekend', bots: [], unread: 0 }];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    q(m, '[data-act="add-watch"]').click();
    await waitFor(() => !!m.root.querySelector('[data-who="room:r1"]') && qa(m, '.sheet select option').length === 3);
    const notebook = q(m, '.sheet select').closest('.lf-field') as HTMLElement;
    expect(notebook.hidden).toBe(false);
    q(m, '[data-who="bot:b2"]').click();
    q(m, '[data-who="room:r1"]').click();
    await waitFor(() => notebook.hidden);
    q(m, '[data-pkg="com.chat"]') ?.click();
    qa(m, '[data-pkg]')[0]!.click();
    q(m, '[data-act="save-watch"]').click();
    await waitFor(() => calls(s, '/api/watches').length === 3);
    expect(calls(s, '/api/watches').map((c) => (c.body as any).bot ?? 'room ' + (c.body as any).room)).toEqual(['b1', 'b2', 'room r1']);
  });
  it("opens from a bot's menu with that bot chosen", async () => {
    const s = withLife();
    s.bots.push(bot({ id: 'b2', name: 'Mochi' }));
    s.chats.b2 = chat({ bot: s.bots[1] });
    const m = await mountList({ server: s, android: android() });
    await waitFor(() => !!m.root.querySelector('[data-id="b2"], [data-bot="b2"]'));
    q(m, '[data-id="b2"], [data-bot="b2"]').click();
    await waitFor(() => !!m.root.querySelector('.screen.chat [data-act="info"], [data-act="menu"]'));
    q(m, '.screen.chat [data-act="info"], [data-act="menu"]').click();
    await waitFor(() => !!m.root.querySelector('[data-act="menu-wake"]'));
    q(m, '[data-act="menu-wake"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet [data-who="bot:b2"]'));
    expect(q(m, '[data-who="bot:b2"]').getAttribute('aria-pressed')).toBe('true');
    expect(q(m, '[data-who="bot:b1"]').getAttribute('aria-pressed')).toBe('false');
  });
  it('a row shows the orders, the counts and why it stopped', async () => {
    const s = withLife();
    s.watches = [
      watch({ job: '', orders: 'Check if it is an order', wokeToday: 5, dismissedToday: 3, askedToday: 1, workedToday: 1 }),
      watch({ id: 'w2', job: '', bot: '', room: 'r1', roomName: 'Weekend', botLimit: true }),
      watch({ id: 'w3', job: '', nobody: true })
    ];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    const row = (id: string) => q(m, `[data-watch="${id}"]`).textContent!;
    expect(row('w1')).toContain('Orders: Check if it is an order');
    expect(q(m, '[data-watch="w1"] [data-today]').textContent).toBe('5 of 5 looks today · 3 dismissed · 1 asked · 1 acted on');
    expect(row('w1')).toContain("Today's limit is reached");
    expect(row('w2')).toContain('Weekend');
    expect(row('w2')).toContain('used all its looks');
    expect(row('w3')).toContain('Nobody can look');
  });
  it('changes a watch, and an old one becomes an order only when the owner says so', async () => {
    const s = withLife();
    s.watches = [watch({ maxPerDay: 5 })];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    expect(q(m, '[data-watch="w1"] .lf-what').textContent).toBe('Asks first: Check homework');
    q(m, '[data-act="edit-watch"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet textarea'));
    expect(m.root.querySelector('.sheet [data-pkg]')).toBeNull();
    expect((q(m, '.sheet textarea') as HTMLTextAreaElement).value).toBe('');
    q(m, '[data-act="job-to-orders"]').click();
    expect((q(m, '.sheet textarea') as HTMLTextAreaElement).value).toBe('Check homework');
    q(m, '[data-act="save-watch"]').click();
    await waitFor(() => calls(s, '/api/watches/w1').length === 1);
    expect(calls(s, '/api/watches/w1')[0]!.body).toMatchObject({ orders: 'Check homework', job: '', keywords: ['homework'], maxPerDay: 5, quietFrom: null, quietTo: null });
    await waitFor(() => !m.root.querySelector('.sheet'));
  });
  it('a phone without the control right can change nothing', async () => {
    const s = withLife({ caps: ['view', 'type'] });
    s.watches = [watch()];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    expect((q(m, '[data-act="edit-watch"]') as HTMLButtonElement).disabled).toBe(true);
  });
  it('says a watch made in chat is waiting for the Android app to pick its app', async () => {
    const s = withLife();
    s.watches = [watch({ package: '', appName: 'School app' })];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    expect(q(m, '[data-watch="w1"]').textContent).toContain('waiting for the Android app');
  });
  it('fills the app of a chat-made watch when exactly one installed app has its name', async () => {
    const s = withLife();
    s.watches = [watch({ package: '', appName: 'School app' })];
    const a = android({ notifFindApps: vi.fn((l: string) => JSON.stringify(a.apps.filter((x: any) => x.label.toLowerCase() === l.toLowerCase()))) });
    const m = await mountList({ server: s, android: a });
    await openWatch(m);
    await waitFor(() => calls(s, '/api/watches/w1').length === 1);
    expect(calls(s, '/api/watches/w1')[0]!.body).toEqual({ package: 'com.school.app', appName: 'School app' });
    await waitFor(() => a.set.mock.calls.some((c: any) => c[0] === '["com.school.app"]'));
    await waitFor(() => !q(m, '[data-watch="w1"]').textContent!.includes('waiting for the Android app'));
  });
  it('keeps the picker when no app or several apps match, and with an old app without the helper', async () => {
    for (const apps of [[], [{ package: 'a', label: 'School app' }, { package: 'b', label: 'School app' }]]) {
      const s = withLife();
      s.watches = [watch({ package: '', appName: 'School app' })];
      const m = await mountList({ server: s, android: android({ notifFindApps: () => JSON.stringify(apps) }) });
      await openWatch(m);
      await sleep(40);
      expect(calls(s, '/api/watches/w1').length).toBe(0);
      expect(q(m, '[data-watch="w1"]').textContent).toContain('waiting for the Android app');
    }
    const s = withLife();
    s.watches = [watch({ package: '', appName: 'School app' })];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    await sleep(40);
    expect(calls(s, '/api/watches/w1').length).toBe(0);
  });
  it('says the Android app is needed in a normal browser, and still shows the list', async () => {
    const s = withLife();
    s.watches = [watch()];
    const m = await mountList({ server: s });
    await openWatch(m);
    expect(q(m, '[data-note="browser"]').textContent).toContain('Android app');
    expect(q(m, '[data-watch="w1"]')).not.toBeNull();
    q(m, '[data-act="add-watch"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet [data-note="browser"]'));
    expect(m.root.querySelector('.sheet [data-pkg]')).toBeNull();
  });
  it('asks for notification access with a button that opens the Android setting', async () => {
    const a = android({ access: { supported: true, granted: false, connected: false } });
    const m = await mountList({ server: withLife(), android: a });
    await openWatch(m);
    expect(q(m, '[data-note="need_access"]')).not.toBeNull();
    q(m, '[data-note="need_access"] [data-act="open-access"]').click();
    expect(a.opened).toHaveBeenCalledTimes(1);
    q(m, '[data-act="add-watch"]').click();
    await waitFor(() => !!m.root.querySelector('.sheet [data-act="open-access"]'));
    expect(m.root.querySelector('.sheet [data-pkg]')).toBeNull();
  });
  it('with the alerts off the app would refuse the picks: it says so and one tap turns them on', async () => {
    const s = withLife();
    const a: any = android({ access: { supported: true, granted: true, connected: true, signedIn: false } });
    a.requestPermission = () => (window as any).potatoNotifyPerm('granted');
    a.enable = vi.fn(() => { a.access.signedIn = true; return true; });
    const m = await mountList({ server: s, android: a });
    await openWatch(m);
    const before = a.set.mock.calls.length;
    q(m, '[data-note="need_alerts"] [data-act="turn-on-alerts"]').click();
    await waitFor(() => !m.root.querySelector('[data-note="need_alerts"]'));
    expect(a.enable).toHaveBeenCalledTimes(1);
    expect(s.callsTo('/api/push/native', 'POST')[0].body).toEqual({ enabled: true });
    expect(a.set.mock.calls.length).toBeGreaterThan(before);
  });
  it('says so when the phone cannot share notifications or the app is too old', async () => {
    const un = await mountList({ server: withLife(), android: android({ access: { supported: false, granted: false, connected: false } }) });
    await openWatch(un);
    expect(q(un, '[data-note="unsupported"]')).not.toBeNull();
    const old = await mountList({ server: withLife(), android: { state() {}, enable() {} } });
    await openWatch(old);
    expect(q(old, '[data-note="old"]').textContent).toContain('Update');
  });
  it('cannot change wake-ups without the control ability, and says why', async () => {
    const s = withLife({ caps: ['watch', 'answer', 'type'] });
    s.watches = [watch()];
    const m = await mountList({ server: s, android: android() });
    await openWatch(m);
    expect(q(m, '[data-state="readonly"]').textContent).toContain('control');
    expect((q(m, '[data-watch="w1"] .switch') as HTMLButtonElement).disabled).toBe(true);
    expect((q(m, '[data-act="add-watch"]') as HTMLButtonElement).disabled).toBe(true);
    expect((q(m, '[data-act="delete-watch"]') as HTMLButtonElement).disabled).toBe(true);
  });
  it('is the only Life screen while Life itself is off', async () => {
    const m = await mountList({ server: withLife({ life: false }), android: android() });
    await waitFor(() => !!m.root.querySelector('[data-tab="life"]'));
    q(m, '[data-tab="life"]').click();
    await waitFor(() => !!m.root.querySelector('.screen.watchscreen'));
  });
});

describe('a question card with Yes / No / Other / Dismiss', () => {
  async function withCard() {
    const s = withLife();
    s.chats.b1 = chat({ bot: s.bots[0], cards: [{ id: 'c1', kind: 'question', action: 'School app rang: homework due Friday. Do it now?', why: '', choices: ['Yes', 'No', 'Other', 'Dismiss'], state: 'open', keepGoing: null, connector: null, login: null, mcpAdd: null, canAlwaysAllow: false }] });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('[data-card="c1"]'));
    return { s, m };
  }
  it('shows four buttons and answers Yes by number', async () => {
    const { s, m } = await withCard();
    expect(qa(m, '[data-card="c1"] .card-actions .btn').map((b) => b.textContent)).toEqual(['Yes', 'No', 'Other', 'Dismiss']);
    qa(m, '[data-card="c1"] .card-actions .btn')[0]!.click();
    await waitFor(() => calls(s, '/cards/c1/answer').length === 1);
    expect(calls(s, '/cards/c1/answer')[0]!.body).toEqual({ answer: '0' });
  });
  it('answers Dismiss without any text', async () => {
    const { s, m } = await withCard();
    qa(m, '[data-card="c1"] .card-actions .btn')[3]!.click();
    await waitFor(() => calls(s, '/cards/c1/answer').length === 1);
    expect(calls(s, '/cards/c1/answer')[0]!.body).toEqual({ answer: '3' });
    expect(calls(s, '/send').length).toBe(0);
  });
  it('opens a text box on Other; Send answers the card and sends the words; Cancel brings the buttons back', async () => {
    const { s, m } = await withCard();
    q(m, '[data-act="other"]').click();
    const ta = q(m, '.card-other') as HTMLTextAreaElement;
    expect(document.activeElement).toBe(ta);
    expect((q(m, '[data-act="other-send"]') as HTMLButtonElement).disabled).toBe(true);
    expect(q(m, '[data-card="c1"] .card-actions').hidden).toBe(true);
    q(m, '[data-act="other-cancel"]').click();
    expect(m.root.querySelector('.card-other')).toBeNull();
    expect(q(m, '[data-card="c1"] .card-actions').hidden).toBe(false);
    q(m, '[data-act="other"]').click();
    type(q(m, '.card-other'), 'Do it tomorrow instead');
    expect((q(m, '[data-act="other-send"]') as HTMLButtonElement).disabled).toBe(false);
    q(m, '[data-act="other-send"]').click();
    await waitFor(() => calls(s, '/cards/c1/answer').length === 1);
    expect(calls(s, '/cards/c1/answer')[0]!.body).toEqual({ answer: '2' });
    await waitFor(() => calls(s, '/send').length === 1);
    expect(calls(s, '/send')[0]!.body).toEqual({ text: 'Do it tomorrow instead' });
  });
});

describe('a wake-up card', () => {
  it("is asked and answered in the group's chat, and Other goes there too", async () => {
    const s = withLife();
    s.me.groups = true;
    s.rooms = [{ id: 'r1', name: 'Weekend', bots: ['Scout'], lastMs: 1, unread: 1, typing: [] }];
    const view = { kind: 'question', why: 'From a School notification.', choices: ['Yes', 'No', 'Other', 'Dismiss'] };
    const line = { id: 'l2', from: { kind: 'bot', id: 'b1', name: 'Scout' }, text: 'Shall I plan this?', at: 2, card: { id: 'c1', view } };
    const note = { id: 'l0', from: { kind: 'bot', id: 'b1', name: 'Scout' }, text: 'School: Scout is working on your orders.', at: 1, hop: 255 };
    const answered = { id: 'l1', hop: 255, from: { kind: 'bot', id: 'b1', name: 'Scout' }, text: 'An older one?', at: 1, card: { id: 'c0', view: { ...view, answer: 'choice:1' } } };
    s.roomData.r1 = { room: { id: 'r1', name: 'Weekend', bots: ['Scout'] }, lines: [note, answered, line], typing: [], cards: [{ bot: 'b1', card: { id: 'c1', kind: 'question', action: 'Shall I plan this?', why: view.why, choices: view.choices, state: 'open', createdMs: 2 } }] };
    const m = await mountList({ server: s, android: android() });
    await waitFor(() => !!m.root.querySelector('[data-id="r1"], [data-room="r1"]'));
    q(m, '[data-id="r1"], [data-room="r1"]').click();
    await waitFor(() => !!m.root.querySelector('[data-id="l2"] .card-actions'));
    expect(q(m, '[data-id="l0"]').className).toContain('note');
    expect(q(m, '[data-id="l1"]').textContent).toContain('No');
    expect(q(m, '[data-id="l1"]').querySelector('.card-actions')).toBeNull();
    q(m, '[data-id="l2"] [data-act="other"]').click();
    type(q(m, '.card-other'), 'ask me tonight');
    q(m, '[data-act="other-send"]').click();
    await waitFor(() => calls(s, '/api/rooms/r1/send').length === 1);
    expect(calls(s, '/api/bots/b1/cards/c1/answer')[0]!.body).toEqual({ answer: '2' });
    expect(calls(s, '/api/rooms/r1/send')[0]!.body).toEqual({ text: 'ask me tonight' });
    expect(calls(s, '/api/bots/b1/send').length).toBe(0);
  });
  it('shows the app and the to-do, and the four words in the phone language, answering by number', async () => {
    const s = withLife();
    s.chats.b1 = chat({ bot: s.bots[0], cards: [{ id: 'c1', kind: 'question', action: 'Do it?', why: '', choices: ['Yes', 'No', 'Other', 'Dismiss'], state: 'open', keepGoing: null, connector: null, login: null, mcpAdd: null, canAlwaysAllow: false, wake: { app: 'School app', todo: 'Homework due Friday', notebook: 'School' } }] });
    const m = await mountList({ server: s, lang: 'zh-TW' });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('[data-wake]'));
    expect(q(m, '[data-wake]').textContent).toBe('School app · School');
    expect(qa(m, '[data-card="c1"] .card-actions .btn').map((b) => b.textContent)).toEqual(['是', '否', '其他', '略過']);
    qa(m, '[data-card="c1"] .card-actions .btn')[1]!.click();
    await waitFor(() => calls(s, '/cards/c1/answer').length === 1);
    expect(calls(s, '/cards/c1/answer')[0]!.body).toEqual({ answer: '1' });
  });
});

describe('Traditional Chinese', () => {
  it('shows the Life screens in zh-TW', async () => {
    const s = withLife();
    s.watches = [watch()];
    const m = await mountList({ server: s, lang: 'zh-TW', android: android() });
    await waitFor(() => !!m.root.querySelector('[data-tab="life"]'));
    expect(q(m, '[data-tab="life"]').getAttribute('aria-label')).toBe('筆記');
    q(m, '[data-tab="life"]').click();
    await waitFor(() => qa(m, '[data-notebook]').length === 3);
    expect(q(m, '.bar-title h1').textContent).toBe('筆記');
    expect(q(m, '[data-notebook="school"]').textContent).toContain('2 項待辦');
    q(m, '[data-act="wake"]').click();
    await waitFor(() => !!m.root.querySelector('[data-watch]'));
    expect(q(m, '.bar-title h1').textContent).toBe('留意');
    expect(q(m, '[data-watch="w1"]').textContent).toContain('今天看了 1/5 次');
    q(m, '[data-act="back"]').click();
    await waitFor(() => qa(m, '[data-notebook]').length === 3);
    q(m, '[data-notebook="school"]').click();
    await waitFor(() => !!m.root.querySelector('.screen.notebook .lf-item'));
    expect(m.root.querySelector('.screen.notebook')!.textContent).toContain('待辦');
    expect(q(m, '[data-act="add-people"]').textContent).toBe('新增人物');
  });
});
