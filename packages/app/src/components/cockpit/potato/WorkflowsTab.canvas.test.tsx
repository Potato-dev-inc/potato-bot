// @vitest-environment jsdom
// The workflow canvas, opened from a row of the Workflows list (through RoutinesTab, fake transport, fake data): it draws the
// steps, a loop arrow with no limit shows its error on the step and turns Save off, a limit turns it on, Save sends the hash that
// was opened, and a "calls" step opens the other workflow with a breadcrumb.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { fakeRoutinesTransport } from '../../../lib/potato-routines';
import { fakeTrashTransport } from '../../../lib/potato-trash';
import { fakeWorkflowsTransport, type Graph, type GraphNode, type WorkflowRow } from '../../../lib/potato-workflows';
import { RoutinesTab } from './RoutinesTab';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const node = (name: string, kind: string, arrows: [string, string][], calls: string | null = null): GraphNode => ({
  name, kind, who: ['job', 'decide'].includes(kind) ? 'Mochi, small model' : null, until: null, calls, reads: [], fills: [], hint: '',
  arrows: arrows.map(([label, target]) => ({ label, target })),
});
const front = { name: 'Ship a change', version: 1, starts: ['you ask'], sites: [], runsPerDay: 5, nodesPerRun: 20, aiCallsPerRun: 10, computerMinutesPerRun: 1, centsPerRun: null, skippedCheckFails: false, postOnce: false };
const ship: Graph = { front, nodes: [node('Build it', 'job', [['built', 'Review it']]), node('Review it', 'job', [['ok', 'Start a new change']]), node('Start a new change', 'call', [['done', 'Done']], 'child'), node('Done', 'done', [])] };
const child: Graph = { front: { ...front, name: 'Start a new change' }, nodes: [node('Plan', 'job', [['done', 'Done']]), node('Done', 'done', [])] };
const row: WorkflowRow = { folder: 'ship', hash: 'abc', name: 'Ship a change', on: false, live: false, changed: false, nodes: 4, sends: 0, sites: [], calls: ['child'], starts: ['you ask'], running: 1, errors: [] };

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

const wait = (ms: number) => act(async () => void (await new Promise((resolve) => setTimeout(resolve, ms))));
const button = (label: string) => [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === label)!;
const click = async (el: Element | undefined) => {
  await act(async () => void el!.dispatchEvent(new MouseEvent('click', { bubbles: true })));
  await wait(0);
};

describe('workflow canvas', () => {
  it('draws steps, flags a loop with no limit, saves with the opened hash, and opens a called workflow', async () => {
    const fake = fakeWorkflowsTransport([row], [], { untried: ['Build it -> built: Review it'] }, { ship, child });
    await act(async () => {
      root.render(<RoutinesTab bot={{ id: 'mochi', name: 'Mochi' }} transport={fakeRoutinesTransport()} trash={fakeTrashTransport()} workflows={fake.transport} />);
    });
    await wait(0);
    await click(button('Open drawing'));
    expect(host.querySelectorAll('[data-node]')).toHaveLength(4);
    expect(host.querySelector('.wfc-count')!.textContent).toContain('4 steps');
    expect(button('Save').disabled).toBe(true);

    // a practice run: the arrow it did not try is drawn faint
    await click(button('Practice run'));
    expect(host.querySelectorAll('.wfc-edge[data-faint]')).toHaveLength(1);
    expect(host.textContent).toContain('1 arrows not tried');

    // an arrow back to the first step, with no limit
    await click(host.querySelector('[data-node="Review it"]')!);
    await click(button('Add arrow'));
    await wait(450);
    expect(host.querySelector('[data-node="Review it"]')!.getAttribute('data-error')).toBe('true');
    expect(host.querySelector('[data-node="Review it"]')!.getAttribute('aria-label')).toContain('closes a loop with no limit');
    expect(button('Save').disabled).toBe(true);

    // give it a limit
    await click(host.querySelector<HTMLInputElement>('.wfc-arrow-row:last-child input[type="checkbox"]')!);
    await wait(450);
    expect(host.querySelector('[data-node="Review it"]')!.getAttribute('data-error')).toBeNull();
    expect(button('Save').disabled).toBe(false);

    await click(button('Save'));
    expect(host.textContent).toContain('This stops 1 running runs.');
    await click(button('Yes, save'));
    // the Delete key on a step asks first
    await act(async () => host.querySelector('[data-node="Done"]')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true })));
    expect(host.textContent).toContain('Delete the step Done?');
    await click(button('Keep it'));
    expect(host.querySelectorAll('[data-node]')).toHaveLength(4);
    expect(fake.calls).toContain('saveGraph ship h1');

    // a call step opens the other workflow; the breadcrumb says where you are, Back returns
    await act(async () => host.querySelector('[data-node="Start a new change"]')!.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })));
    await wait(0);
    expect(host.querySelector('.wfc-crumbs')!.textContent).toContain('Ship a change > ');
    expect(host.querySelectorAll('[data-node]')).toHaveLength(2);
    await click(button('Back'));
    expect(host.querySelectorAll('[data-node]')).toHaveLength(4);
  });
});
