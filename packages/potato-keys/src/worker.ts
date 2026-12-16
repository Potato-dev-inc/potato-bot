// NOT DEPLOYED: founder decision. A Cloudflare Worker front for `core.handle` with a KV store. Nothing imports this file yet.
// Secrets (set by the deploy, never in the repo): KEYS_SIGN_SEED (base64url, 32 bytes), KEYS_AT_REST (base64url, 32 bytes).
// shortcut: KV is not atomic; before deploying, move the store behind one Durable Object per template ref.
import { handle, makeEnv, unb64, type Store } from './core.ts';

interface KV {
  get(k: string): Promise<string | null>;
  put(k: string, v: string, o?: { expirationTtl?: number }): Promise<void>;
  delete(k: string): Promise<void>;
}
interface Bindings {
  KEYS: KV;
  KEYS_SIGN_SEED: string;
  KEYS_AT_REST: string;
}

export default {
  async fetch(req: Request, env: Bindings): Promise<Response> {
    const url = new URL(req.url);
    if (req.method !== 'POST') return new Response('', { status: 405 });
    const seed = unb64(env.KEYS_SIGN_SEED);
    const rest = unb64(env.KEYS_AT_REST);
    if (!seed || !rest || seed.length !== 32 || rest.length !== 32) return new Response('', { status: 500 });
    const store: Store = {
      get: (k) => env.KEYS.get(k),
      // KV needs at least 60 seconds.
      put: (k, v, ttl) => env.KEYS.put(k, v, ttl ? { expirationTtl: Math.max(60, ttl) } : undefined),
      del: (k) => env.KEYS.delete(k),
    };
    const reply = await handle(url.pathname, await req.text(), store, await makeEnv({ signSeed: seed, atRestSecret: rest }), req.headers.get('cf-connecting-ip') ?? '');
    return new Response(JSON.stringify(reply.body), { status: reply.status, headers: { 'content-type': 'application/json' } });
  },
};
