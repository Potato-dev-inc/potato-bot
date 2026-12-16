import type { Store } from './core.ts';

/** In RAM, with expiry on a clock the caller controls (tests move it). Optionally mirrors every change through `persist`. */
export function memoryStore(now: () => number = () => Math.floor(Date.now() / 1000), initial: Record<string, [string, number | null]> = {}, persist?: (all: Record<string, [string, number | null]>) => void): Store {
  const m = new Map<string, [string, number | null]>(Object.entries(initial));
  const live = (k: string): string | null => {
    const e = m.get(k);
    if (!e) return null;
    if (e[1] !== null && e[1] <= now()) {
      m.delete(k);
      return null;
    }
    return e[0];
  };
  return {
    async get(k) {
      return live(k);
    },
    async put(k, v, ttl) {
      m.set(k, [v, ttl ? now() + ttl : null]);
      persist?.(Object.fromEntries(m));
    },
    async del(k) {
      m.delete(k);
      persist?.(Object.fromEntries(m));
    },
  };
}
