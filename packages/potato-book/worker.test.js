import test from "node:test";
import assert from "node:assert/strict";
import { hits } from "./worker.js";
import { makeEnv, installFakeDiscord, register, claimCode, link, signIn, call, hmacHex, LINK_SECRET } from "./harness.mjs";

const ORIGIN = "https://quiet-sky-1234.trycloudflare.com";
const OWNER = "424242424242424242";
const C = "A".repeat(43);
let discord;
test.beforeEach(() => { hits.clear(); discord = installFakeDiscord({ owncode: OWNER, othercode: "999" }); });
test.afterEach(() => discord.restore());

async function claimed(env) {
  assert.equal((await register(env, ORIGIN)).status, 200);
  assert.equal((await claimCode(env, "CLAIM1234")).status, 200);
  const r = await signIn(env, { claim: "CLAIM1234", code: "owncode" });
  assert.equal(r.status, 200);
}

test("register needs the link secret and only takes trycloudflare addresses", async () => {
  const env = await makeEnv();
  assert.equal((await link(env, "register", { origin: ORIGIN }, "wrong")).status, 403);
  assert.equal((await call(env, "/_pm/link/register", { method: "POST", body: "{}" })).status, 401);
  for (const bad of ["https://evil.com", "http://a.trycloudflare.com", "https://a.trycloudflare.com.evil.com", "https://a.trycloudflare.com/x", "javascript:1"]) {
    assert.equal((await register(env, bad)).status, 400, bad);
  }
  assert.equal((await register(env, ORIGIN)).status, 200);
  assert.equal((await (await call(env, "/_pm/health")).json()).linked, true);
});

test("a Worker with no link secret refuses everything", async () => {
  const env = await makeEnv({ LINK_SECRET_SHA256: "" });
  assert.equal((await register(env, ORIGIN)).status, 403);
});

test("the first Discord login with the claim code binds the owner; later claims are refused", async () => {
  const env = await makeEnv();
  await register(env, ORIGIN);
  assert.equal((await claimCode(env, "CLAIM1234")).status, 200);
  const wrong = await signIn(env, { claim: "WRONGCODE", code: "othercode" });
  assert.equal(wrong.status, 403);
  assert.equal((await (await call(env, "/_pm/health")).json()).owner, false);
  assert.equal((await signIn(env, { claim: "CLAIM1234", code: "owncode" })).status, 200);
  assert.equal((await (await call(env, "/_pm/health")).json()).owner, true);
  // the code is spent, and a new one cannot be made while an owner exists
  assert.equal((await claimCode(env, "CLAIM5678")).status, 409);
  assert.equal((await signIn(env, { claim: "CLAIM1234", code: "othercode" })).status, 403);
  assert.equal((await link(env, "owner-reset", {})).status, 200);
  assert.equal((await (await call(env, "/_pm/health")).json()).owner, false);
});

test("an expired claim code does not bind", async () => {
  const env = await makeEnv();
  await claimCode(env, "CLAIM1234");
  const realNow = Date.now;
  Date.now = () => realNow() + 11 * 60_000;
  try { assert.equal((await signIn(env, { claim: "CLAIM1234", code: "owncode" })).status, 403); } finally { Date.now = realNow; }
});

test("only the owner passes, and is sent to the registered address with a ticket the PC can check", async () => {
  const env = await makeEnv();
  await claimed(env);
  const other = await signIn(env, { code: "othercode" });
  assert.equal(other.status, 403);
  assert.equal(other.headers.get("location"), null);
  const ok = await signIn(env, { code: "owncode" });
  assert.equal(ok.status, 302);
  const to = new URL(ok.headers.get("location"));
  assert.equal(to.origin, ORIGIN);
  assert.equal(to.pathname, "/_pm/discord-login");
  const [nonce, exp, c, sig] = to.searchParams.get("t").split(".");
  assert.equal(c, "-");
  assert.ok(Number(exp) - Date.now() / 1000 <= 60 && Number(exp) - Date.now() / 1000 > 50);
  assert.equal(sig, await hmacHex("ticket-key-for-tests", `pm-ticket1|${nonce}|${exp}|quiet-sky-1234.trycloudflare.com|-`));
});

test("the app flow gets a page with an open-app link that carries the ticket, never a redirect", async () => {
  const env = await makeEnv();
  await claimed(env);
  const r = await signIn(env, { c: C, code: "owncode" });
  assert.equal(r.status, 200);
  const html = await r.text();
  assert.match(html, /href="potatobot:\/\/discord\?t=[^"&]+"/);
  assert.ok(!html.includes("trycloudflare"), "the link carries no address");
  assert.match(decodeURIComponent(html), new RegExp(`\\.${C}\\.`));
  assert.match(r.headers.get("content-security-policy"), /default-src 'none'/);
});

test("state is bound to the cookie: a missing cookie, a wrong state or a forged cookie is refused", async () => {
  const env = await makeEnv();
  await claimed(env);
  assert.equal((await signIn(env, { code: "owncode", dropCookie: true })).status, 400);
  assert.equal((await signIn(env, { code: "owncode", stateOverride: "deadbeef" })).status, 400);
  const start = await call(env, "/_pm/discord/start");
  const cookie = start.headers.get("set-cookie");
  assert.match(cookie, /^__Host-pm_ds=/);
  assert.match(cookie, /HttpOnly/); assert.match(cookie, /Secure/); assert.match(cookie, /SameSite=Lax/); assert.match(cookie, /Path=\//);
  const state = new URL(start.headers.get("location")).searchParams.get("state");
  const forged = cookie.split(";")[0].replace(/\.[0-9a-f]+$/, ".00");
  assert.equal((await call(env, `/_pm/discord/callback?code=owncode&state=${state}`, { headers: { cookie: forged } })).status, 400);
});

test("the authorize link asks for identify only and the callback is the Worker's own", async () => {
  const env = await makeEnv();
  const start = await call(env, "/_pm/discord/start");
  const to = new URL(start.headers.get("location"));
  assert.equal(to.origin, "https://discord.test");
  assert.equal(to.searchParams.get("scope"), "identify");
  assert.equal(to.searchParams.get("redirect_uri"), "https://book.example.workers.dev/_pm/discord/callback");
  assert.equal(to.searchParams.get("client_id"), "111");
  assert.equal(to.searchParams.get("prompt"), null); // never silent
});

test("fail closed: any missing secret refuses every login path, and no owner refuses sign-in", async () => {
  for (const missing of ["DISCORD_CLIENT_ID", "DISCORD_CLIENT_SECRET", "TICKET_KEY", "LINK_SECRET_SHA256"]) {
    hits.clear();
    const env = await makeEnv({ [missing]: "" });
    assert.equal((await call(env, "/_pm/discord/start")).status, 503, missing);
    assert.equal((await call(env, "/_pm/discord/start?claim=CLAIM1234")).status, 503, missing);
    assert.equal((await call(env, "/_pm/discord/callback?code=owncode&state=x")).status, 503, missing);
  }
  const env = await makeEnv({ LINK_SECRET_SHA256: "" });
  for (const name of ["register", "reset", "claim-code", "owner-reset"]) assert.equal((await link(env, name, {})).status, 403, name);
  const fresh = await makeEnv();
  await register(fresh, ORIGIN);
  assert.equal((await signIn(fresh, { code: "owncode" })).status, 403); // nobody claimed it yet
});

test("the client secret goes only to Discord's token call, and nobody else gets a redirect", async () => {
  const env = await makeEnv();
  await claimed(env);
  await signIn(env, { code: "owncode" });
  const token = discord.seen.filter((s) => s.path === "/api/oauth2/token").pop();
  assert.match(token.body, /client_secret=client-secret-for-tests/);
  const health = JSON.stringify(await (await call(env, "/_pm/health")).json());
  for (const secret of ["client-secret-for-tests", "ticket-key-for-tests", LINK_SECRET]) assert.ok(!health.includes(secret));
  assert.match(health, /"client_secret":"[0-9a-f]{12}"/);
});

test("offline PC, bad challenge and Discord failure give plain pages", async () => {
  const env = await makeEnv();
  await claimCode(env, "CLAIM1234");
  await signIn(env, { claim: "CLAIM1234", code: "owncode" });
  assert.equal((await signIn(env, { code: "owncode" })).status, 503); // never registered
  assert.equal((await call(env, `/_pm/discord/start?c=short`)).status, 400);
  await register(env, ORIGIN);
  assert.equal((await signIn(env, { code: "unknown-code" })).status, 502);
});

test("health shows what the Worker holds so a changed secret can be checked", async () => {
  const a = await (await call(await makeEnv(), "/_pm/health")).json();
  const b = await (await call(await makeEnv({ DISCORD_CLIENT_SECRET: "other" }), "/_pm/health")).json();
  assert.notEqual(a.config.client_secret, b.config.client_secret);
  assert.equal(a.config.client_id, b.config.client_id);
  const none = await (await call(await makeEnv({ DISCORD_CLIENT_SECRET: "" }), "/_pm/health")).json();
  assert.equal(none.config.client_secret, null);
});

const where = (env, t) => call(env, "/_pm/discord/where", { method: "POST", body: JSON.stringify({ t }) });
const ticketOf = async (env, c) => {
  const r = await signIn(env, { c, code: "owncode" });
  return decodeURIComponent(/potatobot:\/\/discord\?t=([^"&]+)/.exec(await r.text())[1]);
};

test("the app asks the Worker where the PC is, and only a ticket this Worker just made gets the address", async () => {
  const env = await makeEnv();
  await claimed(env);
  const t = await ticketOf(env, C);
  const r = await where(env, t);
  assert.equal(r.status, 200);
  assert.deepEqual(await r.json(), { origin: ORIGIN });
});

test("a ticket forged or relayed does not get the address: bad signature, expired, wrong host, junk", async () => {
  const env = await makeEnv();
  await claimed(env);
  const t = await ticketOf(env, C);
  const [nonce, exp, c] = t.split(".");
  for (const bad of ["", "junk", t.slice(0, -1) + (t.endsWith("0") ? "1" : "0"), `${nonce}.${exp}.${c}.${"0".repeat(64)}`, t + ".x"]) assert.equal((await where(env, bad)).status, 403, bad);
  // a ticket the same key signed for a DIFFERENT host (another PC's address) is refused
  const other = `${nonce}.${exp}.${c}.${await hmacHex("ticket-key-for-tests", `pm-ticket1|${nonce}|${exp}|attacker.trycloudflare.com|${c}`)}`;
  assert.equal((await where(env, other)).status, 403);
  // a different ticket key (a Worker of someone else)
  const wrongKey = `${nonce}.${exp}.${c}.${await hmacHex("not-the-key", `pm-ticket1|${nonce}|${exp}|quiet-sky-1234.trycloudflare.com|${c}`)}`;
  assert.equal((await where(env, wrongKey)).status, 403);
  // expired
  const realNow = Date.now;
  Date.now = () => realNow() + 61_000;
  try { assert.equal((await where(env, t)).status, 403); } finally { Date.now = realNow; }
});

test("where gives nothing when no PC is registered or the Worker is not set up", async () => {
  const env = await makeEnv();
  await claimCode(env, "CLAIM1234");
  await signIn(env, { claim: "CLAIM1234", code: "owncode" });
  assert.equal((await where(env, "a.b.c.d")).status, 403);
  assert.equal((await where(await makeEnv({ TICKET_KEY: "" }), "x")).status, 503);
  assert.equal((await call(env, "/_pm/discord/where")).status, 405);
});
