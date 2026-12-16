// Test/proof harness: runs the Worker in plain Node with an in-memory Durable Object and a fake Discord.
import worker, { Book, sha256Hex, hmacHex } from "./worker.js";

export function fakeNamespace(env) {
  const data = new Map();
  const storage = {
    get: async (k) => data.get(k),
    put: async (k, v) => {
      if (typeof k === "object") for (const [a, b] of Object.entries(k)) data.set(a, b);
      else data.set(k, v);
    },
    delete: async (k) => {
      for (const key of Array.isArray(k) ? k : [k]) data.delete(key);
    },
  };
  const obj = new Book({ storage }, env);
  return { idFromName: () => "book", get: () => ({ fetch: (url, init) => obj.fetch(new Request(url, init)) }) };
}

/** A fake Discord: `users` maps an authorization code to a user id. Installed over global fetch for discord.test only. */
export function installFakeDiscord(users) {
  const real = globalThis.fetch;
  const seen = [];
  globalThis.fetch = async (input, init = {}) => {
    const url = new URL(typeof input === "string" ? input : input.url);
    if (url.host !== "discord.test") return real(input, init);
    seen.push({ path: url.pathname, body: String(init.body ?? ""), auth: init.headers?.authorization });
    if (url.pathname === "/api/oauth2/token") {
      const code = new URLSearchParams(String(init.body)).get("code");
      return users[code] ? Response.json({ access_token: `at-${code}`, token_type: "Bearer", scope: "identify" }) : Response.json({ error: "invalid_grant" }, { status: 400 });
    }
    if (url.pathname === "/api/users/@me") {
      const code = String(init.headers?.authorization ?? "").replace("Bearer at-", "");
      return users[code] ? Response.json({ id: users[code], username: "x" }) : Response.json({}, { status: 401 });
    }
    return new Response("nope", { status: 404 });
  };
  return { seen, restore: () => (globalThis.fetch = real) };
}

export const LINK_SECRET = "link-secret-for-tests";
export async function makeEnv(extra = {}) {
  const env = {
    DISCORD_CLIENT_ID: "111",
    DISCORD_CLIENT_SECRET: "client-secret-for-tests",
    TICKET_KEY: "ticket-key-for-tests",
    LINK_SECRET_SHA256: await sha256Hex(LINK_SECRET),
    DISCORD_BASE: "https://discord.test",
    ...extra,
  };
  env.BOOK = fakeNamespace(env);
  return env;
}

const W = "https://book.example.workers.dev";
export const call = (env, path, init = {}) => worker.fetch(new Request(W + path, init), env);
export const link = (env, name, body, secret = LINK_SECRET) =>
  call(env, `/_pm/link/${name}`, { method: "POST", headers: { authorization: `Bearer ${secret}`, "content-type": "application/json" }, body: JSON.stringify(body) });
export const register = (env, origin) => link(env, "register", { origin });
export const claimCode = async (env, code) => link(env, "claim-code", { code_hash: await sha256Hex(code) });

/** One whole sign-in: /start, then Discord sends the browser back with `code`. Returns the callback response. */
export async function signIn(env, { claim = "", c = "", code, stateOverride, dropCookie = false } = {}) {
  const q = new URLSearchParams();
  if (c) q.set("c", c);
  if (claim) q.set("claim", claim);
  const start = await call(env, `/_pm/discord/start?${q}`);
  if (start.status !== 302) return start;
  const auth = new URL(start.headers.get("location"));
  const cookie = start.headers.get("set-cookie").split(";")[0];
  const state = stateOverride ?? auth.searchParams.get("state");
  return call(env, `/_pm/discord/callback?code=${code}&state=${state}`, { headers: dropCookie ? {} : { cookie } });
}
export { worker, hmacHex, sha256Hex };
