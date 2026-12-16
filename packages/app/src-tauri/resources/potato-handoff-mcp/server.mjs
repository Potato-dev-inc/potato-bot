// Potato Handoff connector: an MCP server (stdio, newline-delimited JSON-RPC 2.0) that hands jobs to the owner's
// Potato Bot. Run as: node server.mjs --info <path to handoff.json>, with the key in env POTATO_HANDOFF_KEY.
// The link file is read on every call, so a new address is followed. Plain Node, no packages.
import { readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const HEADER = 'X-PM-Handoff-Key';
const URL_RE = /^http:\/\/127\.0\.0\.1:\d+\/potato\/handoff\/v1$/;
const KEY_RE = /^ph_[0-9a-f]{64}$/;
const MAX_LINE = 1024 * 1024;
const NO_LINK = 'Potato Bot has not written its link file yet. Open Potato Bot on this computer.';
const NOT_HERE = 'The Potato Bot link file does not point to this PC, so it was not used.';
const NO_KEY = 'This connection has no valid key. Make a new one in Potato Bot.';
const REFUSED = 'Potato Bot refused this connection. The owner may have switched it off or removed it.';
const OFF = 'Job handoff is off in Potato Bot.';
const UNREACHABLE = 'Potato Bot is not reachable. Open Potato Bot on this computer.';

// Limits follow the handoff spec (characters).
const S = (minLength, maxLength) => ({ type: 'string', minLength, maxLength });
const LINKS = { type: 'array', maxItems: 10, items: S(1, 500) };
const obj = (properties, required) => ({ type: 'object', properties, required, additionalProperties: false });

const TOOLS = [
  {
    name: 'handoff_job', action: 'handoff_job',
    description: "Hand a job to the owner's Potato Bot, which does it and sends back a result. The owner must accept each job first. Do not send passwords, keys or private data: the owner sees every job. Returns a job id to check with job_status.",
    inputSchema: obj({ title: S(1, 200), goal: S(1, 20000), doneSoFar: S(0, 20000), left: S(0, 20000), deadline: S(0, 100), links: LINKS, to: S(0, 80) }, ['title', 'goal']),
  },
  {
    name: 'request_new_group', action: 'request_new_group',
    description: "Ask the owner to make a new group of Potato Bot bots for a job. The owner sees the request and picks the bots. Do not send passwords, keys or private data. Returns a job id.",
    inputSchema: obj({ name: S(1, 60), roles: { type: 'array', minItems: 1, maxItems: 10, items: S(1, 200) }, job: S(1, 20000) }, ['name', 'roles', 'job']),
  },
  {
    name: 'job_status', action: 'job_status',
    description: 'Say where a job handed to Potato Bot is now: waiting, working, question, needs_owner, done, declined or stopped.',
    inputSchema: obj({ id: S(1, 64) }, ['id']),
  },
  {
    name: 'get_result', action: 'get_result',
    description: 'Get the result of a job. Only gives it once job_status says the job is done.',
    inputSchema: obj({ id: S(1, 64) }, ['id']),
  },
  {
    name: 'answer_question', action: 'answer_question',
    description: 'Answer a question the job is asking. Only works while job_status says the job has a question.',
    inputSchema: obj({ id: S(1, 64), text: S(1, 4000) }, ['id', 'text']),
  },
];

const INSTRUCTIONS = "This hands jobs to the owner's Potato Bot, and the owner must accept each job before a bot works on it. After you send a job, ask job_status about once a minute until it is done or stopped. Then call get_result.";

const infoPath = (argv) => { const i = argv.indexOf('--info'); return i >= 0 ? argv[i + 1] : undefined; };

const text = (t, isError = false) => ({ content: [{ type: 'text', text: t }], ...(isError ? { isError: true } : {}) });

// The key must never reach the caller, even if the app echoes it back.
const redact = (s, key) => s.split(key).join('[hidden]');

function readLink(info) {
  let link;
  try { link = JSON.parse(readFileSync(info, 'utf8')); } catch { return { error: NO_LINK }; }
  if (typeof link?.url !== 'string' || !link.url) return { error: NO_LINK };
  if (!URL_RE.test(link.url)) return { error: NOT_HERE };
  return { url: link.url };
}

export async function callTool(info, name, args) {
  const tool = TOOLS.find((t) => t.name === name);
  if (!tool) return text(`Unknown tool: ${name}`, true);
  if (!info) return text('The connector was started without --info.', true);
  const link = readLink(info);
  if (link.error) return text(link.error, true);
  const key = process.env.POTATO_HANDOFF_KEY ?? '';
  if (!KEY_RE.test(key)) return text(NO_KEY, true);

  const input = args && typeof args === 'object' && !Array.isArray(args) ? args : {};
  const known = Object.keys(tool.inputSchema.properties);
  const body = Object.fromEntries(Object.entries(input).filter(([k]) => known.includes(k)));

  let res, raw;
  try {
    res = await fetch(`${link.url}/${tool.action}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', [HEADER]: key },
      body: JSON.stringify(body),
      redirect: 'error',
      signal: AbortSignal.timeout(30_000),
    });
    raw = await res.text();
  } catch { return text(UNREACHABLE, true); }

  if (res.status === 403) return text(REFUSED, true);
  let json = {};
  try { const p = JSON.parse(raw); if (p && typeof p === 'object') json = p; } catch { /* not JSON */ }
  if (res.status === 404 && !json.code) return text(OFF, true);
  if (res.ok) return text(redact(raw, key));
  const error = typeof json.error === 'string' && json.error ? json.error : `Potato Bot answered ${res.status}.`;
  return text(redact(error, key), true);
}

export async function handle(info, msg) {
  if (!msg || typeof msg !== 'object' || Array.isArray(msg)) {
    return { jsonrpc: '2.0', id: null, error: { code: -32600, message: 'Invalid request.' } };
  }
  const { id, method, params } = msg;
  if (id === undefined) return null; // a notification
  const ok = (result) => ({ jsonrpc: '2.0', id, result });
  switch (method) {
    case 'initialize':
      return ok({ protocolVersion: params?.protocolVersion || '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'potato-handoff', version: '1.0.0' }, instructions: INSTRUCTIONS });
    case 'ping': return ok({});
    case 'tools/list': return ok({ tools: TOOLS.map(({ action, ...t }) => t) });
    case 'tools/call': return ok(await callTool(info, params?.name, params?.arguments));
    default: return { jsonrpc: '2.0', id, error: { code: -32601, message: `Method not found: ${method}` } };
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const info = infoPath(process.argv);
  const send = (m) => process.stdout.write(`${JSON.stringify(m)}\n`);
  createInterface({ input: process.stdin }).on('line', async (line) => {
    if (!line.trim()) return;
    if (Buffer.byteLength(line) > MAX_LINE) return send({ jsonrpc: '2.0', id: null, error: { code: -32600, message: 'Message too large.' } });
    let msg;
    try { msg = JSON.parse(line); } catch { return send({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } }); }
    const reply = await handle(info, msg).catch((e) => ({ jsonrpc: '2.0', id: msg?.id ?? null, error: { code: -32603, message: String(e?.message || e) } }));
    if (reply) send(reply);
  });
}
