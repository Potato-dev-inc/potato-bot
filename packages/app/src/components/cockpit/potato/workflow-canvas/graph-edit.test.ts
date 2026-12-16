import { describe, expect, it } from 'vitest';
import type { Graph } from '../../../../lib/potato-workflows';
import { addNode, removeNode, renameNode, setArrow } from './graph-edit';

const n = (name: string, kind: string, arrows: Graph['nodes'][number]['arrows']) => ({ name, kind, who: 'Bot', until: null, calls: null, reads: [], fills: [], hint: '', arrows });
const g: Graph = {
  front: { name: 'T', version: 1, starts: [], sites: [], runsPerDay: 1, nodesPerRun: 1, aiCallsPerRun: 1, computerMinutesPerRun: 1, centsPerRun: null, skippedCheckFails: false, postOnce: false },
  nodes: [n('A', 'job', [{ label: 'go', target: 'B' }]), n('B', 'job', [{ label: 'again', target: 'A', limit: { max: 2, then: 'C' } }]), n('C', 'done', [])],
};

describe('graph edits', () => {
  it('rename rewrites arrows and the after-limit target', () => {
    const r = renameNode(g, 'C', 'The end')!;
    expect(r.nodes[1].arrows[0].limit?.then).toBe('The end');
    const r2 = renameNode(g, 'A', 'First')!;
    expect(r2.nodes[0].name).toBe('First');
    expect(r2.nodes[1].arrows[0].target).toBe('First');
    expect(renameNode(g, 'A', 'B')).toBeNull();
  });

  it('remove leaves dangling arrows for the check to name', () => {
    const r = removeNode(g, 'B');
    expect(r.nodes.map((x) => x.name)).toEqual(['A', 'C']);
    expect(r.nodes[0].arrows[0].target).toBe('B');
  });

  it('adds a step after the selected one with a unique name, and sets or adds an arrow', () => {
    const a = addNode(g, 'wait', 'A');
    expect(a.graph.nodes[1].name).toBe('New wait');
    expect(a.graph.nodes[1].until).toContain('at most');
    expect(addNode(a.graph, 'wait').name).toBe('New wait 2');
    const s = setArrow(g, 'A', 1, { label: 'also', target: 'C' });
    expect(s.nodes[0].arrows).toHaveLength(2);
    expect(g.nodes[0].arrows).toHaveLength(1);
  });
});
