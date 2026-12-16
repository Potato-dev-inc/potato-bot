// @vitest-environment jsdom
// Workflows inside the Routines tab (Labs): a row with the check's chips, a practice run that shows its coverage, Switch on that
// asks first and lists what the workflow may do, and the runs below with a Stop. Fake data only.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { fakeRoutinesTransport } from '../../../lib/potato-routines';
import { fakeTrashTransport } from '../../../lib/potato-trash';
import { fakeWorkflowsTransport, type RunView, type WorkflowRow } from '../../../lib/potato-workflows';
import { RoutinesTab } from './RoutinesTab';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const shop: WorkflowRow = {
  folder: 'new-order',
  hash: 'abc',
  name: 'New order or question',
  on: false,
  live: false,
  changed: false,
  nodes: 8,
  sends: 1,
  sites: ['seller.shopee.tw'],
  calls: [],
  starts: ['watch Shopee Seller'],
  running: 0,
  errors: [],
};
const openRun: RunView = {
  id: 'r-1',
  folder: 'new-order',
  name: 'New order or question',
  state: 'needs you',
  startedMs: 1,
  start: 'watch Shopee Seller',
  steps: [{ node: 'What is it', label: 'Question', at: 2, cost: 'AI' }],
  current: { node: 'Send reply', kind: 'send', card: { id: 'card-1', text: 'It arrives Thursday.', choices: ['Send', 'Not now'], kind: 'send' }, waitUntilMs: null },
  next: ['Wait for the buyer'],
  loops: [],
  cost: { ai: 2, cents: 3, minutes: 0 },
  ended: null,
};

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const flush = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));
async function render(rows: WorkflowRow[] = [shop], runs: RunView[] = []) {
  const fake = fakeWorkflowsTransport(rows, runs);
  await act(async () => {
    root.render(<RoutinesTab bot={{ id: 'mochi', name: 'Mochi' }} transport={fakeRoutinesTransport()} trash={fakeTrashTransport()} workflows={fake.transport} />);
  });
  await flush();
  return fake;
}
const button = (label: string) => [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === label)!;
const click = async (label: string) => {
  await act(async () => button(label).click());
  await flush();
};

describe('workflows in the Routines tab', () => {
  it('shows a row with the chips the check computed, and nothing when there are no workflows', async () => {
    await render([]);
    expect(host.querySelector('.ck-potato-workflows')).toBeNull();
    act(() => root.unmount());
    root = createRoot(host);
    await render();
    const row = host.querySelector('.ck-potato-workflows li')!;
    expect(row.textContent).toContain('New order or question');
    expect(row.textContent).toContain('1 Send, gated');
    expect(row.textContent).toContain('Sites: 1');
    expect(row.textContent).toContain('Off');
  });

  it('Practice run shows how many arrows were tried and what it would send', async () => {
    const fake = await render();
    await click('Practice run');
    expect(fake.calls).toContain('practice new-order');
    expect(host.textContent).toContain('Practice 11 of 13');
    expect(host.textContent).toContain('would send at Send reply');
    expect(host.textContent).toContain('Nothing was sent');
  });

  it('Switch on asks first, lists what it may do, and only then calls the switch', async () => {
    const fake = await render();
    await click('Switch on');
    expect(fake.calls.filter((c) => c.startsWith('switch'))).toEqual([]);
    expect(host.textContent).toContain('Switch on New order or question?');
    expect(host.textContent).toContain('Send 1 message(s). Each one waits for your tap on the real text.');
    expect(host.textContent).toContain('seller.shopee.tw');
    await click('Cancel');
    expect(fake.calls.filter((c) => c.startsWith('switch'))).toEqual([]);
    await click('Switch on');
    await click('Yes, switch on');
    expect(fake.calls).toContain('switch new-order on abc');
    expect(host.querySelector('.ck-potato-workflows li')!.textContent).toContain('On');
    expect(button('Run now')).toBeTruthy();
  });

  it('Delete asks first, names the workflow, and only then removes it', async () => {
    const fake = await render();
    await click('Delete');
    expect(host.textContent).toContain('Delete New order or question?');
    expect(fake.calls.filter((c) => c.startsWith('remove'))).toEqual([]);
    await click('Cancel');
    await click('Delete');
    await click('Yes, delete');
    expect(fake.calls).toContain('remove new-order');
    expect(host.querySelector('.ck-potato-workflows li')).toBeNull();
  });

  it('lists the runs with their state and Stop ends one', async () => {
    const fake = await render([{ ...shop, on: true, live: true }], [openRun]);
    const run = host.querySelector('[data-run-state="needs you"]')!;
    expect(run.textContent).toContain('Needs you');
    expect(run.textContent).toContain('Send reply');
    await click('Stop');
    expect(fake.calls).toContain('stop r-1');
    expect(host.querySelector('[data-run-state="stopped"]')).not.toBeNull();
  });
});
