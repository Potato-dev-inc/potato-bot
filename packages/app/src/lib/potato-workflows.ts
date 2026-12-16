// Live workflows on the desktop. Names mirror src-tauri/src/potato/workflow (camelCase). Every call refuses while the Labs
// switch `potato_workflows_enabled` is off. `fakeWorkflowsTransport` is the in-memory twin for tests.
import { invoke } from '@tauri-apps/api/core';
import { isTauri } from './cockpit-api';

export interface WorkflowRow {
  folder: string;
  /** Hash of the file as listed: switching on refuses when the file is not this one any more. */
  hash: string | null;
  name: string;
  on: boolean;
  /** Switched on AND unchanged since it was approved. */
  live: boolean;
  /** Switched on, but the file changed since: it is paused until switched on again. */
  changed: boolean;
  nodes: number | null;
  sends: number | null;
  sites: string[] | null;
  calls: string[] | null;
  starts: string[] | null;
  running: number;
  errors: string[];
  /** `<id> <version>` of the template it came from, or null. A template workflow cannot be switched on before a practice run passes. */
  from?: string | null;
  practiced?: boolean;
}

export interface PracticeResult {
  coverage: string;
  tried: number;
  total: number;
  untried: string[];
  /** Every run ended well, so a workflow from a template may now be switched on. */
  passed?: boolean;
  runs: { steps: number; wouldSend: string[]; outcome: string }[];
}

export interface RunView {
  id: string;
  folder: string;
  name: string;
  /** running, waiting, needs you, done, stopped or failed */
  state: string;
  startedMs: number;
  start: string;
  steps: { node: string; label: string; at: number; cost: string }[];
  current: { node: string; kind: string; card: { id: string; text: string; choices: string[]; kind: string } | null; waitUntilMs: number | null } | null;
  next: string[];
  loops: { node: string; used: number; max: number }[];
  cost: { ai: number; cents: number; minutes: number };
  ended: { how: string; why: string } | null;
}

/** The canvas's graph: the parsed file as data (Rust is the only parser). */
export interface GraphArrow { label: string; target: string; limit?: { max: number; then: string } | null }
export interface GraphNode {
  name: string;
  kind: string;
  who: string | null;
  until: string | null;
  calls: string | null;
  reads: string[];
  fills: string[];
  hint: string;
  arrows: GraphArrow[];
}
export interface GraphFront {
  name: string;
  version: number;
  starts: string[];
  sites: string[];
  runsPerDay: number | null;
  nodesPerRun: number | null;
  aiCallsPerRun: number | null;
  computerMinutesPerRun: number | null;
  centsPerRun: number | null;
  skippedCheckFails: boolean;
  postOnce: boolean;
}
export interface Graph { front: GraphFront; nodes: GraphNode[] }
export interface GraphError { line: number; node: string | null; msg: string }
export interface GraphView {
  folder: string;
  hash: string;
  text: string;
  /** false: saving will tidy the file layout (the words do not change). */
  canonical: boolean;
  /** null when the file does not parse: show the text and the errors. */
  graph: Graph | null;
  errors: GraphError[];
  on: boolean;
  live: boolean;
  running: number;
  children: string[];
  summary: { nodes: number | null; sends: number | null; sites: number | null; noEndlessLoops: boolean; everyPathEnds: boolean };
}

export interface WorkflowsTransport {
  graph(bot: string, folder: string): Promise<GraphView>;
  checkGraph(bot: string, folder: string, graph: Graph): Promise<GraphError[]>;
  saveGraph(bot: string, folder: string, graph: Graph, seen: string): Promise<{ hash: string; running: number }>;
  list(bot: string): Promise<WorkflowRow[]>;
  practice(bot: string, folder: string): Promise<PracticeResult>;
  switchOn(bot: string, folder: string, on: boolean, hash?: string | null): Promise<void>;
  run(bot: string, folder: string): Promise<string>;
  runs(bot: string): Promise<RunView[]>;
  stop(bot: string, run: string): Promise<void>;
  /** Moves a switched-off workflow to Recently deleted. */
  remove(bot: string, folder: string): Promise<void>;
}

const NOT_ON_DESKTOP = () => new Error('Workflows need the Potato Bot desktop app.');

export const tauriWorkflowsTransport: WorkflowsTransport = {
  graph: (bot, folder) => (isTauri() ? invoke<GraphView>('potato_workflow_graph', { bot, folder }) : Promise.reject(NOT_ON_DESKTOP())),
  checkGraph: (bot, folder, graph) => (isTauri() ? invoke<GraphError[]>('potato_workflow_check_graph', { bot, folder, graph }) : Promise.reject(NOT_ON_DESKTOP())),
  saveGraph: (bot, folder, graph, seen) => (isTauri() ? invoke<{ hash: string; running: number }>('potato_workflow_save_graph', { bot, folder, graph, seen }) : Promise.reject(NOT_ON_DESKTOP())),
  list: (bot) => (isTauri() ? invoke<WorkflowRow[]>('potato_workflows_list', { bot }) : Promise.resolve([])),
  practice: (bot, folder) => (isTauri() ? invoke<PracticeResult>('potato_workflow_practice', { bot, folder }) : Promise.reject(NOT_ON_DESKTOP())),
  switchOn: (bot, folder, on, hash) => (isTauri() ? invoke<void>('potato_workflow_switch', { bot, folder, on, hash: hash ?? null }) : Promise.reject(NOT_ON_DESKTOP())),
  run: (bot, folder) => (isTauri() ? invoke<string>('potato_workflow_run', { bot, folder }) : Promise.reject(NOT_ON_DESKTOP())),
  runs: (bot) => (isTauri() ? invoke<RunView[]>('potato_workflow_runs', { bot }) : Promise.resolve([])),
  stop: (bot, run) => (isTauri() ? invoke<void>('potato_workflow_stop', { bot, run }) : Promise.reject(NOT_ON_DESKTOP())),
  remove: (bot, folder) => (isTauri() ? invoke<void>('potato_workflow_delete', { bot, folder }) : Promise.reject(NOT_ON_DESKTOP())),
};

/** A state word in plain English for a chip. */
export function runStateWords(state: string): string {
  return state === 'needs you' ? 'Needs you' : state.charAt(0).toUpperCase() + state.slice(1);
}

export interface FakeWorkflows {
  transport: WorkflowsTransport;
  calls: string[];
}

/** The fake's stand-in for Rust's check: it only knows "an arrow that goes back to an earlier step needs a limit". */
function fakeCheck(g: Graph): GraphError[] {
  const at = new Map(g.nodes.map((n, i) => [n.name, i]));
  return g.nodes.flatMap((n, i) => n.arrows.filter((a) => !a.limit && (at.get(a.target) ?? 99) <= i).map((a) => ({ line: i + 2, node: n.name, msg: `The arrow '${a.label}' closes a loop with no limit.` })));
}

export function fakeWorkflowsTransport(rows: WorkflowRow[], runs: RunView[] = [], practice?: Partial<PracticeResult>, graphs: Record<string, Graph> = {}): FakeWorkflows {
  const state = { rows: rows.map((r) => ({ ...r })), runs: runs.map((r) => ({ ...r })), graphs: { ...graphs }, n: 1 };
  const calls: string[] = [];
  const transport: WorkflowsTransport = {
    graph: async (_bot, folder) => {
      const g = state.graphs[folder];
      if (!g) throw new Error('There is no such workflow.');
      return { folder, hash: `h${state.n}`, text: '', canonical: true, graph: structuredClone(g), errors: fakeCheck(g), on: false, live: false, running: 1, children: g.nodes.flatMap((n) => (n.calls && state.graphs[n.calls] ? [n.calls] : [])), summary: { nodes: g.nodes.length, sends: g.nodes.filter((n) => n.kind === 'send').length, sites: g.front.sites.length, noEndlessLoops: true, everyPathEnds: true } };
    },
    checkGraph: async (_bot, _folder, graph) => fakeCheck(graph),
    saveGraph: async (_bot, folder, graph, seen) => {
      calls.push(`saveGraph ${folder} ${seen}`);
      state.graphs[folder] = structuredClone(graph);
      state.n += 1;
      return { hash: `h${state.n}`, running: 1 };
    },
    list: async () => state.rows.map((r) => ({ ...r })),
    practice: async (_bot, folder) => {
      calls.push(`practice ${folder}`);
      return { coverage: '11 of 13 arrows tried', tried: 11, total: 13, untried: ['a -> b'], runs: [{ steps: 5, wouldSend: ['Send reply'], outcome: 'Done' }], ...practice };
    },
    switchOn: async (_bot, folder, on, hash) => {
      calls.push(`switch ${folder} ${on ? "on" : "off"}${on ? ` ${hash ?? ""}` : ""}`);
      state.rows = state.rows.map((r) => (r.folder === folder ? { ...r, on, live: on, changed: false } : r));
    },
    run: async (_bot, folder) => {
      calls.push(`run ${folder}`);
      return 'r-1';
    },
    runs: async () => state.runs.map((r) => ({ ...r })),
    stop: async (_bot, run) => {
      calls.push(`stop ${run}`);
      state.runs = state.runs.map((r) => (r.id === run ? { ...r, state: 'stopped', current: null } : r));
    },
    remove: async (_bot, folder) => {
      calls.push(`remove ${folder}`);
      state.rows = state.rows.filter((r) => r.folder !== folder);
    },
  };
  return { transport, calls };
}
