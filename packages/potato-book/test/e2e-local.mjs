// Sign in with Discord, end to end on this machine: `npm run e2e -w potato-book`.
//
// Real: worker.js and its SQLite Durable Object in workerd (miniflare). Fake: Discord (HTTP) and the PC (an HTTP server that
// follows potato/phone/discord.rs and gate.rs). Nothing leaves loopback; trycloudflare names are routed to the fake PC.
// With PM_E2E_RUST=1 a ticket from this Worker is also fed to the real Rust door (cargo test).
import test from "node:test";
import assert from "node:assert/strict";
import { createHash, createHmac, randomBytes } from "node:crypto";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { Miniflare } from "miniflare";

const here = path.dirname(fileURLToPath(import.meta.url));
const src = (p) => fs.readFileSync(path.join(here, "..", "..", p), "utf8");

const WORKER = "https://potato-book.e2e.workers.dev";
const HOST = "quiet-sky-1234.trycloudflare.com";
const ORIGIN = `https://${HOST}`;
const [OWNER, STRANGER] = ["424242424242424242", "999999999999999999"];
const [LINK_SECRET, TICKET_KEY, CLIENT_SECRET] = [1, 2, 3].map(() => randomBytes(32).toString("hex"));
const CLIENT_ID = "111";

const sha = (s, enc = "hex") => createHash("sha256").update(s).digest(enc);
const sign = (key, nonce, exp, host, c) => createHmac("sha256", key).update(`pm-ticket1|${nonce}|${exp}|${host}|${c}`).digest("hex");
const forge = ({ key = TICKET_KEY, exp = Math.floor(Date.now() / 1000) + 60, host = HOST, c = "-" } = {}) => {
  const nonce = randomBytes(16).toString("hex");
  return `${nonce}.${exp}.${c}.${sign(key, nonce, exp, host, c)}`;
};
let ips = 0;
const newIp = () => `203.0.113.${(ips += 1)}`; // one address per "device", so the per-address limits stay out of the way
const listen = (server) => new Promise((r) => server.listen(0, "127.0.0.1", () => r(server.address().port)));
const body = async (req) => {
  let text = "";
  for await (const chunk of req) text += chunk;
  return text;
};

// ---- fake Discord ----------------------------------------------------------------------------------------------------
const grants = new Map(); // code or access token -> { user, redirect }
let tokenCalls = 0;
const discord = http.createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  const reply = (status, value) => res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(value));
  if (url.pathname === "/oauth2/authorize") {
    const q = url.searchParams;
    if (q.get("scope") !== "identify" || q.get("client_id") !== CLIENT_ID || q.get("response_type") !== "code") return reply(400, {});
    const code = randomBytes(12).toString("hex");
    grants.set(code, { user: req.headers["x-fake-user"], redirect: q.get("redirect_uri") });
    return res.writeHead(302, { location: `${q.get("redirect_uri")}?code=${code}&state=${q.get("state")}` }).end();
  }
  // Discord asks every API client to name itself; calls without it can be blocked.
  if (!/^DiscordBot \(/.test(req.headers["user-agent"] ?? "")) return reply(403, { message: "no user agent" });
  if (url.pathname === "/api/oauth2/token") {
    tokenCalls += 1;
    const p = new URLSearchParams(await body(req));
    const grant = grants.get(p.get("code"));
    grants.delete(p.get("code"));
    if (!grant || p.get("client_secret") !== CLIENT_SECRET || p.get("redirect_uri") !== grant.redirect) return reply(400, { error: "invalid_grant" });
    const access = randomBytes(12).toString("hex");
    grants.set(access, grant);
    return reply(200, { access_token: access, token_type: "Bearer", scope: "identify" });
  }
  const grant = grants.get((req.headers.authorization ?? "").replace("Bearer ", ""));
  return url.pathname === "/api/users/@me" && grant ? reply(200, { id: grant.user }) : reply(401, {});
});

// ---- fake PC (the rules of discord.rs / gate.rs; the real door is covered by PM_E2E_RUST and cargo test) -------------
const spent = new Set();
const swaps = new Map();
const sessions = new Set();
function checkTicket(host, ticket, verifier) {
  const [nonce, exp, c, sig, extra] = ticket.split(".");
  const now = Math.floor(Date.now() / 1000);
  if (extra !== undefined || !sig || sig !== sign(TICKET_KEY, nonce, exp, host, c)) return false;
  if (now > Number(exp) || Number(exp) > now + 120 || spent.has(nonce)) return false;
  if (c !== "-" && (!verifier || sha(verifier, "base64url") !== c)) return false;
  spent.add(nonce);
  return true;
}
const pc = http.createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  const json = (status, value) => res.writeHead(status, { "content-type": "application/json" }).end(JSON.stringify(value));
  if (req.headers.host !== HOST) return json(421, { error: "bad_host" });
  if (url.pathname === "/_pm/discord-login") {
    if (!checkTicket(req.headers.host, url.searchParams.get("t") ?? "", url.searchParams.get("v"))) return json(403, {});
    const code = randomBytes(24).toString("hex");
    swaps.set(code, randomBytes(24).toString("hex"));
    return res.writeHead(302, { location: `/#/discord/${code}` }).end();
  }
  if (url.pathname === "/api/discord/exchange") {
    if (req.headers["x-potato-phone"] !== "1") return json(403, {});
    const { code } = JSON.parse(await body(req));
    const token = swaps.get(code);
    if (!token) return json(403, { error: "bad_code" });
    swaps.delete(code);
    sessions.add(token);
    return json(200, { token });
  }
  return sessions.has((req.headers.authorization ?? "").replace("Bearer ", "")) ? json(200, {}) : json(401, {});
});

// ---- the Worker and the people who call it -------------------------------------------------------------------------
let mf;
let discordUrl;
let pcPort;
const worker = (p, { ip = newIp(), headers = {}, ...init } = {}) => mf.dispatchFetch(WORKER + p, { redirect: "manual", ...init, headers: { "cf-connecting-ip": ip, ...headers } });
const link = (name, value, secret = LINK_SECRET) => worker(`/_pm/link/${name}`, { method: "POST", headers: { authorization: `Bearer ${secret}` }, body: JSON.stringify(value) });
const health = async () => (await worker("/_pm/health")).json();
const where = async (t) => {
  const r = await worker("/_pm/discord/where", { method: "POST", body: JSON.stringify({ t }) });
  return [r.status, await r.text()];
};

/** First half of a sign-in: Worker -> Discord consent -> the callback address the browser is sent back to, plus its cookie. */
async function consent(user, query = "") {
  const ip = newIp();
  const start = await worker(`/_pm/discord/start${query}`, { ip });
  assert.equal(start.status, 302);
  const setCookie = start.headers.get("set-cookie");
  assert.match(setCookie, /^__Host-pm_ds=[^;]+; Max-Age=600; Path=\/; Secure; HttpOnly; SameSite=Lax$/);
  const authorize = start.headers.get("location");
  assert.ok(authorize.startsWith(discordUrl));
  const back = new URL((await fetch(authorize, { redirect: "manual", headers: { "x-fake-user": user } })).headers.get("location"));
  assert.equal(back.origin + back.pathname, `${WORKER}/_pm/discord/callback`);
  return { ip, path: back.pathname + back.search, cookie: setCookie.split(";")[0] };
}
const finish = ({ ip, path: p, cookie }) => worker(p, { ip, headers: cookie ? { cookie } : {} });
const signIn = async (user, query) => finish(await consent(user, query));

/** A phone talking to the tunnel name; DNS here is "everything goes to the fake PC". */
function toPc(url, { method = "GET", headers = {}, value } = {}) {
  const u = new URL(url, ORIGIN);
  return new Promise((resolve, reject) => {
    const req = http.request({ host: "127.0.0.1", port: pcPort, method, path: u.pathname + u.search, headers: { host: u.host, ...headers } }, async (res) => resolve({ status: res.statusCode, location: res.headers.location, text: await body(res) }));
    req.on("error", reject);
    req.end(value);
  });
}
const exchange = (code) => toPc("/api/discord/exchange", { method: "POST", headers: { "x-potato-phone": "1" }, value: JSON.stringify({ code }) });

// The same shape the PC's start_claim makes: 12 characters without look-alikes.
const claimText = () => [...randomBytes(12)].map((b) => "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"[b % 32]).join("");
async function openClaim() {
  const claim = claimText();
  assert.equal((await link("claim-code", { code_hash: sha(claim) })).status, 200);
  return claim;
}

test.before(async () => {
  discordUrl = `http://127.0.0.1:${await listen(discord)}`;
  pcPort = await listen(pc);
  // Deploy what the app deploys: same compatibility date, SQLite-backed `Book` bound as BOOK, the four secrets.
  const compatibilityDate = /"compatibility_date": "([\d-]+)"/.exec(src("app/src-tauri/src/potato/phone/discord_setup.rs"))[1];
  mf = new Miniflare({
    modules: true,
    cf: false, // otherwise miniflare downloads request.cf from the internet
    scriptPath: path.join(here, "..", "worker.js"),
    compatibilityDate,
    durableObjects: { BOOK: { className: "Book", useSQLite: true } },
    bindings: { DISCORD_CLIENT_ID: CLIENT_ID, DISCORD_CLIENT_SECRET: CLIENT_SECRET, TICKET_KEY, LINK_SECRET_SHA256: sha(LINK_SECRET), DISCORD_BASE: discordUrl },
  });
  await mf.ready;
});
test.after(async () => {
  await mf?.dispose();
  discord.close();
  pc.close();
});

test("this script signs tickets like the PC does", () => {
  assert.equal(sign("ticket-key-for-tests", "00112233445566778899aabbccddeeff", 2000000000, HOST, "-"), "d82f86c386260cb69685029e9dd58721dd1f209b92f1751203eada917396813c");
});

test("owner setup: the PC links its address, claims once, and the claim code cannot be used again", async () => {
  assert.equal((await link("register", { origin: ORIGIN }, "wrong")).status, 403);
  for (const bad of ["https://evil.example.com", `${ORIGIN}.evil.com`, `${ORIGIN}/x`, `http://${HOST}`]) assert.equal((await link("register", { origin: bad })).status, 400, bad);
  assert.equal((await link("register", { origin: ORIGIN })).status, 200);
  assert.equal((await link("register", null)).status, 400, "a null body is a refusal, not a crash");
  const claim = await openClaim();
  assert.equal((await signIn(STRANGER, `?claim=${claimText()}`)).status, 403);
  assert.equal((await health()).owner, false);
  assert.match(await (await signIn(OWNER, `?claim=${claim}`)).text(), /now owns/);
  assert.equal((await signIn(STRANGER, `?claim=${claim}`)).status, 403, "replayed claim code");
  assert.equal((await link("claim-code", { code_hash: sha(claimText()) })).status, 409);
  const h = await health();
  assert.deepEqual([h.linked, h.owner, h.claim_open], [true, true, false]);
  for (const secret of [CLIENT_SECRET, TICKET_KEY, LINK_SECRET]) assert.ok(!JSON.stringify(h).includes(secret));
});

test("two people finishing the same claim at once: exactly one becomes owner", async () => {
  assert.equal((await link("owner-reset", {})).status, 200);
  const claim = await openClaim();
  const both = [await consent(OWNER, `?claim=${claim}`), await consent(STRANGER, `?claim=${claim}`)];
  const statuses = (await Promise.all(both.map(finish))).map((r) => r.status);
  assert.deepEqual([...statuses].sort(), [200, 403]);
  // hand it back to the owner for the rest of the file
  assert.equal((await link("owner-reset", {})).status, 200);
  assert.equal((await signIn(OWNER, `?claim=${await openClaim()}`)).status, 200);
});

test("the state is bound to the cookie, and a refused callback never reaches Discord", async () => {
  const [a, b] = [await consent(OWNER), await consent(OWNER)];
  const before = tokenCalls;
  for (const [why, flow] of [
    ["no cookie", { ...a, cookie: "" }],
    ["another flow's cookie", { ...a, cookie: b.cookie }],
    ["wrong state", { ...a, path: a.path.replace(/state=\w+/, "state=deadbeef") }],
    ["forged cookie", { ...a, cookie: a.cookie.replace(/\.\w+$/, ".00") }],
  ]) {
    const r = await finish(flow);
    assert.equal(r.status, 400, why);
    assert.equal(r.headers.get("location"), null, why);
  }
  assert.equal(tokenCalls, before);
});

test("browser: sign in -> ticket -> PC door -> exchange code -> session, each step once", async () => {
  const stranger = await signIn(STRANGER);
  assert.equal(stranger.status, 403);
  assert.equal(stranger.headers.get("location"), null);

  const ok = await signIn(OWNER);
  assert.equal(ok.status, 302);
  const door = new URL(ok.headers.get("location"));
  assert.equal(door.origin + door.pathname, `${ORIGIN}/_pm/discord-login`);
  const t = door.searchParams.get("t");
  assert.equal(t.split(".")[3], sign(TICKET_KEY, ...t.split(".").slice(0, 2), HOST, "-"));

  assert.equal((await toPc(door.href.replace(HOST, "evil.example.com"))).status, 421, "wrong Host header");
  const first = await toPc(door.href);
  assert.equal(first.status, 302);
  const code = /^#\/discord\/([A-Za-z0-9]{16,64})$/.exec(first.location.slice(1))[1]; // what phone/app.js accepts
  const swap = await exchange(code);
  assert.equal(swap.status, 200);
  assert.equal((await toPc("/api/me", { headers: { authorization: `Bearer ${JSON.parse(swap.text).token}` } })).status, 200);
  assert.equal((await exchange(code)).status, 403, "replayed exchange code");
  assert.equal((await toPc(door.href)).status, 403, "replayed ticket");
});

test("Android: ticket only in the app link, the Worker says where, the PC wants the verifier", async () => {
  const v = randomBytes(32).toString("base64url");
  const c = sha(v, "base64url");
  const page = await signIn(OWNER, `?c=${c}`);
  assert.equal(page.status, 200);
  assert.equal(page.headers.get("location"), null);
  const html = await page.text();
  assert.ok(!html.includes("trycloudflare"));
  const t = decodeURIComponent(/href="potatobot:\/\/discord\?t=([^"&]+)"/.exec(html)[1]);
  assert.equal(t.split(".")[2], c);
  const javaShape = /Pattern TICKET = Pattern\.compile\("(.+)"\)/.exec(src("android/src/main/java/xyz/v7ren/potatobot/Logic.java"));
  assert.match(t, new RegExp(`^(?:${javaShape[1]})$`), "the app accepts the ticket");

  assert.deepEqual(await where(t), [200, JSON.stringify({ origin: ORIGIN })]); // the exact shape Logic.parseWhere reads
  const door = `${ORIGIN}/_pm/discord-login?t=${t}`;
  assert.equal((await toPc(door)).status, 403, "no verifier");
  assert.equal((await toPc(`${door}&v=${"w".repeat(43)}`)).status, 403, "wrong verifier");
  assert.equal((await toPc(`${door}&v=${v}`)).status, 302);
  assert.equal((await toPc(`${door}&v=${v}`)).status, 403, "replayed");
});

test("expired, forged and wrong-host tickets get no address and no session", async () => {
  const now = Math.floor(Date.now() / 1000);
  const good = forge();
  for (const [why, t] of [
    ["expired", forge({ exp: now - 5 })],
    ["too far ahead", forge({ exp: now + 600 })],
    ["another key", forge({ key: "not-the-key" })],
    ["signed for another host", forge({ host: "attacker.trycloudflare.com" })],
    ["flipped signature", good.slice(0, -1) + (good.endsWith("0") ? "1" : "0")],
    ["junk", "junk"],
  ]) {
    assert.equal((await where(t))[0], 403, why);
    assert.equal((await toPc(`/_pm/discord-login?t=${t}`)).status, 403, why);
  }
});

test("a new tunnel address kills old tickets at the Worker; owner reset ends sign-in", async () => {
  const old = forge();
  assert.equal((await link("register", { origin: "https://new-name-99.trycloudflare.com" })).status, 200);
  assert.equal((await where(old))[0], 403);
  assert.equal((await signIn(OWNER)).headers.get("location").startsWith("https://new-name-99.trycloudflare.com/_pm/discord-login?t="), true);
  assert.equal((await link("register", { origin: ORIGIN })).status, 200);
  assert.equal((await link("owner-reset", {})).status, 200);
  assert.equal((await signIn(OWNER)).status, 403);
});

test("one address hammering the sign-in is slowed down", async () => {
  const statuses = [];
  for (let i = 0; i < 31; i += 1) statuses.push((await worker("/_pm/discord/start", { ip: "198.51.100.1" })).status);
  assert.deepEqual([statuses[29], statuses[30]], [302, 429]);
});

test("the real Rust door accepts this Worker's browser and Android tickets once", { skip: !process.env.PM_E2E_RUST && "set PM_E2E_RUST=1 (compiles the app)" }, async () => {
  const name = "a_ticket_made_by_the_real_worker_is_accepted_end_to_end";
  const cargo = (args, env = {}) => spawnSync("cargo", ["test", "--lib", name, ...args], { cwd: path.join(here, "..", "..", "app", "src-tauri"), env: { ...process.env, ...env }, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  const built = cargo(["--no-run"]); // compile first: the ticket made below only lives 60 seconds
  assert.equal(built.status, 0, built.stderr.slice(-3000));

  assert.equal((await signIn(OWNER, `?claim=${await openClaim()}`)).status, 200);
  const v = randomBytes(32).toString("base64url");
  const app = await (await signIn(OWNER, `?c=${sha(v, "base64url")}`)).text();
  const locations = [
    (await signIn(OWNER)).headers.get("location"),
    `${ORIGIN}/_pm/discord-login?t=${/potatobot:\/\/discord\?t=([^"&]+)/.exec(app)[1]}&v=${v}`, // as Logic.discordLoginUrl builds it
  ];
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pm-e2e-"));
  try {
    for (const location of locations) {
      const file = path.join(dir, "ticket.json");
      fs.writeFileSync(file, JSON.stringify({ ticketKey: TICKET_KEY, host: HOST, location })); // a throwaway test key
      const run = cargo([], { PM_DISCORD_TICKET_FILE: file });
      assert.equal(run.status, 0, `${run.stdout}\n${run.stderr}`.slice(-3000));
      assert.match(run.stdout, new RegExp(`${name} \\.\\.\\. ok`));
    }
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
