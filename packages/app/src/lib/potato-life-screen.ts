// The Life screens' calls, behind one transport so tests and the headless page use a fake. The real one is the typed
// wrappers in potato-life.ts / potato-watch.ts (the commands are built by other sessions). Session `life-pc`.
import { appSitesList, appSitesRemove, factsList, factsRemove, lifeApply, lifeCreate, lifeGet, lifeList, lifeUndo } from './potato-life';
import { watchList, watchRemove, watchSave } from './potato-watch';
import { t } from './i18n';
import { tauriPotatoTransport } from './potato';
import type { LifeAppSite, LifeFact, LifeNotebook, LifeOp, LifeSummary } from './potato-life';
import type { Watch, WatchChange } from './potato-watch';

export interface LifeTransport {
  list(bot: string): Promise<LifeSummary[]>;
  get(bot: string, id: string): Promise<LifeNotebook>;
  create(bot: string, title: string): Promise<LifeNotebook>;
  apply(bot: string, id: string, op: LifeOp): Promise<LifeNotebook>;
  undo(bot: string, id: string): Promise<LifeNotebook>;
  facts(bot: string): Promise<LifeFact[]>;
  removeFact(bot: string, id: string): Promise<void>;
  sites(bot: string): Promise<LifeAppSite[]>;
  removeSite(bot: string, app: string): Promise<void>;
  /** Something about this bot changed (the bot or the phone wrote a line). */
  onChanged?: typeof tauriPotatoTransport.onChanged;
}
/** Calls `cb` when this bot changed. Returns the function that stops it. */
export function onLifeChanged(transport: LifeTransport, bot: string, cb: () => void): () => void {
  let gone = false;
  let off = () => {};
  void transport.onChanged?.((id) => { if (id === null || id === bot) cb(); }).then((unlisten) => (gone ? unlisten() : (off = unlisten)));
  return () => { gone = true; off(); };
}
export interface WatchTransport {
  list(bot: string): Promise<Watch[]>;
  save(watch: WatchChange): Promise<Watch>;
  remove(id: string): Promise<void>;
}

/** Where a line came from, in words: the app stores `chat 2026-12-11`, `PC ...`, `phone ...` or `notification: <app> ...`. */
export function sourceText(source: string): string {
  const m = /^(chat after a notification|chat|PC|phone|notification: (.+?))( \d{4}-\d{2}-\d{2})?$/.exec(source);
  if (!m) return source;
  const who = m[2] ? t('a {app} notification', { app: m[2] }) : t(m[1] === 'chat after a notification' ? 'your chat, after reading a notification' : m[1] === 'chat' ? 'your chat' : m[1] === 'PC' ? 'this PC' : 'your phone');
  return `${who}${m[3] ?? ''}`;
}

export const tauriLifeTransport: LifeTransport = {
  list: lifeList,
  get: lifeGet,
  create: lifeCreate,
  apply: lifeApply,
  undo: lifeUndo,
  facts: factsList,
  removeFact: factsRemove,
  sites: appSitesList,
  removeSite: appSitesRemove,
  onChanged: (cb) => tauriPotatoTransport.onChanged!(cb),
};
export const tauriWatchTransport: WatchTransport = { list: (bot) => watchList(bot), save: watchSave, remove: watchRemove };

/** The Rust side answers `POTATO_LIFE_OFF: ...` / `POTATO_WATCH_OFF: ...` while the Labs switch is off. */
export const isSwitchedOff = (e: unknown): boolean => /POTATO_(LIFE|WATCH)_OFF/.test(e instanceof Error ? e.message : String(e));

// ---- the in-memory twins (tests and the headless page) ---------------------------------------------------------

export interface FakeLife extends LifeTransport {
  calls: { method: string; args: unknown[] }[];
}
const summary = (n: LifeNotebook): LifeSummary => {
  const open = n.todos.filter((x) => !x.done);
  const due = open.map((x) => x.due).filter((d): d is string => !!d).sort()[0];
  return { id: n.id, title: n.title, summary: n.summary, status: n.status, updatedAt: n.updatedAt, openTodos: open.length, nextDue: due };
};

/** `fail` makes every call reject with that message. One undo step per notebook, like the real store. */
export function fakeLifeTransport(seed: { notebooks?: LifeNotebook[]; facts?: LifeFact[]; sites?: LifeAppSite[] } = {}, fail?: string): FakeLife {
  const books = (seed.notebooks ?? []).map((n) => structuredClone(n));
  let facts = [...(seed.facts ?? [])];
  let sites = [...(seed.sites ?? [])];
  const before = new Map<string, LifeNotebook>();
  const calls: FakeLife['calls'] = [];
  let n = 1;
  const run = <T,>(method: string, args: unknown[], work: () => T): Promise<T> => {
    calls.push({ method, args });
    if (fail) return Promise.reject(new Error(fail));
    return Promise.resolve().then(() => structuredClone(work()));
  };
  const find = (id: string) => {
    const b = books.find((x) => x.id === id);
    if (!b) throw new Error('No notebook has that name.');
    return b;
  };
  return {
    calls,
    list: (bot) => run('list', [bot], () => books.map(summary)),
    get: (bot, id) => run('get', [bot, id], () => find(id)),
    create: (bot, title) =>
      run('create', [bot, title], () => {
        const b: LifeNotebook = { id: `nb-new-${n++}`, title, summary: '', status: 'active', updatedAt: Date.now(), todos: [], people: [], dates: [], notes: [], sources: [], rules: [] };
        books.push(b);
        return b;
      }),
    apply: (bot, id, op) =>
      run('apply', [bot, id, op], () => {
        const b = find(id);
        before.set(id, structuredClone(b));
        if (op.fields && ('source' in op.fields || 'at' in op.fields)) throw new Error('The field source is not known in this section.'); // like the real store
        const list = op.section ? (b[op.section] as { id: string }[]) : null;
        if (op.op === 'set_summary') b.summary = String(op.fields?.text ?? '');
        else if (op.op === 'set_title') b.title = String(op.fields?.text ?? '');
        else if (op.op === 'archive') b.status = 'archived';
        else if (op.op === 'restore') b.status = 'active';
        else if (op.op === 'add' && list) list.push({ id: `l-${n++}`, source: 'you', guess: false, done: false, ...op.fields } as { id: string });
        else if (op.op === 'edit' && list) Object.assign(list.find((x) => x.id === op.id) ?? {}, op.fields);
        else if (op.op === 'remove' && list) list.splice(list.findIndex((x) => x.id === op.id), 1);
        else if (op.op === 'set_done') Object.assign(b.todos.find((x) => x.id === op.id) ?? {}, { done: op.fields?.done !== false });
        b.updatedAt = Date.now();
        return b;
      }),
    undo: (bot, id) =>
      run('undo', [bot, id], () => {
        const old = before.get(id);
        if (!old) throw new Error('Nothing to undo.');
        books.splice(books.findIndex((x) => x.id === id), 1, old);
        before.delete(id);
        return old;
      }),
    facts: (bot) => run('facts', [bot], () => facts),
    removeFact: (bot, id) => run('removeFact', [bot, id], () => void (facts = facts.filter((f) => f.id !== id))),
    sites: (bot) => run('sites', [bot], () => sites),
    removeSite: (bot, app) => run('removeSite', [bot, app], () => void (sites = sites.filter((s) => s.app !== app))),
  };
}

export interface FakeWatches extends WatchTransport {
  calls: { method: string; args: unknown[] }[];
}
export function fakeWatchTransport(seed: Watch[] = [], fail?: string): FakeWatches {
  let watches = seed.map((w) => ({ ...w }));
  const calls: FakeWatches['calls'] = [];
  const run = <T,>(method: string, args: unknown[], work: () => T): Promise<T> => {
    calls.push({ method, args });
    if (fail) return Promise.reject(new Error(fail));
    return Promise.resolve().then(work);
  };
  return {
    calls,
    list: (bot) => run('list', [bot], () => watches.filter((w) => w.bot === bot).map((w) => ({ ...w }))),
    save: (w) => run('save', [w], () => {
      watches = watches.map((x) => (x.id === w.id ? { ...x, ...(Object.fromEntries(Object.entries(w).map(([k, v]) => [k, v ?? undefined])) as Partial<Watch>) } : x));
      return { ...watches.find((x) => x.id === w.id)! };
    }),
    remove: (id) => run('remove', [id], () => void (watches = watches.filter((w) => w.id !== id))),
  };
}
