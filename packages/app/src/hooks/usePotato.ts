// Potato Bot's state on the desktop. Read once through the Tauri transport, then read again whenever the app says
// `potato://changed` (a message, a typing row, a mood, a crash) or `settings://changed` (the Labs switch).
// `state` is null when there is no desktop backend (a browser, the tests' harness): nothing shows then.
import { useCallback, useEffect, useRef, useState } from 'react';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isTauri } from '../lib/cockpit-api';
import { tauriPotatoTransport, type PotatoMessage, type PotatoState, type PotatoTransport } from '../lib/potato';

/** The state with each bot's streaming text taken out: two reads with the same signature differ only in what is streaming. */
const calmSignature = (state: PotatoState) => JSON.stringify({ ...state, bots: state.bots.map((b) => ({ ...b, partial: undefined })) });
const streamSignature = (state: PotatoState) => JSON.stringify(state.bots.map((b) => b.partial ?? ''));

const same = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);

/** Keeps the old object of every part of the state that did not change (a bot, the settings, ...), so a row, or a screen
 *  that is given the settings, only draws again when its own part moved. A read from the app is all new objects. */
function shareState(was: PotatoState | null, next: PotatoState): PotatoState {
  if (!was) return next;
  const old = new Map(was.bots.map((b) => [b.id, b]));
  const out: Record<string, unknown> = { ...next, bots: next.bots.map((b) => { const o = old.get(b.id); return o && same(o, b) ? o : b; }) };
  for (const key of Object.keys(next) as (keyof PotatoState)[]) if (key !== 'bots' && same(was[key], next[key])) out[key] = was[key];
  return out as unknown as PotatoState;
}

export interface PotatoStateHook {
  state: PotatoState | null;
  /** Goes up on every change: a thread reads again when it moves. */
  version: number;
  /** Read again at once (after a command, in case the event is late). */
  refresh: () => void;
}

export function usePotatoState(transport: PotatoTransport = tauriPotatoTransport): PotatoStateHook {
  const [state, setState] = useState<PotatoState | null>(null);
  const [version, setVersion] = useState(0);
  const [tick, setTick] = useState(0);
  // An answer that arrives after a newer one was asked for is dropped.
  const asked = useRef(0);
  const last = useRef<{ state: PotatoState; calm: string; stream: string } | null>(null);

  useEffect(() => {
    // No desktop shell: there is nothing to ask.
    if (transport === tauriPotatoTransport && !isTauri()) return;
    let live = true;
    const unlisteners: UnlistenFn[] = [];
    // `quiet`: a read the app's event asked for. When only the streaming text moved, the thread has nothing new to read.
    const read = (quiet = false) => {
      const mine = ++asked.current;
      transport
        .state()
        .then((raw) => {
          if (!live || mine !== asked.current) return;
          const next = shareState(last.current?.state ?? null, raw);
          const calm = calmSignature(next);
          const stream = streamSignature(next);
          const onlyStreaming = quiet && last.current?.calm === calm && last.current.stream !== stream;
          last.current = { state: next, calm, stream };
          setState(next);
          if (!onlyStreaming) setVersion((n) => n + 1);
        })
        .catch(() => {
          if (live && mine === asked.current) setState(null);
        });
    };
    const keep = (p: Promise<UnlistenFn> | undefined) =>
      p?.then((fn) => (live ? unlisteners.push(fn) : fn())).catch(() => {});
    read();
    keep(transport.onChanged?.(() => read(true)));
    if (transport === tauriPotatoTransport) keep(listen('settings://changed', () => read()));
    return () => {
      live = false;
      unlisteners.forEach((fn) => fn());
    };
  }, [transport, tick]);

  const refresh = useCallback(() => setTick((n) => n + 1), []);
  return { state, version, refresh };
}

export interface PotatoThread {
  messages: PotatoMessage[];
  /** False until the first read of this bot's thread is back. */
  loaded: boolean;
}

/** The new read, with the old object of every message that did not change (and the old list when nothing did). */
function shareMessages(was: PotatoMessage[], next: PotatoMessage[]): PotatoMessage[] {
  if (was.length === 0) return next;
  const old = new Map(was.map((m) => [m.id, m]));
  const shared = next.map((m) => { const o = old.get(m.id); return o && JSON.stringify(o) === JSON.stringify(m) ? o : m; });
  return shared.length === was.length && shared.every((m, i) => m === was[i]) ? was : shared;
}

/** One bot's app thread. Read again whenever `version` moves, and marked read while it is open. */
export function usePotatoThread(transport: PotatoTransport, botId: string | null, version: number, unread: number, limit = 200): PotatoThread {
  const [thread, setThread] = useState<{ botId: string | null; messages: PotatoMessage[] }>({ botId: null, messages: [] });
  const asked = useRef(0);

  useEffect(() => {
    if (!botId) return;
    const mine = ++asked.current;
    let live = true;
    transport
      .messages(botId, limit)
      .then((messages) => {
        if (live && mine === asked.current) setThread((was) => ({ botId, messages: shareMessages(was.botId === botId ? was.messages : [], messages) }));
      })
      .catch(() => {
        // A failed re-read keeps what is on screen; only a thread never read shows empty.
        if (live && mine === asked.current) setThread((was) => (was.botId === botId ? was : { botId, messages: [] }));
      });
    return () => {
      live = false;
    };
  }, [transport, botId, version, limit]);

  // Opening the thread reads it: an unread reply that arrives while it is open is read at once.
  useEffect(() => {
    if (botId && unread > 0) void transport.markRead(botId).catch(() => {});
  }, [transport, botId, unread]);

  const mine = thread.botId === botId;
  return { messages: mine ? thread.messages : [], loaded: mine };
}

const OPEN_KEY = 'pm.potato.open';

/** The bot whose thread was open last time (spec section 4). A broken or blocked store reads as none. */
export function readOpenBot(): string | null {
  try {
    return window.localStorage.getItem(OPEN_KEY) || null;
  } catch {
    return null;
  }
}

export function writeOpenBot(id: string | null): void {
  try {
    if (id) window.localStorage.setItem(OPEN_KEY, id);
    else window.localStorage.removeItem(OPEN_KEY);
  } catch {
    // The remembered thread is a convenience only.
  }
}
