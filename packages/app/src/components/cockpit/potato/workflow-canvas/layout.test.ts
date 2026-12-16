import { describe, expect, it } from 'vitest';
import type { Graph, GraphNode } from '../../../../lib/potato-workflows';
import { layout } from './layout';

const node = (name: string, kind: string, who: string | null, arrows: [string, string, [number, string]?][]): GraphNode => ({
  name, kind, who, until: null, calls: null, reads: [], fills: [], hint: '',
  arrows: arrows.map(([label, target, lim]) => ({ label, target, limit: lim ? { max: lim[0], then: lim[1] } : null })),
});
const front = { name: 'Shop', version: 1, starts: ['watch Shopee Seller'], sites: ['seller.shopee.tw'], runsPerDay: 1, nodesPerRun: 1, aiCallsPerRun: 1, computerMinutesPerRun: 1, centsPerRun: null, skippedCheckFails: false, postOnce: false };

// The shop workflow of the mock (b), same shape as fixtures/new-order-or-question.md.
const shop: Graph = {
  front,
  nodes: [
    node('What is it', 'decide', 'Mochi, small model', [['Order', 'Open the order'], ['Question', 'Draft a reply'], ['Ad', 'Done'], ['none of these', 'Ask to take over']]),
    node('Open the order', 'computer', 'Mochi', [['done', 'Update the card'], ['could not', 'Ask to take over']]),
    node('Draft a reply', 'job', 'Mochi, small model', [['done', 'Send reply']]),
    node('Send reply', 'send', null, [['sent', 'Wait for the buyer'], ['not now', 'Update the card']]),
    node('Wait for the buyer', 'wait', null, [['happened', 'Is the buyer happy'], ['timed out', 'Update the card']]),
    node('Is the buyer happy', 'decide', 'Mochi, small model', [['Yes', 'Update the card'], ['Still asking', 'Draft a reply', [3, 'Ask to take over']], ['none of these', 'Ask to take over']]),
    node('Ask to take over', 'ask', null, [['I will answer', 'Update the card']]),
    node('Update the card', 'job', 'Mochi, small model', [['done', 'Done']]),
    node('Done', 'done', null, []),
  ],
};

describe('workflow canvas layout', () => {
  it('puts steps in lanes and columns, You first', () => {
    const l = layout(shop);
    expect(l.lanes.map((x) => x.name)).toEqual(['You', 'Mochi', 'Its computer']);
    const pair = Object.fromEntries(l.nodes.map((n) => [n.name, `${n.lane}/${n.col}`]));
    expect(pair).toMatchSnapshot();
    expect(pair['Open the order']).toBe('Its computer/2');
    expect(pair['Send reply']).toBe('You/3');
  });

  it('draws a counted arrow as a loop and its after-limit arrow as after', () => {
    const l = layout(shop);
    const loop = l.edges.find((e) => e.kind === 'loop')!;
    expect(loop).toMatchObject({ from: 'Is the buyer happy', to: 'Draft a reply', label: 'Still asking, at most 3' });
    expect(l.edges.find((e) => e.kind === 'after')).toMatchObject({ to: 'Ask to take over', label: 'after 3' });
    expect(l.starts).toHaveLength(1);
  });

  it('gives the same picture for the same input and survives an unbounded cycle', () => {
    expect(layout(shop)).toEqual(layout(structuredClone(shop)));
    const cyc: Graph = { front, nodes: [node('A', 'job', 'Bot', [['x', 'B']]), node('B', 'job', 'Bot', [['y', 'A']])] };
    expect(layout(cyc).nodes).toHaveLength(2);
  });

  it('lays out 300 steps in under 50 ms', () => {
    const big: Graph = { front, nodes: Array.from({ length: 300 }, (_, i) => node(`S${i}`, i === 299 ? 'done' : 'job', i % 3 ? 'Bot' : 'Cat', i === 299 ? [] : [['next', `S${i + 1}`], ...(i % 7 === 6 ? ([['again', `S${i - 3}`, [2, `S${i + 1}`]]] as [string, string, [number, string]][]) : [])])) };
    layout(big);
    const t = performance.now();
    layout(big);
    expect(performance.now() - t).toBeLessThan(50);
  });
});
