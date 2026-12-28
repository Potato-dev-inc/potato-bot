// The bot's tools for an agent running on this PC: an MCP server (stdio, newline-delimited JSON-RPC 2.0) that forwards every call to
// Potato Bot, which runs it in the bot's own computer after its normal checks. Run as: node server.mjs --info <link file>. The file
// holds the address and the run's token; it is read on every call and removed when the run ends. The tools come from Potato Bot.
// Plain Node, no packages.
import { readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { pathToFileURL } from 'node:url';

const HEADER = 'X-PM-Bot-Tools-Token';

const CLOSED = 'This run has ended, so its tools are closed.';

async function post(info, action, body) {
  let link;
  try { link = JSON.parse(readFileSync(info, 'utf8')); } catch { return { error: CLOSED }; }
  if (typeof link.url !== 'string' || !link.url.startsWith('http://127.0.0.1:') || !link.token) return { error: 'These tools are not available.' };
  let res;
  try {
    res = await fetch(`${link.url}/${action}`, { method: 'POST', headers: { 'content-type': 'application/json', [HEADER]: link.token }, body: JSON.stringify(body), signal: AbortSignal.timeout(290_000) });
  } catch { return { error: 'Potato Bot did not answer.' }; }
  if (!res.ok) return { error: res.status === 403 ? CLOSED : `Potato Bot answered ${res.status}.` };
  return { body: await res.json().catch(() => ({})) };
}

const content = (text, isError = false) => ({ content: [{ type: 'text', text }], ...(isError ? { isError: true } : {}) });

export async function handle(info, msg) {
  const { id, method, params } = msg;
  if (id === undefined) return null; // a notification
  const ok = (result) => ({ jsonrpc: '2.0', id, result });
  switch (method) {
    case 'initialize':
      return ok({ protocolVersion: params?.protocolVersion || '2024-11-05', capabilities: { tools: {} }, serverInfo: { name: 'potato-bot-tools', version: '1.0.0' } });
    case 'ping': return ok({});
    case 'tools/list': {
      const { body } = await post(info, 'list', {});
      return ok({ tools: body?.tools ?? [] });
    }
    case 'tools/call': {
      const { body, error } = await post(info, 'call', { name: params?.name, arguments: params?.arguments });
      if (error) return ok(content(error, true));
      // Potato Bot sends the words the agent reads, already marked as data.
      return ok(content(body.text ?? body.error?.message ?? 'The tool did not run.', body.ok !== true));
    }
    default: return { jsonrpc: '2.0', id, error: { code: -32601, message: `Method not found: ${method}` } };
  }
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? '').href) {
  const at = process.argv.indexOf('--info');
  const info = at >= 0 ? process.argv[at + 1] : '';
  const send = (m) => process.stdout.write(`${JSON.stringify(m)}\n`);
  createInterface({ input: process.stdin }).on('line', async (line) => {
    if (!line.trim()) return;
    let msg;
    try { msg = JSON.parse(line); } catch { return send({ jsonrpc: '2.0', id: null, error: { code: -32700, message: 'Parse error' } }); }
    const reply = await handle(info, msg).catch(() => ({ jsonrpc: '2.0', id: msg.id, error: { code: -32603, message: 'The tool server failed.' } }));
    if (reply) send(reply);
  });
}
