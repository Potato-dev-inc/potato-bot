// Where each step and arrow of a workflow is drawn. Pure and deterministic: the same graph always gives the same picture, because
// the file holds no positions. Lanes come from the step, columns from the arrows. Lanes are only drawing; they give no permission.
import type { Graph } from '../../../../lib/potato-workflows';

export const NODE_W = 176;
export const NODE_H = 56;
const GAP_X = 56;
const GAP_Y = 36;
const LANE_PAD = 22;
const LABEL_W = 96;
const LOOP_ROOM = 34;

export type EdgeKind = 'normal' | 'loop' | 'after';
export interface LNode { name: string; index: number; kind: string; lane: string; col: number; x: number; y: number; w: number; h: number }
export interface LStart { text: string; x: number; y: number; w: number; h: number }
export interface LEdge { from: string; to: string; label: string; kind: EdgeKind; arrowIndex: number; points: [number, number][]; labelAt: [number, number] }
export interface LLane { name: string; y: number; h: number }
export interface Layout { lanes: LLane[]; nodes: LNode[]; starts: LStart[]; edges: LEdge[]; width: number; height: number }

/** The lane a step is drawn in: asks and sends are yours, computer steps are its computer, others the helper named in `who:`. */
export function laneOf(n: { kind: string; who: string | null }): string {
  if (n.kind === 'ask' || n.kind === 'send') return 'You';
  if (n.kind === 'computer') return 'Its computer';
  const helper = (n.who ?? '').split(',')[0].trim();
  return helper || 'Helper';
}

interface Edge { from: number; to: number; label: string; kind: EdgeKind; arrowIndex: number }

export function layout(g: Graph): Layout {
  const nodes = g.nodes;
  const at = new Map(nodes.map((n, i) => [n.name, i]));
  const edges: Edge[] = [];
  nodes.forEach((n, i) =>
    n.arrows.forEach((a, k) => {
      const to = at.get(a.target);
      if (to === undefined) return;
      if (!a.limit) edges.push({ from: i, to, label: a.label, kind: 'normal', arrowIndex: k });
      else {
        edges.push({ from: i, to, label: `${a.label}, at most ${a.limit.max}`, kind: 'loop', arrowIndex: k });
        const then = at.get(a.limit.then);
        if (then !== undefined) edges.push({ from: i, to: then, label: `after ${a.limit.max}`, kind: 'after', arrowIndex: k });
      }
    }),
  );
  // Columns: longest path from the first step over forward arrows. DFS drops arrows that close a cycle (the check flags those).
  const fwd: number[][] = nodes.map(() => []);
  edges.filter((e) => e.kind !== 'loop').forEach((e) => fwd[e.from].push(e.to));
  const state = new Array<number>(nodes.length).fill(0);
  const order: number[] = [];
  const back = new Set<string>();
  const visit = (root: number) => {
    const stack: [number, number][] = [[root, 0]];
    state[root] = 1;
    while (stack.length) {
      const top = stack[stack.length - 1];
      const next = fwd[top[0]][top[1]++];
      if (next === undefined) {
        state[top[0]] = 2;
        order.push(top[0]);
        stack.pop();
      } else if (state[next] === 1) back.add(`${top[0]}>${next}`);
      else if (state[next] === 0) {
        state[next] = 1;
        stack.push([next, 0]);
      }
    }
  };
  if (nodes.length) visit(0);
  const col = new Array<number>(nodes.length).fill(-1);
  if (nodes.length) col[0] = 1;
  for (const u of [...order].reverse()) for (const v of fwd[u]) if (!back.has(`${u}>${v}`) && col[u] >= 0) col[v] = Math.max(col[v], col[u] + 1);
  const last = Math.max(1, ...col);
  nodes.forEach((_, i) => { if (col[i] < 0) col[i] = last + 1; });

  // Lanes: You first, then by first appearance.
  const laneNames: string[] = [];
  // A step with no `who:` (wait, call, done) sits in the lane of the nearest earlier helper step.
  let prev = 'Helper';
  const laneFor = nodes.map((n) => { const l = laneOf(n); if (n.kind !== 'ask' && n.kind !== 'send' && n.kind !== 'computer' && !n.who) return prev; if (n.who) prev = l; return l; });
  const firstLane = laneFor[0] ?? 'Helper';
  [...laneFor, firstLane].forEach((l) => { if (!laneNames.includes(l)) laneNames.push(l); });
  laneNames.sort((a, b) => (a === 'You' ? -1 : b === 'You' ? 1 : laneNames.indexOf(a) - laneNames.indexOf(b)));

  // Rows inside a lane and column: stack in file order. The start pills sit in column 0 of the first step's lane.
  const rows = new Map<string, number>();
  const rowOf = (lane: string, c: number) => { const k = `${lane}|${c}`; const r = rows.get(k) ?? 0; rows.set(k, r + 1); return r; };
  const startRows = g.front.starts.map(() => rowOf(firstLane, 0));
  const nodeRow = nodes.map((_, i) => rowOf(laneFor[i], col[i]));
  const laneRows = laneNames.map((l) => Math.max(1, ...[...rows.entries()].filter(([k]) => k.startsWith(`${l}|`)).map(([, v]) => v)));
  const lanes: LLane[] = [];
  let y = 0;
  laneNames.forEach((name, i) => {
    const h = LANE_PAD * 2 + laneRows[i] * NODE_H + (laneRows[i] - 1) * GAP_Y + LOOP_ROOM;
    lanes.push({ name, y, h });
    y += h;
  });
  const laneY = (l: string) => lanes[laneNames.indexOf(l)].y;
  const cx = (c: number) => LABEL_W + c * (NODE_W + GAP_X);
  const ny = (l: string, r: number) => laneY(l) + LANE_PAD + r * (NODE_H + GAP_Y);

  const lnodes: LNode[] = nodes.map((n, i) => ({ name: n.name, index: i, kind: n.kind, lane: laneFor[i], col: col[i], x: cx(col[i]), y: ny(laneFor[i], nodeRow[i]), w: NODE_W, h: NODE_H }));
  const startW = 120;
  const starts: LStart[] = g.front.starts.map((text, i) => ({ text, x: cx(0) + NODE_W - startW, y: ny(firstLane, startRows[i]) + 12, w: startW, h: NODE_H - 24 }));

  // Arrows: right, vertical, right; arrows that go back run under the lane. Each gets its own channel so they do not sit on each other.
  const used = new Map<string, number>();
  const chan = (k: string) => { const v = used.get(k) ?? 0; used.set(k, v + 1); return v; };
  const ledges: LEdge[] = edges.map((e) => {
    const a = lnodes[e.from];
    const b = lnodes[e.to];
    let points: [number, number][];
    let labelAt: [number, number];
    if (b.col > a.col) {
      const c = chan(`x${a.col}`);
      const mx = a.x + a.w + 12 + (c % 4) * 8;
      points = [[a.x + a.w, a.y + a.h / 2], [mx, a.y + a.h / 2], [mx, b.y + b.h / 2], [b.x, b.y + b.h / 2]];
      const longest = Math.abs(b.y - a.y) > b.x - mx ? 1 : 2;
      labelAt = longest === 1 ? [mx, (a.y + b.y) / 2 + a.h / 2] : [(mx + b.x) / 2, b.y + b.h / 2];
    } else {
      const lane = lanes[laneNames.indexOf(a.lane)];
      const c = chan(`y${a.lane}`);
      const cy = lane.y + lane.h - 8 - (c % 4) * 6;
      const lx = b.x - 14 - (c % 3) * 4;
      points = [[a.x + a.w / 2, a.y + a.h], [a.x + a.w / 2, cy], [lx, cy], [lx, b.y + b.h / 2], [b.x, b.y + b.h / 2]];
      labelAt = [(a.x + a.w / 2 + lx) / 2, cy];
    }
    return { from: a.name, to: b.name, label: e.label, kind: e.kind, arrowIndex: e.arrowIndex, points, labelAt };
  });
  starts.forEach((s) => {
    const b = lnodes[0];
    if (b) ledges.push({ from: `start:${s.text}`, to: b.name, label: '', kind: 'normal', arrowIndex: -1, points: [[s.x + s.w, s.y + s.h / 2], [b.x, b.y + b.h / 2]], labelAt: [0, 0] });
  });
  return { lanes, nodes: lnodes, starts, edges: ledges, width: cx(Math.max(last + 1, ...col) + 1), height: y };
}
