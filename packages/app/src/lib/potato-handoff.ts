// Job handoff from other AIs on the desktop. Names mirror src-tauri/src/potato/handoff/mod.rs (camelCase).
// Every call refuses while the Labs switch `potato_handoff_enabled` is off, and answers `NOT_READY` until built.
// life-base: types and thin wrappers only; session `handoff` owns this file.
// `fakeHandoffTransport` is the in-memory twin for tests and screenshots.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

/** One outside connection. Its key is never in this view. */
export interface HandoffConnection {
  id: string;
  name: string;
  enabled: boolean;
  createdAt: number;
  lastUsedAt?: number;
  jobsToday: number;
}
/** Returned once by `handoffConnect`: the setup to paste into the other AI. */
export interface HandoffSetup {
  id: string;
  name: string;
  config: string;
}

export type HandoffStatus = 'waiting' | 'working' | 'question' | 'needs_owner' | 'review' | 'done' | 'declined' | 'stopped';

export interface HandoffTalk {
  who: 'bot' | 'other' | 'owner';
  text: string;
  at: number;
}

/** A job as the owner sees it. Every text here comes from outside (the other AI or a bot): show it as plain text, nothing more. */
export interface HandoffJob {
  id: string;
  connId: string;
  connName: string;
  kind: 'job' | 'group';
  title: string;
  /** The title as it came, once the owner changed it. */
  sentTitle?: string;
  goal: string;
  doneSoFar?: string;
  left?: string;
  deadline?: string;
  links: string[];
  to?: string;
  groupName?: string;
  roles: string[];
  status: HandoffStatus;
  botId?: string;
  botName?: string;
  roomId?: string;
  suggestedBot?: string;
  createdAt: number;
  updatedAt: number;
  talk: HandoffTalk[];
  outgoing?: { kind: 'result' | 'question'; text: string };
  result?: string;
  reason?: string;
  /** A stopped job the owner is done with: no card. */
  closed?: boolean;
}

/** What the owner can say about a job. The same shapes as the Rust `HandoffAnswer`. */
export type HandoffAnswer =
  | { kind: 'accept'; bot: string; bots?: string[]; groupName?: string; changes?: { title: string; goal: string; doneSoFar?: string; left?: string } }
  | { kind: 'no' }
  | { kind: 'reply'; text: string }
  | { kind: 'share' }
  | { kind: 'keep' };

export const handoffList = () => invoke<HandoffConnection[]>('potato_handoff_list');
export const handoffConnect = (name: string) => invoke<HandoffSetup>('potato_handoff_connect', { name });
export const handoffSet = (id: string, enabled: boolean) => invoke<void>('potato_handoff_set', { id, enabled });
export const handoffRemove = (id: string) => invoke<void>('potato_handoff_remove', { id });
export const handoffJobs = () => invoke<HandoffJob[]>('potato_handoff_jobs');
export const handoffAnswer = (id: string, answer: HandoffAnswer) => invoke<HandoffJob>('potato_handoff_answer', { id, answer });

export const HANDOFF_CHANGED_EVENT = 'potato://handoff-changed';

export interface HandoffTransport {
  list(): Promise<HandoffConnection[]>;
  connect(name: string): Promise<HandoffSetup>;
  set(id: string, enabled: boolean): Promise<void>;
  remove(id: string): Promise<void>;
  jobs(): Promise<HandoffJob[]>;
  answer(id: string, answer: HandoffAnswer): Promise<HandoffJob>;
  onChanged(cb: () => void): Promise<UnlistenFn>;
}

export const tauriHandoffTransport: HandoffTransport = {
  list: handoffList,
  connect: handoffConnect,
  set: handoffSet,
  remove: handoffRemove,
  jobs: handoffJobs,
  answer: handoffAnswer,
  onChanged: (cb) => listen(HANDOFF_CHANGED_EVENT, () => cb()),
};

export interface FakeHandoff extends HandoffTransport {
  connections: HandoffConnection[];
  jobList: HandoffJob[];
  /** Every `answer` call, in order. */
  answers: Array<{ id: string; answer: HandoffAnswer }>;
  /** Every `connect` name, in order. */
  connected: string[];
  /** Tells the listeners something changed, as the app does after every change. */
  changed(): void;
  /** The next call of that name fails with this message. */
  failNext(call: keyof HandoffTransport, message: string): void;
}

export function fakeHandoffTransport(init: { connections?: HandoffConnection[]; jobs?: HandoffJob[]; config?: string } = {}): FakeHandoff {
  const failures = new Map<string, string>();
  const listeners = new Set<() => void>();
  const check = (call: string) => {
    const message = failures.get(call);
    if (message === undefined) return;
    failures.delete(call);
    throw new Error(message);
  };
  const fake: FakeHandoff = {
    connections: [...(init.connections ?? [])],
    jobList: [...(init.jobs ?? [])],
    answers: [],
    connected: [],
    changed: () => listeners.forEach((cb) => cb()),
    failNext: (call, message) => void failures.set(call, message),
    async list() {
      check('list');
      return fake.connections.map((c) => ({ ...c }));
    },
    async connect(name) {
      check('connect');
      fake.connected.push(name);
      const id = `c${fake.connections.length + 1}`;
      fake.connections.push({ id, name, enabled: true, createdAt: Date.now(), jobsToday: 0 });
      fake.changed();
      return { id, name, config: init.config ?? '{"mcpServers":{"potato-handoff":{"command":"node","args":["server.mjs"],"env":{"POTATO_HANDOFF_KEY":"ph_test"}}}}' };
    },
    async set(id, enabled) {
      check('set');
      const c = fake.connections.find((x) => x.id === id);
      if (c) c.enabled = enabled;
      fake.changed();
    },
    async remove(id) {
      check('remove');
      fake.connections = fake.connections.filter((c) => c.id !== id);
      fake.changed();
    },
    async jobs() {
      check('jobs');
      return fake.jobList.map((j) => ({ ...j }));
    },
    async answer(id, answer) {
      check('answer');
      fake.answers.push({ id, answer });
      const job = fake.jobList.find((j) => j.id === id);
      if (!job) throw new Error('NOT_FOUND: That job is gone.');
      return { ...job };
    },
    async onChanged(cb) {
      listeners.add(cb);
      return () => void listeners.delete(cb);
    },
  };
  return fake;
}
