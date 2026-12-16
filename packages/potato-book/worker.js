// Potato Bot "address book + Discord sign-in" Worker.
//
// It does two small jobs. (1) It knows where your PC is right now (the trycloudflare address your PC registers with a
// secret only it holds). (2) It lets the ONE Discord account that claimed this Worker prove who it is, then sends the phone to
// your PC with a 60-second one-time ticket that only your PC can check. The Worker never carries your chats.
//
// Secrets (Worker secrets, set by the app through the Cloudflare API; never in this file):
//   DISCORD_CLIENT_ID, DISCORD_CLIENT_SECRET   your Discord app
//   TICKET_KEY                                 shared with your PC; signs tickets and the short login cookie
//   LINK_SECRET_SHA256                         SHA-256 of the secret only your PC holds
// Safety: only https://<name>.trycloudflare.com is ever stored or redirected to; OAuth `state` is bound to a short
// HttpOnly Secure SameSite=Lax cookie; scope is `identify` only; only the claimed owner id passes.

const NAME = "potato-book/1";
const QUICK_RE = /^https:\/\/[a-z0-9-]+\.trycloudflare\.com$/;
const HOUR = 3_600_000;
const MAX_BODY = 1024;
const COOKIE = "__Host-pm_ds";
const COOKIE_SECS = 600;
const TICKET_SECS = 60;
const CLAIM_SECS = 600;
const PER_MINUTE = 30;

const enc = new TextEncoder();
const json = (status, body, extra = {}) =>
  new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json", "cache-control": "no-store", ...extra } });

const hex = (buf) => [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
export const sha256Hex = async (text) => hex(await crypto.subtle.digest("SHA-256", enc.encode(text)));
export async function hmacHex(keyText, message) {
  const key = await crypto.subtle.importKey("raw", enc.encode(keyText), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return hex(await crypto.subtle.sign("HMAC", key, enc.encode(message)));
}
/** Fingerprint a value shows the app without revealing it (12 hex of a salted hash). */
export const fingerprint = async (label, value) => (value ? (await sha256Hex(`pm-fp1|${label}|${value}`)).slice(0, 12) : null);

function safeEqual(a, b) {
  const length = Math.max(a.length, b.length);
  let diff = a.length ^ b.length;
  for (let i = 0; i < length; i += 1) diff |= (a.charCodeAt(i) || 0) ^ (b.charCodeAt(i) || 0);
  return diff === 0;
}
const b64url = (text) => btoa(String.fromCharCode(...enc.encode(text))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const unb64url = (s) => new TextDecoder().decode(Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0)));
const randomHex = (bytes) => hex(crypto.getRandomValues(new Uint8Array(bytes)));
const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const bearer = (header) => /^Bearer\s+(\S+)\s*$/i.exec(header ?? "")?.[1] ?? null;

/** The one place the address and the owner live. Plain `fetch` interface (no import needed). */
export class Book {
  constructor(state, env) {
    this.state = state;
    this.env = env;
  }

  async allow(address) {
    const now = Date.now();
    const limit = Number.parseInt(this.env.RATE_LIMIT_PER_HOUR ?? "", 10) || 30;
    const all = (await this.state.storage.get("attempts")) ?? {};
    for (const [key, w] of Object.entries(all)) if (now - w.start >= HOUR) delete all[key];
    const keys = Object.keys(all);
    if (keys.length >= 1000 && !all[address]) delete all[keys[0]];
    const w = all[address] ?? { start: now, count: 0 };
    w.count += 1;
    all[address] = w;
    await this.state.storage.put("attempts", all);
    return w.count <= limit;
  }

  async fetch(request) {
    const path = new URL(request.url).pathname;
    const s = this.state.storage;
    const input = request.method === "POST" ? await request.json() : {};
    if (path === "/get") {
      const claim = await s.get("claim");
      return json(200, { origin: (await s.get("origin")) ?? null, updated_at: (await s.get("updated_at")) ?? null, owner: (await s.get("owner")) ?? null, claim_open: Boolean(claim && claim.exp > Date.now()) });
    }
    if (path === "/bind-owner") {
      // Atomic: the first Discord login that carries the live one-time claim code becomes the owner. Never overwritten.
      if (await s.get("owner")) return json(409, { error: "owner_taken" });
      const claim = await s.get("claim");
      if (!claim || claim.exp <= Date.now() || !safeEqual(claim.hash, String(input.code_hash ?? ""))) return json(403, { error: "bad_claim" });
      await s.put("owner", String(input.user_id));
      await s.delete("claim");
      return json(200, { ok: true });
    }
    // Everything below needs the link secret (only the PC has it). A Worker with none configured refuses all.
    if (!(await this.allow(String(input.address ?? "unknown")))) return json(429, { error: "too_many_attempts" });
    const setup = (this.env.LINK_SECRET_SHA256 ?? "").trim().toLowerCase();
    if (!setup) return json(403, { error: "setup_required" });
    if (!safeEqual(String(input.hash ?? ""), setup)) return json(403, { error: "secret_mismatch" });
    if (path === "/reset") {
      await s.delete(["origin", "updated_at"]);
      return json(200, { ok: true });
    }
    if (path === "/owner-reset") {
      await s.delete(["owner", "claim"]);
      return json(200, { ok: true });
    }
    if (path === "/claim-code") {
      if (await s.get("owner")) return json(409, { error: "owner_taken" });
      if (!/^[0-9a-f]{64}$/.test(String(input.code_hash ?? ""))) return json(400, { error: "bad_code" });
      await s.put("claim", { hash: input.code_hash, exp: Date.now() + CLAIM_SECS * 1000 });
      return json(200, { ok: true, expires_in: CLAIM_SECS });
    }
    if (path === "/register") {
      if (typeof input.origin !== "string" || input.origin.length > 200 || !QUICK_RE.test(input.origin)) return json(400, { error: "origin_not_allowed" });
      await s.put({ origin: input.origin, updated_at: Date.now() });
      return json(200, { ok: true });
    }
    return json(404, { error: "not_found" });
  }
}

const book = (env) => env.BOOK.get(env.BOOK.idFromName("book"));
const askBook = async (env, path, body) => {
  const res = await book(env).fetch(`https://book${path}`, { method: "POST", body: JSON.stringify(body ?? {}) });
  return { status: res.status, body: await res.json() };
};
export const hits = new Map(); // exported only so tests can reset it
function allowed(ip, now) {
  if (hits.size >= 2000) hits.clear();
  const w = hits.get(ip);
  if (!w || now - w.start >= 60_000) {
    hits.set(ip, { start: now, count: 1 });
    return true;
  }
  w.count += 1;
  return w.count <= PER_MINUTE;
}

// ---- pages -----------------------------------------------------------------------------------------------------------
const PAGE_CSP = "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const page = (status, title, body, extra = {}) =>
  new Response(
    `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="no-referrer"><title>${esc(title)}</title></head>` +
      '<body style="font:16px system-ui;background:#161616;color:#e8e8e8;display:flex;min-height:100vh;align-items:center;justify-content:center;margin:0">' +
      `<main style="max-width:24rem;padding:1.5rem;text-align:center"><h1 style="font-size:1.15rem">${esc(title)}</h1>${body}</main></body></html>`,
    { status, headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store", "content-security-policy": PAGE_CSP, "x-content-type-options": "nosniff", "referrer-policy": "no-referrer", ...extra } },
  );
const btn = (href, label) => `<p><a href="${esc(href)}" style="display:inline-block;padding:.7rem 1.2rem;border-radius:10px;background:#ff7a1a;color:#000;text-decoration:none;font-weight:600">${esc(label)}</a></p>`;
const note = (text) => `<p style="color:#a0a0a0">${esc(text)}</p>`;
const clearCookie = `${COOKIE}=; Max-Age=0; Path=/; Secure; HttpOnly; SameSite=Lax`;

// ---- cookie (signed, so the claim code and challenge cannot be swapped) ---------------------------------------------------
async function sealCookie(env, payload) {
  const body = b64url(JSON.stringify(payload));
  return `${body}.${await hmacHex(env.TICKET_KEY, `pm-cookie1|${body}`)}`;
}
async function openCookie(env, header) {
  const raw = new RegExp(`(?:^|;\\s*)${COOKIE}=([^;]+)`).exec(header ?? "")?.[1];
  const [body, sig] = (raw ?? "").split(".");
  if (!body || !sig || !env.TICKET_KEY) return null;
  if (!safeEqual(sig, await hmacHex(env.TICKET_KEY, `pm-cookie1|${body}`))) return null;
  try {
    const p = JSON.parse(unb64url(body));
    return p.exp > Date.now() ? p : null;
  } catch {
    return null;
  }
}

/** `<nonce>.<exp seconds>.<challenge or ->.<hmac>`; the HMAC covers the PC's own host, so a ticket works only there. */
export async function makeTicket(env, origin, challenge, now = Date.now()) {
  const nonce = randomHex(16);
  const exp = Math.floor(now / 1000) + TICKET_SECS;
  const aud = new URL(origin).host;
  const c = challenge || "-";
  return `${nonce}.${exp}.${c}.${await hmacHex(env.TICKET_KEY, `pm-ticket1|${nonce}|${exp}|${aud}|${c}`)}`;
}

/** True when `ticket` is one this Worker made for `origin`'s host and has not run out. Does not spend anything: the PC does that. */
export async function ticketIsValid(env, origin, ticket, now = Date.now()) {
  const [nonce, exp, c, sig, extra] = String(ticket).split(".");
  const secs = Number(exp);
  if (extra !== undefined || !/^[0-9a-f]{32}$/.test(nonce ?? "") || !Number.isInteger(secs) || !c || !sig || ticket.length > 400) return false;
  if (secs * 1000 < now || secs * 1000 > now + 120_000) return false;
  return safeEqual(sig, await hmacHex(env.TICKET_KEY, `pm-ticket1|${nonce}|${exp}|${new URL(origin).host}|${c}`));
}

const configured = (env) => Boolean(env.DISCORD_CLIENT_ID && env.DISCORD_CLIENT_SECRET && env.TICKET_KEY && env.LINK_SECRET_SHA256);
const discordBase = (env) => (env.DISCORD_BASE || "https://discord.com").replace(/\/$/, "");

async function start(request, env, url) {
  if (!configured(env)) return page(503, "Not set up yet", note("Finish the Sign in with Discord setup on your PC first."));
  const c = url.searchParams.get("c") ?? "";
  if (c && !/^[A-Za-z0-9_-]{43}$/.test(c)) return page(400, "Bad request", note("Start again from the app."));
  const claim = url.searchParams.get("claim") ?? "";
  if (claim && !/^[A-Z0-9]{8,32}$/.test(claim)) return page(400, "Bad request", note("That claim code is not right."));
  const state = randomHex(16);
  const cookie = await sealCookie(env, { s: state, c, claim, exp: Date.now() + COOKIE_SECS * 1000 });
  const auth = new URL(`${discordBase(env)}/oauth2/authorize`);
  auth.search = new URLSearchParams({
    client_id: env.DISCORD_CLIENT_ID,
    redirect_uri: `${url.origin}/_pm/discord/callback`,
    response_type: "code",
    scope: "identify",
    state,
    // No prompt=none: Discord always shows its consent screen, so a flow some other app or page starts is never silent.
  }).toString();
  return new Response(null, { status: 302, headers: { location: auth.toString(), "set-cookie": `${COOKIE}=${cookie}; Max-Age=${COOKIE_SECS}; Path=/; Secure; HttpOnly; SameSite=Lax`, "cache-control": "no-store" } });
}

async function discordUserId(env, url, code) {
  const base = discordBase(env);
  // Discord's API rules require `DiscordBot ($url, $version)`, and a Worker's fetch sends no User-Agent of its own.
  const agent = `DiscordBot (${url.origin}, 1)`;
  const tokenRes = await fetch(`${base}/api/oauth2/token`, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded", accept: "application/json", "user-agent": agent },
    body: new URLSearchParams({
      grant_type: "authorization_code",
      code,
      redirect_uri: `${url.origin}/_pm/discord/callback`,
      client_id: env.DISCORD_CLIENT_ID,
      client_secret: env.DISCORD_CLIENT_SECRET,
    }).toString(),
  });
  if (!tokenRes.ok) return null;
  const access = (await tokenRes.json()).access_token;
  if (typeof access !== "string" || !access) return null;
  const me = await fetch(`${base}/api/users/@me`, { headers: { authorization: `Bearer ${access}`, "user-agent": agent } });
  if (!me.ok) return null;
  const id = (await me.json()).id;
  return typeof id === "string" && /^\d{1,25}$/.test(id) ? id : null;
}

async function callback(request, env, url) {
  const done = (r) => {
    r.headers.append("set-cookie", clearCookie);
    return r;
  };
  if (!configured(env)) return done(page(503, "Not set up yet", note("Finish the Sign in with Discord setup on your PC first.")));
  const session = await openCookie(env, request.headers.get("cookie"));
  const state = url.searchParams.get("state") ?? "";
  if (!session || !state || !safeEqual(state, session.s)) return done(page(400, "That sign-in expired", note("Start again from the app or the sign-in page.")));
  const code = url.searchParams.get("code") ?? "";
  if (url.searchParams.get("error") || !code || code.length > 200) return done(page(403, "Sign-in cancelled", note("Discord did not sign you in.")));
  let userId = null;
  try {
    userId = await discordUserId(env, url, code);
  } catch {
    userId = null;
  }
  if (!userId) return done(page(502, "Discord did not answer", note("Try again in a moment.")));
  const state0 = (await askBook(env, "/get")).body;

  if (session.claim) {
    const r = await askBook(env, "/bind-owner", { code_hash: await sha256Hex(session.claim), user_id: userId });
    if (r.status === 200) return done(page(200, "This Discord account now owns your Potato Bot", note("You can close this page and go back to your PC.")));
    const why = r.body.error === "owner_taken" ? "This Worker already has an owner. Reset the owner on your PC first." : "That claim code ran out or is not right. Press Claim again on your PC.";
    return done(page(403, "Not claimed", note(why)));
  }
  if (!state0.owner) return done(page(403, "No owner yet", note("Press Claim with my Discord on your PC first.")));
  if (state0.owner !== userId) return done(page(403, "This is not your Potato Bot", note("This Discord account may not sign in here.")));
  const origin = state0.origin;
  if (!origin || !QUICK_RE.test(origin)) return done(page(503, "Your PC is offline", note("Potato Bot is closed or the PC is asleep. Try again in a minute."), { "retry-after": "10" }));
  const ticket = await makeTicket(env, origin, session.c);
  if (!session.c) return done(new Response(null, { status: 302, headers: { location: `${origin}/_pm/discord-login?t=${ticket}`, "cache-control": "no-store", "referrer-policy": "no-referrer" } }));
  // The Android app: a page with one button (a custom link needs a tap). The app holds the secret half of the challenge.
  // No address in the link: the app asks this Worker where the PC is (/_pm/discord/where) so another app that catches the link learns nothing to redirect with.
  const open = `potatobot://discord?t=${encodeURIComponent(ticket)}`;
  return done(page(200, "Signed in", btn(open, "Open Potato Bot") + note("Tap the button to go back to the app.")));
}

/** The app's second step: "where is my PC for this ticket?" The ticket must be one this Worker just made for the registered address. */
async function where(request, env) {
  if (!configured(env)) return json(503, { error: "not_set_up" });
  if (!allowed(request.headers.get("cf-connecting-ip") ?? "unknown", Date.now())) return json(429, { error: "too_many_attempts" }, { "retry-after": "60" });
  let t = "";
  try {
    const text = await request.text();
    if (text.length <= MAX_BODY) t = String(JSON.parse(text).t ?? "");
  } catch {
    t = "";
  }
  const origin = (await askBook(env, "/get")).body.origin;
  if (!origin || !QUICK_RE.test(origin) || !(await ticketIsValid(env, origin, t))) return json(403, { error: "bad_ticket" });
  return json(200, { origin });
}

async function linkRoute(request, env, name) {
  if (request.method !== "POST") return json(405, { error: "method_not_allowed" });
  if (!["register", "reset", "claim-code", "owner-reset"].includes(name)) return json(404, { error: "not_found" });
  const declared = Number.parseInt(request.headers.get("content-length") ?? "0", 10);
  if (declared > MAX_BODY) return json(413, { error: "too_large" });
  const token = bearer(request.headers.get("authorization"));
  if (!token) return json(401, { error: "secret_required" });
  let input = {};
  try {
    const text = await request.text();
    if (text.length > MAX_BODY) return json(413, { error: "too_large" });
    input = (text && JSON.parse(text)) || {};
  } catch {
    return json(400, { error: "bad_json" });
  }
  const r = await askBook(env, `/${name}`, { hash: await sha256Hex(token), origin: input.origin, code_hash: input.code_hash, address: request.headers.get("cf-connecting-ip") ?? "unknown" });
  return json(r.status, r.body);
}

async function health(env) {
  const s = (await askBook(env, "/get")).body;
  return json(200, {
    ok: true,
    protocol: "pm-book/1",
    worker: NAME,
    linked: Boolean(s.origin),
    owner: Boolean(s.owner),
    claim_open: s.claim_open,
    // What the Worker actually holds, as fingerprints (never the values), so the app can check a change took effect.
    config: {
      client_id: await fingerprint("client_id", env.DISCORD_CLIENT_ID),
      client_secret: await fingerprint("client_secret", env.DISCORD_CLIENT_SECRET),
      ticket_key: await fingerprint("ticket_key", env.TICKET_KEY),
      link_secret: await fingerprint("link_secret", env.LINK_SECRET_SHA256),
    },
  });
}

const HOME = (env) =>
  page(200, "Potato Bot", btn("/_pm/discord/start", "Sign in with Discord") + note(configured(env) ? "Only the owner of this Potato Bot can sign in." : "Not set up yet. Finish setup on your PC."));

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const p = url.pathname;
    if (p === "/" || p === "") return request.method === "GET" ? HOME(env) : json(405, { error: "method_not_allowed" });
    if (p === "/_pm/health") return request.method === "GET" ? health(env) : json(405, { error: "method_not_allowed" });
    if (p.startsWith("/_pm/link/")) return linkRoute(request, env, p.slice(10));
    if (p === "/_pm/discord/where") return request.method === "POST" ? where(request, env) : json(405, { error: "method_not_allowed" });
    if (p === "/_pm/discord/start" || p === "/_pm/discord/callback") {
      if (request.method !== "GET") return json(405, { error: "method_not_allowed" });
      if (!allowed(request.headers.get("cf-connecting-ip") ?? "unknown", Date.now())) return page(429, "Too many tries", note("Wait a minute."), { "retry-after": "60" });
      return p.endsWith("start") ? start(request, env, url) : callback(request, env, url);
    }
    return json(404, { error: "not_found" });
  },
};
