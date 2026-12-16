// Edits to the graph as plain data. Nothing here checks the workflow: Rust does (write, parse, validate) on every change.
// A removed step leaves dangling arrows on purpose; the check names them.
import type { Graph, GraphArrow, GraphFront, GraphNode } from '../../../../lib/potato-workflows';

export const KINDS = ['decide', 'job', 'check', 'ask', 'wait', 'computer', 'send', 'call', 'done'] as const;

const upd = (g: Graph, name: string, f: (n: GraphNode) => GraphNode): Graph => ({ ...g, nodes: g.nodes.map((n) => (n.name === name ? f(n) : n)) });

export function newName(g: Graph, kind: string): string {
  const base = `New ${kind}`;
  let name = base;
  for (let i = 2; g.nodes.some((n) => n.name === name); i += 1) name = `${base} ${i}`;
  return name;
}

/** A blank step of a kind, with the lines that kind needs, put after `after` (or last). */
export function addNode(g: Graph, kind: string, after?: string | null): { graph: Graph; name: string } {
  const name = newName(g, kind);
  const node: GraphNode = {
    name, kind,
    who: ['decide', 'job', 'check', 'computer'].includes(kind) ? 'Helper' : null,
    until: kind === 'wait' ? 'something happens, at most 1 hour' : null,
    calls: null, reads: [], fills: [], hint: '', arrows: [],
  };
  const at = after ? g.nodes.findIndex((n) => n.name === after) : -1;
  const nodes = [...g.nodes];
  nodes.splice(at < 0 ? nodes.length : at + 1, 0, node);
  return { graph: { ...g, nodes }, name };
}

/** Renames a step and every arrow (and "then") that points at it. Returns null when the name is empty or taken. */
export function renameNode(g: Graph, from: string, to: string): Graph | null {
  if (!to.trim() || (to !== from && g.nodes.some((n) => n.name === to))) return null;
  const re = (t: string) => (t === from ? to : t);
  return {
    ...g,
    nodes: g.nodes.map((n) => ({
      ...n,
      name: re(n.name),
      arrows: n.arrows.map((a) => ({ ...a, target: re(a.target), limit: a.limit ? { ...a.limit, then: re(a.limit.then) } : a.limit })),
    })),
  };
}

export function removeNode(g: Graph, name: string): Graph {
  return { ...g, nodes: g.nodes.filter((n) => n.name !== name) };
}

export function setNode(g: Graph, name: string, patch: Partial<GraphNode>): Graph {
  return upd(g, name, (n) => ({ ...n, ...patch }));
}

/** Sets arrow `index` of a step; an index past the end adds it. */
export function setArrow(g: Graph, node: string, index: number, arrow: GraphArrow): Graph {
  return upd(g, node, (n) => {
    const arrows = [...n.arrows];
    arrows[Math.min(index, arrows.length)] = arrow;
    return { ...n, arrows };
  });
}

export function removeArrow(g: Graph, node: string, index: number): Graph {
  return upd(g, node, (n) => ({ ...n, arrows: n.arrows.filter((_, i) => i !== index) }));
}

export function setFront(g: Graph, patch: Partial<GraphFront>): Graph {
  return { ...g, front: { ...g.front, ...patch } };
}
