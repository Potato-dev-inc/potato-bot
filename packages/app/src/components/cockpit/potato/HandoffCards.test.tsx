// @vitest-environment jsdom
// The handoff cards: what shows when, the exact answers each button sends, hostile text, paging and errors.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { fakeHandoffTransport, type FakeHandoff, type HandoffJob } from '../../../lib/potato-handoff';
import { buttonByText, byLabel, click, hasText, pickOption, settle, typeInto } from '../../settings/test-utils';
import { FOLD_AT, HandoffCards } from './HandoffCards';

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const BOTS = [
  { id: 'fish', name: 'Fish' },
  { id: 'potato', name: 'Potato' },
  { id: 'mochi', name: 'Mochi' },
  { id: 'old', name: 'Old one', archived: true },
];

const job = (over: Partial<HandoffJob> = {}): HandoffJob => ({
  id: 'j1',
  connId: 'c1',
  connName: 'Claude Code',
  kind: 'job',
  title: 'Tidy the notes',
  goal: 'Sort my notes by week.',
  links: [],
  roles: [],
  status: 'waiting',
  createdAt: 1,
  updatedAt: 1,
  talk: [],
  ...over,
});

async function mount(jobs: HandoffJob[], on = true, fake: FakeHandoff = fakeHandoffTransport({ jobs })) {
  await act(async () => root.render(<HandoffCards bots={BOTS} transport={fake} on={on} />));
  await settle(3);
  return fake;
}
const select = () => host.querySelector('select') as HTMLSelectElement;
const textarea = () => host.querySelector('textarea') as HTMLTextAreaElement;

describe('HandoffCards', () => {
  it('draws nothing while off, while there is nothing to show, and before the first read', async () => {
    await mount([job()], false);
    expect(host.innerHTML).toBe('');
    await mount([job({ status: 'done' }), job({ id: 'j2', status: 'declined' })], true);
    expect(host.innerHTML).toBe('');
    const slow = fakeHandoffTransport({ jobs: [job()] });
    slow.jobs = () => new Promise(() => {});
    await mount([], true, slow);
    expect(host.innerHTML).toBe('');
  });

  it('shows a waiting job as plain text and keeps Accept off until a bot is picked', async () => {
    await mount([job({ goal: 'Sort my notes by week.', doneSoFar: 'Read them.', left: 'Group them.', deadline: 'Friday', links: ['https://example.com/a'] })]);
    expect(hasText(host, 'Claude Code wants to hand you a job')).toBe(true);
    for (const text of ['Tidy the notes', 'Sort my notes by week.', 'Read them.', 'Group them.', 'Friday', 'https://example.com/a', 'The bot gets no tools, files or memory for this job. It can only think and write.']) expect(hasText(host, text)).toBe(true);
    expect(host.querySelector('a')).toBeNull();
    expect(buttonByText(host, 'Accept')?.disabled).toBe(true);
    expect([...select().options].map((o) => o.textContent)).toEqual(['Pick a helper…', 'Fish', 'Potato', 'Mochi']);
    await pickOption(select(), 'potato');
    expect(buttonByText(host, 'Accept')?.disabled).toBe(false);
  });

  it('preselects the suggested bot and sends the accept as asked', async () => {
    const fake = await mount([job({ suggestedBot: 'fish' })]);
    expect(select().value).toBe('fish');
    await click(buttonByText(host, 'Accept'));
    expect(fake.answers).toEqual([{ id: 'j1', answer: { kind: 'accept', bot: 'fish' } }]);
  });

  it('ignores a suggested bot that is not one of the owner bots', async () => {
    await mount([job({ suggestedBot: 'gone' })]);
    expect(select().value).toBe('');
  });

  it('Change makes the text editable and sends changes; Cancel goes back', async () => {
    const fake = await mount([job({ doneSoFar: 'Read them.' })]);
    await pickOption(select(), 'mochi');
    await click(buttonByText(host, 'Change'));
    expect(buttonByText(host, 'Accept')).toBeUndefined();
    await typeInto(host.querySelector('input[maxlength="200"]') as HTMLInputElement, 'Tidy the notes now');
    const [goal, done, left] = [...host.querySelectorAll('textarea')];
    await typeInto(goal!, 'Sort them by day.');
    await typeInto(done!, '');
    await typeInto(left!, 'Everything.');
    await click(buttonByText(host, 'Cancel'));
    expect(buttonByText(host, 'Accept')).toBeDefined();
    await click(buttonByText(host, 'Change'));
    // what was typed is still there
    expect((host.querySelector('input[maxlength="200"]') as HTMLInputElement).value).toBe('Tidy the notes now');
    await click(buttonByText(host, 'Accept changed job'));
    expect(fake.answers).toEqual([{ id: 'j1', answer: { kind: 'accept', bot: 'mochi', changes: { title: 'Tidy the notes now', goal: 'Sort them by day.', left: 'Everything.' } } }]);
  });

  it('refuses a changed job with an empty title', async () => {
    await mount([job({ suggestedBot: 'fish' })]);
    await click(buttonByText(host, 'Change'));
    await typeInto(host.querySelector('input[maxlength="200"]') as HTMLInputElement, '   ');
    expect(buttonByText(host, 'Accept changed job')?.disabled).toBe(true);
  });

  it('No sends no', async () => {
    const fake = await mount([job()]);
    await click(buttonByText(host, 'No'));
    expect(fake.answers).toEqual([{ id: 'j1', answer: { kind: 'no' } }]);
  });

  it('a group job: name, roles as text, 2 to 10 bots, who does it', async () => {
    const fake = await mount([job({ kind: 'group', groupName: 'Trip', roles: ['planner', 'checker'], suggestedBot: 'fish' })]);
    expect(hasText(host, 'Claude Code asks you to start a group for a job')).toBe(true);
    expect(hasText(host, 'planner')).toBe(true);
    expect(hasText(host, 'checker')).toBe(true);
    const group = host.querySelector('input[maxlength="60"]') as HTMLInputElement;
    expect(group.value).toBe('Trip');
    const boxes = [...host.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];
    expect(boxes).toHaveLength(3);
    // nobody picked: nobody can do it
    expect([...select().options].map((o) => o.value)).toEqual(['']);
    expect(buttonByText(host, 'Accept')?.disabled).toBe(true);
    await click(boxes[0]!);
    expect(buttonByText(host, 'Accept')?.disabled).toBe(true);
    await click(boxes[2]!);
    await pickOption(select(), 'mochi');
    await typeInto(group, ' Trip plan ');
    expect(buttonByText(host, 'Accept')?.disabled).toBe(false);
    await click(buttonByText(host, 'Accept'));
    expect(fake.answers).toEqual([{ id: 'j1', answer: { kind: 'accept', bot: 'mochi', bots: ['fish', 'mochi'], groupName: 'Trip plan' } }]);
  });

  it('a group job needs a name, and the first ticked bot does it until it is unticked', async () => {
    await mount([job({ kind: 'group' })]);
    const boxes = [...host.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')];
    await click(boxes[0]!);
    await click(boxes[1]!);
    await pickOption(select(), 'fish');
    expect(buttonByText(host, 'Accept')?.disabled).toBe(true);
    await typeInto(host.querySelector('input[maxlength="60"]') as HTMLInputElement, 'Plan');
    expect(buttonByText(host, 'Accept')?.disabled).toBe(false);
    await click(boxes[0]!);
    expect(select().value).toBe('potato');
    expect(buttonByText(host, 'Accept')?.disabled).toBe(true);
  });

  it('a question for the owner: Send answer and Stop job', async () => {
    const fake = await mount([job({ status: 'needs_owner', botName: 'Fish', talk: [{ who: 'bot', text: 'OWNER: May I spend $5?', at: 1 }] })]);
    expect(hasText(host, 'May I spend $5?')).toBe(true);
    expect(hasText(host, 'OWNER:')).toBe(false);
    expect(hasText(host, 'Your answer may show up in the result.')).toBe(true);
    expect(buttonByText(host, 'Send answer')?.disabled).toBe(true);
    await typeInto(textarea(), ' Yes, five. ');
    await click(buttonByText(host, 'Send answer'));
    await click(buttonByText(host, 'Stop job'));
    expect(fake.answers).toEqual([
      { id: 'j1', answer: { kind: 'reply', text: 'Yes, five.' } },
      { id: 'j1', answer: { kind: 'no' } },
    ]);
  });

  it('review shows exactly the outgoing text and Send it / Keep it here', async () => {
    const outgoing = { kind: 'result' as const, text: '  Line one\n\nLine <b>two</b>  ' };
    const fake = await mount([job({ status: 'review', botName: 'Fish', outgoing })]);
    expect(hasText(host, 'This leaves your computer and goes to Claude Code.')).toBe(true);
    const shown = host.querySelector('.ck-potato-handoff-outgoing') as HTMLElement;
    expect(shown.textContent).toBe(outgoing.text);
    expect(shown.querySelector('b')).toBeNull();
    await click(buttonByText(host, 'Send it'));
    await click(buttonByText(host, 'Keep it here'));
    expect(fake.answers.map((a) => a.answer)).toEqual([{ kind: 'share' }, { kind: 'keep' }]);
  });

  it('a stopped job shows its reason; Try again accepts again with the same bot; Dismiss closes it', async () => {
    const fake = await mount([job({ status: 'stopped', reason: 'The bot ran out of time.', botId: 'potato' })]);
    expect(hasText(host, 'The bot ran out of time.')).toBe(true);
    await click(buttonByText(host, 'Try again'));
    expect(fake.answers).toEqual([{ id: 'j1', answer: { kind: 'accept', bot: 'potato' } }]);
    await click(buttonByText(host, 'Dismiss'));
    expect(fake.answers[1]).toEqual({ id: 'j1', answer: { kind: 'no' } });
  });

  it('a newer job never takes the place of the card on screen', async () => {
    const fake = await mount([job({ id: 'a', title: 'First one' })]);
    fake.jobList.unshift(job({ id: 'b', title: 'Newer one' }));
    await act(async () => fake.changed());
    expect(hasText(host, '2 of 2')).toBe(true);
    expect(hasText(host, 'First one')).toBe(true);
    expect(hasText(host, 'Newer one')).toBe(false);
  });

  it('a closed job has no card,r and a stopped one comes after the jobs that wait', async () => {
    await mount([job({ id: 'a', status: 'stopped', reason: 'You kept it.', closed: true }), job({ id: 'b', status: 'stopped', title: 'Old one', reason: 'x' }), job({ id: 'c', title: 'New one' })]);
    expect(hasText(host, '1 of 2')).toBe(true);
    expect(hasText(host, 'New one')).toBe(true);
    expect(hasText(host, 'Old one')).toBe(false);
  });

  it('a stopped job that never had a bot has no Try again', async () => {
    await mount([job({ status: 'stopped', reason: 'The connection was removed.' })]);
    expect(buttonByText(host, 'Try again')).toBeUndefined();
    expect(buttonByText(host, 'Dismiss')).toBeDefined();
  });

  it('a job being worked on is one quiet line with Stop', async () => {
    const fake = await mount([job({ status: 'working', botName: 'Fish' }), job({ id: 'j2', status: 'question', title: 'Other' })]);
    expect(host.querySelector('section')).toBeNull();
    expect(hasText(host, 'Claude Code: Tidy the notes')).toBe(true);
    expect(hasText(host, 'Fish is working')).toBe(true);
    expect(hasText(host, 'waiting for Claude Code to answer')).toBe(true);
    await click(byLabel(host, 'Stop Tidy the notes'));
    expect(fake.answers).toEqual([{ id: 'j1', answer: { kind: 'no' } }]);
  });

  it('renders hostile text as text only, and folds a very long goal', async () => {
    const hostile = '<img src=x onerror="alert(1)"> [click](https://evil.example) <script>alert(2)</script>';
    const long = 'x'.repeat(20_000);
    await mount([job({ title: hostile, goal: long, doneSoFar: hostile, left: hostile, deadline: hostile, links: ['javascript:alert(3)', hostile], status: 'waiting' })]);
    expect(host.querySelector('img, a, script, iframe')).toBeNull();
    expect(host.textContent).toContain(hostile);
    expect(host.textContent).not.toContain(long);
    expect(host.textContent).toContain('x'.repeat(FOLD_AT));
    await click(buttonByText(host, 'Show all'));
    expect(host.textContent).toContain(long);
    expect(host.querySelector('img, a, script, iframe')).toBeNull();
    await click(buttonByText(host, 'Show less'));
    expect(host.textContent).not.toContain(long);
  });

  it('renders hostile outgoing text and question text as text only', async () => {
    const hostile = '<img src=x onerror=alert(1)> [a](https://evil.example)';
    await mount([job({ status: 'review', outgoing: { kind: 'question', text: hostile }, connName: hostile }), job({ id: 'j2', status: 'needs_owner', talk: [{ who: 'bot', text: hostile, at: 1 }] })]);
    expect(host.querySelector('img, a')).toBeNull();
    await click(byLabel(host, 'Next job'));
    expect(host.querySelector('img, a')).toBeNull();
    expect(host.textContent).toContain(hostile);
  });

  it('pages through several cards with "1 of 3"', async () => {
    await mount([job({ id: 'a', title: 'First' }), job({ id: 'b', title: 'Second' }), job({ id: 'c', status: 'review', title: 'Third', outgoing: { kind: 'result', text: 'done' } })]);
    expect(hasText(host, '1 of 3')).toBe(true);
    expect(hasText(host, 'First')).toBe(true);
    await click(byLabel(host, 'Next job'));
    expect(hasText(host, '2 of 3')).toBe(true);
    expect(hasText(host, 'Second')).toBe(true);
    await click(byLabel(host, 'Next job'));
    expect(hasText(host, '3 of 3')).toBe(true);
    await click(byLabel(host, 'Next job'));
    expect(hasText(host, '1 of 3')).toBe(true);
    await click(byLabel(host, 'Previous job'));
    expect(hasText(host, '3 of 3')).toBe(true);
  });

  it('has no pager for one card', async () => {
    await mount([job()]);
    expect(byLabel(host, 'Next job')).toBeNull();
  });

  it('shows the app sentence of a failed answer in the card and keeps the buttons', async () => {
    const fake = fakeHandoffTransport({ jobs: [job({ suggestedBot: 'fish' })] });
    await mount([], true, fake);
    fake.failNext('answer', 'NOT_FOUND: That job is gone.');
    await click(buttonByText(host, 'Accept'));
    expect(host.querySelector('[role="alert"]')?.textContent).toBe('That job is gone.');
    expect(buttonByText(host, 'Accept')?.disabled).toBe(false);
  });

  it('disables every button while a call runs', async () => {
    const fake = fakeHandoffTransport({ jobs: [job({ suggestedBot: 'fish' })] });
    let finish: () => void = () => {};
    fake.answer = () => new Promise((r) => (finish = () => r(job())));
    await mount([], true, fake);
    await click(buttonByText(host, 'Accept'));
    for (const name of ['Accept', 'Change', 'No']) expect(buttonByText(host, name)?.disabled).toBe(true);
    expect(select().disabled).toBe(true);
    await act(async () => finish());
    expect(buttonByText(host, 'Accept')?.disabled).toBe(false);
  });

  it('reads again when the app says the jobs changed', async () => {
    const fake = await mount([job()]);
    fake.jobList = [job({ id: 'j9', title: 'A newer one' })];
    await act(async () => fake.changed());
    await settle(3);
    expect(hasText(host, 'A newer one')).toBe(true);
    expect(hasText(host, 'Tidy the notes')).toBe(false);
  });

  it('never takes focus', async () => {
    const before = document.activeElement;
    await mount([job({ suggestedBot: 'fish' })]);
    expect(document.activeElement).toBe(before);
  });
});
