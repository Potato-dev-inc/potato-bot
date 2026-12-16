// End-to-end proof on this machine: the real worker.js behind a real HTTP server (in-memory Durable Object), a fake Discord
// (authorize page, token and /users/@me over HTTP), and a browser that follows redirects with a cookie jar.
// Usage: node proof.mjs <out dir>. Writes transcript.txt and ticket.json (the ticket the PC door is then tested with).
import http from "node:http";
import fs from "node:fs";
import worker, { sha256Hex, hmacHex } from "./worker.js";
import { makeEnv, LINK_SECRET } from "./harness.mjs";

const out = process.argv[2] ?? ".";
fs.mkdirSync(out, { recursive: true });
const lines = [];
const say = (s) => { lines.push(s); console.log(s); };
const listen = (server) => new Promise((r) => server.listen(0, "127.0.0.1", () => r(server.address().port)));

// Fake Discord. The "browser" below picks which Discord account signs in by the code it is given.
const accounts = { "code-owner": "424242424242424242", "code-stranger": "999999999999999999" };
let nextAccount = "code-owner";
const discord = http.createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  if (url.pathname === "/oauth2/authorize") {
    if (url.searchParams.get("scope") !== "identify") { res.writeHead(400).end("scope"); return; }
    const back = new URL(url.searchParams.get("redirect_uri"));
    back.searchParams.set("code", nextAccount);
    back.searchParams.set("state", url.searchParams.get("state"));
    res.writeHead(302, { location: back.toString() }).end();
  } else if (url.pathname === "/api/oauth2/token") {
    let body = ""; for await (const c of req) body += c;
    const p = new URLSearchParams(body);
    if (p.get("client_secret") !== "fake-client-secret" || !accounts[p.get("code")]) { res.writeHead(400, { "content-type": "application/json" }).end('{"error":"invalid_grant"}'); return; }
    res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ access_token: "at-" + p.get("code"), token_type: "Bearer", scope: "identify" }));
  } else if (url.pathname === "/api/users/@me") {
    const code = (req.headers.authorization ?? "").replace("Bearer at-", "");
    accounts[code] ? res.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ id: accounts[code], username: "fake" })) : res.writeHead(401).end();
  } else res.writeHead(404).end();
});
const dPort = await listen(discord);

const env = await makeEnv({ DISCORD_CLIENT_SECRET: "fake-client-secret", DISCORD_BASE: `http://127.0.0.1:${dPort}` });
const web = http.createServer(async (req, res) => {
  let body = ""; for await (const c of req) body += c;
  const r = await worker.fetch(new Request(`http://127.0.0.1:${wPort}${req.url}`, { method: req.method, headers: req.headers, body: ["GET", "HEAD"].includes(req.method) ? undefined : body }), env);
  const headers = {};
  for (const [k, v] of r.headers) headers[k] = v;
  const cookies = r.headers.getSetCookie?.() ?? [];
  if (cookies.length) headers["set-cookie"] = cookies;
  res.writeHead(r.status, headers).end(Buffer.from(await r.arrayBuffer()));
});
const wPort = await listen(web);
const W = `http://127.0.0.1:${wPort}`;

/** A browser: follows redirects by hand (stopping at a non-local target), keeps cookies. */
async function browse(start) {
  let url = start, jar = "";
  for (let i = 0; i < 8; i += 1) {
    const r = await fetch(url, { redirect: "manual", headers: jar ? { cookie: jar } : {} });
    for (const c of r.headers.getSetCookie()) { const [pair] = c.split(";"); jar = c.includes("Max-Age=0") ? "" : pair; }
    const loc = r.headers.get("location");
    say(`  GET ${url.replace(/state=[0-9a-f]+/, "state=…")} -> ${r.status}${loc ? " -> " + loc.replace(/state=[0-9a-f]+/, "state=…").replace(/([?&])t=[^&]+/, "$1t=<ticket>") : ""}`);
    if (!loc || !loc.startsWith("http://127.0.0.1")) return { status: r.status, location: loc, text: await r.text() };
    url = loc;
  }
  throw new Error("too many redirects");
}
const link = (name, body) => fetch(`${W}/_pm/link/${name}`, { method: "POST", headers: { authorization: `Bearer ${LINK_SECRET}` }, body: JSON.stringify(body) }).then(async (r) => `${r.status} ${await r.text()}`);

const ORIGIN = "https://quiet-sky-1234.trycloudflare.com";
say("# 1. The PC registers its tunnel address and starts an owner claim");
say(`  register -> ${await link("register", { origin: ORIGIN })}`);
say(`  register an evil address -> ${await link("register", { origin: "https://evil.example.com" })}`);
const claim = "CLAIM7K2M9Q4";
say(`  claim-code -> ${await link("claim-code", { code_hash: await sha256Hex(claim) })}`);

say("# 2. A stranger tries to claim with a wrong code, then the owner claims with the right one");
nextAccount = "code-stranger";
say(`  stranger, wrong code -> ${(await browse(`${W}/_pm/discord/start?claim=WRONGCODE1`)).status}`);
nextAccount = "code-owner";
const claimed = await browse(`${W}/_pm/discord/start?claim=${claim}`);
say(`  owner claims -> ${claimed.status} (${/now owns/.test(claimed.text) ? "owner bound" : "NOT bound"})`);
nextAccount = "code-stranger";
say(`  stranger re-uses the claim code -> ${(await browse(`${W}/_pm/discord/start?claim=${claim}`)).status} (refused)`);

say("# 3. Sign in: stranger is turned away, owner is sent to the PC with a ticket");
const stranger = await browse(`${W}/_pm/discord/start`);
say(`  stranger -> ${stranger.status}, redirect: ${stranger.location ?? "none"}`);
nextAccount = "code-owner";
const ok = await browse(`${W}/_pm/discord/start`);
say(`  owner -> ${ok.status}, goes to ${new URL(ok.location).origin}${new URL(ok.location).pathname}`);
fs.writeFileSync(`${out}/ticket.json`, JSON.stringify({ ticketKey: env.TICKET_KEY, host: new URL(ORIGIN).host, location: ok.location }));

say("# 4. The Android app: the same login with a challenge gets a page with an open-app link, never a redirect");
const c = "Z".repeat(43);
const app = await browse(`${W}/_pm/discord/start?c=${c}`);
say(`  owner (app) -> ${app.status}, open-app link present: ${/href="potatobot:\/\/discord\?t=/.test(app.text)}`);

say("# 4b. A link relayed by another app with its own address (o=...) gets nothing: the app ignores o and asks the Worker");
const appTicket = decodeURIComponent(/potatobot:\/\/discord\?t=([^"&]+)/.exec(app.text)[1]);
say(`  the link carries an address: ${/trycloudflare|[?&]o=/.test(app.text)}`);
const ask = async (t) => { const r = await fetch(`${W}/_pm/discord/where`, { method: "POST", body: JSON.stringify({ t }) }); return `${r.status} ${await r.text()}`; };
say(`  where(real ticket) -> ${await ask(appTicket)}`);
const [n, e, cc] = appTicket.split(".");
const forged = `${n}.${e}.${cc}.${await hmacHex(env.TICKET_KEY, `pm-ticket1|${n}|${e}|attacker.trycloudflare.com|${cc}`)}`;
say(`  where(ticket re-signed for the attacker's own address) -> ${await ask(forged)}`);
say(`  where(tampered ticket) -> ${await ask(appTicket.slice(0, -1) + (appTicket.endsWith("0") ? "1" : "0"))}`);
say("# 5. Health shows fingerprints, never the secrets");
const health = await (await fetch(`${W}/_pm/health`)).text();
say(`  ${health}`);
for (const s of ["fake-client-secret", "ticket-key-for-tests", LINK_SECRET]) if (health.includes(s)) { say(`LEAK: ${s}`); process.exitCode = 1; }
fs.writeFileSync(`${out}/transcript.txt`, lines.join("\n") + "\n");
discord.close(); web.close();
