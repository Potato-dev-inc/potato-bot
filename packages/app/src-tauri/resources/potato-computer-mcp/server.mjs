// Potato Bot computer connector: an MCP server (stdio, newline-delimited JSON-RPC 2.0) that lets an outside agent
// use the bot's computer while Computer mode is on. Run as: node server.mjs --info <path to computer-agent.json>
// The link file is read on every call, so a new token (Computer mode turned off and on) is followed. Plain Node, no packages.
import { readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const HEADER = 'X-PM-Computer-Token';
const OFF = 'Turn on Computer mode in Potato Bot first.';

const ACTIONS = `An array of 1 to 24 actions, run in order on the bot's computer screen. Each action is an object with a "kind":
- click: {kind:"click", x, y, button?:"left"|"right"|"middle" (middle: Panacea only), double?:true}
- move: {kind:"move", x, y}
- drag: {kind:"drag", x, y, to_x, to_y}
- scroll: {kind:"scroll", x, y, direction?:"up"|"down"|"left"|"right", amount?:1-20}
- type: {kind:"type", text}
- key: {kind:"key", key:"Return" or "ctrl+c", modifiers?:["ctrl","alt","shift","super"]}
- wait: {kind:"wait", ms}
- focus: {kind:"focus", application:"chrome"|"terminal"|"files"|"editor"|"paint" (Panacea computer: "chrome" or "browser" (Google Chrome)|"firefox"|"terminal"|"files"|"editor"|"images"|"video"|"calculator"|"archive"|"writer"|"calc"|"impress"), uri?}
On the Panacea computer every window has a title bar: click the X at its top right to close it (or press alt+q to close the active window); the button next to it makes the window fill the screen.
x and y are pixels of the screenshot (top-left is 0,0).`;

const TOOLS = [
  { name: 'computer_status', action: 'status', description: "Says whether Computer mode is on and how big the bot's screen is.", inputSchema: { type: 'object', properties: {} } },
  { name: 'computer_screenshot', action: 'screenshot', description: "Takes a picture of the bot's computer screen.", inputSchema: { type: 'object', properties: {} } },
  {
    name: 'computer_act', action: 'act',
    description: `Clicks, types and presses keys on the bot's computer screen. ${ACTIONS}`,
    inputSchema: {
      type: 'object',
      properties: {
        actions: { type: 'array', items: { type: 'object', properties: { kind: { type: 'string' } }, required: ['kind'] }, minItems: 1, maxItems: 24, description: ACTIONS },
        screenshot: { type: 'boolean', description: 'Also return a fresh screenshot after the actions.' },
      },
      required: ['actions'],
    },
  },
  {
    name: 'computer_run', action: 'run',
    description: "Runs a shell command in the bot's computer (a Linux sandbox) as the user pm. Returns exitCode, stdout and stderr.",
    inputSchema: { type: 'object', properties: { command: { type: 'string' }, timeoutSec: { type: 'number', description: 'Seconds, at most 300. Default 30.' } }, required: ['command'] },
  },
];

const infoPath = (argv) => { const i = argv.indexOf('--info'); return i >= 0 ? argv[i + 1] : undefined; };

const text = (t, isError = false) => ({ content: [{ type: 'text', text: t }], ...(isError ? { isError: true } : {}) });

async function post(info, action, args) {
  let link;
  try { link = JSON.parse(readFileSync(info, 'utf8')); } catch { return { error: OFF }; }
  if (!link.url || !link.token) return { error: OFF };
  if (typeof link.url !== 'string' || !link.url.startsWith('http://127.0.0.1:')) return { error: 'The Potato Bot link file does not point to this PC, so it was not used.' };
  let res;
  try {
    res = await fetch(`${link.url}/${action}`, { method: 'POST', headers: { 'content-type': 'application/json', [HEADER]: link.token }, body: JSON.stringify(args ?? {}), signal: AbortSignal.timeout(330_000) });
  } catch { return { error: 'Potato Bot is not reachable. Open Potato Bot and turn on Computer mode.' }; }
  if (res.status === 403) return { error: OFF };
  const body = await res.json().catch(() => ({}));
  return res.ok ? { body } : { error: body.error || `Potato Bot answered ${res.status}.` };
}

export async function callTool(info, name, args) {
  const tool = TOOLS.find((t) => t.name === name);
  if (!tool) return text(`Unknown tool: ${name}`, true);
  if (!info) return text('The connector was started without --info.', true);
  const { body, error } = await post(info, tool.action, args);
  if (error) return text(error, true);
  const out = [];
  if (tool.action === 'screenshot') out.push({ type: 'image', data: body.data, mimeType: body.mime || 'image/png' });
  else {
    const { image, ...rest } = body;
    out.push({ type: 'text', text: JSON.stringify(rest) });
    if (image) out.push({ type: 'image', data: image.data, mimeType: image.mime || 'image/png' });
  }
  return { content: out, ...(body.ok === false ? { isError: true } : {}) };
}

export async function handle(info, msg) {
  const { id, method, params } = msg;
  if (id === undefined) return null; // a notification
  const ok = (result) => ({ jsonrpc: '2.0', id, result });
  switch (method) {
    case 'initialize':
      return ok({ protocolVersion: params?.protocolVersion || '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'potato-computer', version: '1.0.0' } });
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
    let msg;
    try { msg = JSON.parse(line); } catch { return send({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } }); }
    const reply = await handle(info, msg).catch((e) => ({ jsonrpc: '2.0', id: msg.id, error: { code: -32603, message: String(e?.message || e) } }));
    if (reply) send(reply);
  });
}
