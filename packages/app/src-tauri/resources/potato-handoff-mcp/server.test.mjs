// node --test server.test.mjs : runs server.mjs against a tiny fake handoff app on 127.0.0.1.
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { callTool, handle } from './server.mjs';

const dir = dirname(fileURLToPath(import.meta.url));
const server = join(dir, 'server.mjs');
const KEY = `ph_${'0123456789abcdef'.repeat(4)}`;
const NO_KEY = 'This connection has no valid key. Make a new one in Potato Bot.';
const NOT_HERE = 'The Potato Bot link file does not point to this PC, so it was not used.';
const UNREACHABLE = 'Potato Bot is not reachable. Open Potato Bot on this computer.';
const OFF = 'Job handoff is off in Potato Bot.';
const REFUSED = 'Potato Bot refused this connection. The owner may have switched it off or removed it.';

function fakeApp() {
  const app = { seen: [], route: () => [200, { id: 'a'.repeat(32), status: 'waiting', message: 'ok' }] };
  app.srv = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => (body += c));
    req.on('end', () => {
      app.seen.push({ method: req.method, path: req.url, key: req.headers['x-pm-handoff-key'], type: req.headers['content-type'], body });
      const [status, out, headers] = app.route(req.url);
      res.writeHead(status, { 'content-type': 'application/json', ...headers }).end(typeof out === 'string' ? out : JSON.stringify(out));
    });
  });
  return new Promise((r) => app.srv.listen(0, '127.0.0.1', () => {
    app.port = app.srv.address().port;
    app.base = `http://127.0.0.1:${app.port}/potato/handoff/v1`;
    r(app);
  }));
}

const stop = (app) => { app.srv.close(); app.srv.closeAllConnections(); };

function linkFile(url) {
  return rawLink(JSON.stringify({ url }));
}

function rawLink(content) {
  const d = mkdtempSync(join(tmpdir(), 'pm-handoff-'));
  const info = join(d, 'handoff.json');
  writeFileSync(info, content);
  return info;
}

function client(info, env = {}) {
  const child = spawn(process.execPath, [server, '--info', info], { stdio: ['pipe', 'pipe', 'inherit'], env: { ...process.env, POTATO_HANDOFF_KEY: KEY, ...env } });
  child.stdout.setEncoding('utf8');
  let buf = '';
  const got = [];
  const waiting = [];
  child.stdout.on('data', (d) => {
    buf += d;
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const m = JSON.parse(buf.slice(0, i));
      buf = buf.slice(i + 1);
      if (waiting.length) waiting.shift()(m); else got.push(m);
    }
  });
  const next = () => new Promise((r) => (got.length ? r(got.shift()) : waiting.push(r)));
  let n = 0;
  return {
    write: (line) => child.stdin.write(`${line}\n`),
    ask: (method, params) => { const id = ++n; child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`); return next(); },
    notify: (method) => child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method })}\n`),
    next,
    close: () => child.kill(),
  };
}

const CASES = [
  ['handoff_job', { title: 'T', goal: 'G', doneSoFar: 'd', left: 'l', deadline: 'Friday', links: ['https://example.test/a'], to: 'Bot A' }],
  ['request_new_group', { name: 'Team', roles: ['writer', 'checker'], job: 'J' }],
  ['job_status', { id: 'abc' }],
  ['get_result', { id: 'abc' }],
  ['answer_question', { id: 'abc', text: 'yes' }],
];

test('each tool posts to its action path with the key header and the body', async () => {
  process.env.POTATO_HANDOFF_KEY = KEY;
  const app = await fakeApp();
  const info = linkFile(app.base);
  try {
    for (const [name, args] of CASES) {
      const r = await callTool(info, name, args);
      assert.equal(r.isError, undefined, name);
      const s = app.seen.at(-1);
      assert.equal(s.method, 'POST');
      assert.equal(s.path, `/potato/handoff/v1/${name}`);
      assert.equal(s.key, KEY);
      assert.equal(s.type, 'application/json');
      assert.deepEqual(JSON.parse(s.body), args);
    }
  } finally { stop(app); }
});

test('unknown arguments are dropped before the app sees them', async () => {
  process.env.POTATO_HANDOFF_KEY = KEY;
  const app = await fakeApp();
  try {
    await callTool(linkFile(app.base), 'job_status', { id: 'abc', evil: 1, title: 'x' });
    assert.deepEqual(JSON.parse(app.seen.at(-1).body), { id: 'abc' });
  } finally { stop(app); }
});

test('200 gives the JSON body as text; 403, 404 and 429 give plain sentences', async () => {
  process.env.POTATO_HANDOFF_KEY = KEY;
  const app = await fakeApp();
  const info = linkFile(app.base);
  try {
    const ok = await callTool(info, 'job_status', { id: 'abc' });
    assert.equal(ok.isError, undefined);
    assert.deepEqual(JSON.parse(ok.content[0].text), { id: 'a'.repeat(32), status: 'waiting', message: 'ok' });

    app.route = () => [403, { error: 'Not allowed.' }];
    assert.deepEqual(await callTool(info, 'get_result', { id: 'abc' }), { content: [{ type: 'text', text: REFUSED }], isError: true });

    app.route = () => [404, { error: 'Not found.' }];
    assert.deepEqual(await callTool(info, 'get_result', { id: 'abc' }), { content: [{ type: 'text', text: OFF }], isError: true });

    app.route = () => [404, { error: 'No such job.', code: 'NOT_FOUND' }];
    const nf = await callTool(info, 'get_result', { id: 'abc' });
    assert.equal(nf.isError, true);
    assert.equal(nf.content[0].text, 'No such job.');

    app.route = () => [429, { error: 'You have used today\'s 10 handoffs.', code: 'DAILY_LIMIT' }];
    const limited = await callTool(info, 'handoff_job', { title: 'T', goal: 'G' });
    assert.equal(limited.isError, true);
    assert.equal(limited.content[0].text, "You have used today's 10 handoffs.");
  } finally { stop(app); }
});

test('a link file pointing anywhere but this PC is refused and no request is made', async () => {
  process.env.POTATO_HANDOFF_KEY = KEY;
  const app = await fakeApp();
  const p = app.port;
  const bad = [
    `http://127.0.0.1.evil.com:80/potato/handoff/v1`,
    `https://127.0.0.1:${p}/potato/handoff/v1`,
    `http://localhost:${p}/potato/handoff/v1`,
    `http://127.0.0.1:${p}/potato/handoff/v1/`,
    `http://127.0.0.1:${p}/other`,
    `http://127.0.0.1:x/potato/handoff/v1`,
  ];
  try {
    for (const url of bad) {
      const r = await callTool(linkFile(url), 'job_status', { id: 'abc' });
      assert.equal(r.isError, true, url);
      assert.equal(r.content[0].text, NOT_HERE, url);
    }
    assert.equal(app.seen.length, 0);
    const missing = await callTool(join(tmpdir(), 'pm-no-such-dir-handoff', 'handoff.json'), 'job_status', { id: 'abc' });
    assert.equal(missing.isError, true);
    assert.equal(await callTool(rawLink('not json'), 'job_status', { id: 'abc' }).then((r) => r.isError), true);
  } finally { stop(app); }
});

test('a missing or invalid key is refused locally with no request', async () => {
  const app = await fakeApp();
  const info = linkFile(app.base);
  try {
    for (const value of [undefined, '', 'ph_short', `ph_${'A'.repeat(64)}`, KEY.slice(3)]) {
      if (value === undefined) delete process.env.POTATO_HANDOFF_KEY; else process.env.POTATO_HANDOFF_KEY = value;
      const r = await callTool(info, 'job_status', { id: 'abc' });
      assert.deepEqual(r, { content: [{ type: 'text', text: NO_KEY }], isError: true });
    }
    assert.equal(app.seen.length, 0);
  } finally { process.env.POTATO_HANDOFF_KEY = KEY; stop(app); }
});

test('the key never appears in any output, even when the app echoes it', async () => {
  process.env.POTATO_HANDOFF_KEY = KEY;
  const app = await fakeApp();
  const info = linkFile(app.base);
  const outputs = [];
  try {
    app.route = () => [200, { id: 'x', status: 'waiting', message: 'ok' }];
    outputs.push(await callTool(info, 'job_status', { id: 'abc' }));
    app.route = () => [403, { error: 'Not allowed.' }];
    outputs.push(await callTool(info, 'job_status', { id: 'abc' }));
    app.route = () => [500, { error: `Broke with ${KEY}` }];
    outputs.push(await callTool(info, 'job_status', { id: 'abc' }));
    app.route = () => [500, 'not json at all'];
    outputs.push(await callTool(info, 'job_status', { id: 'abc' }));
    outputs.push(await callTool(linkFile('http://127.0.0.1:1/potato/handoff/v1'), 'job_status', { id: 'abc' }));
    assert.equal(outputs.some((o) => JSON.stringify(o).includes(KEY)), false);
    assert.equal(outputs[2].content[0].text, 'Broke with [hidden]');
  } finally { stop(app); }
});

test('redirects are not followed', async () => {
  process.env.POTATO_HANDOFF_KEY = KEY;
  const app = await fakeApp();
  app.route = (path) => (path.endsWith('/job_status') ? [302, '', { location: '/potato/handoff/v1/get_result' }] : [200, {}]);
  try {
    const r = await callTool(linkFile(app.base), 'job_status', { id: 'abc' });
    assert.equal(r.isError, true);
    assert.equal(r.content[0].text, UNREACHABLE);
    assert.deepEqual(app.seen.map((s) => s.path), ['/potato/handoff/v1/job_status']);
  } finally { stop(app); }
});

test('initialize, tools/list, ping, notifications, unknown methods and bad messages', async () => {
  const info = linkFile('http://127.0.0.1:1/potato/handoff/v1');
  const init = await handle(info, { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2024-11-05' } });
  assert.equal(init.result.serverInfo.name, 'potato-handoff');
  assert.equal(init.result.serverInfo.version, '1.0.0');
  assert.match(init.result.instructions, /job_status/);
  assert.match(init.result.instructions, /get_result/);

  assert.deepEqual((await handle(info, { jsonrpc: '2.0', id: 2, method: 'ping' })).result, {});

  const { tools } = (await handle(info, { jsonrpc: '2.0', id: 3, method: 'tools/list' })).result;
  assert.deepEqual(tools.map((t) => t.name), ['handoff_job', 'request_new_group', 'job_status', 'get_result', 'answer_question']);
  for (const t of tools) assert.equal(t.inputSchema.additionalProperties, false, t.name);
  const hj = tools[0];
  assert.deepEqual(hj.inputSchema.required, ['title', 'goal']);
  assert.match(hj.description, /passwords, keys or private data/);
  assert.match(hj.description, /owner sees every job/);
  assert.match(hj.description, /job id/);

  assert.equal(await handle(info, { jsonrpc: '2.0', method: 'notifications/initialized' }), null);

  assert.equal((await handle(info, { jsonrpc: '2.0', id: 4, method: 'nope' })).error.code, -32601);

  const unknown = await handle(info, { jsonrpc: '2.0', id: 5, method: 'tools/call', params: { name: 'nope', arguments: {} } });
  assert.equal(unknown.result.isError, true);

  for (const bad of [[{ jsonrpc: '2.0', id: 6, method: 'ping' }], 5, null, 'text']) {
    assert.equal((await handle(info, bad)).error.code, -32600);
  }
});

test('stdio: initialize, tools/list and one call against a real app', async () => {
  const app = await fakeApp();
  const c = client(linkFile(app.base));
  try {
    const init = await c.ask('initialize', { protocolVersion: '2024-11-05' });
    assert.equal(init.result.serverInfo.name, 'potato-handoff');
    c.notify('notifications/initialized');
    const list = await c.ask('tools/list');
    assert.equal(list.result.tools.length, 5);
    const call = await c.ask('tools/call', { name: 'job_status', arguments: { id: 'abc', junk: true } });
    assert.equal(call.result.isError, undefined);
    assert.deepEqual(JSON.parse(call.result.content[0].text), { id: 'a'.repeat(32), status: 'waiting', message: 'ok' });
    assert.equal(app.seen.at(-1).key, KEY);
    assert.deepEqual(JSON.parse(app.seen.at(-1).body), { id: 'abc' });
  } finally { c.close(); stop(app); }
});

test('stdio: bad JSON, a batch, an oversized line and a non-object get JSON-RPC errors', async () => {
  const c = client(linkFile('http://127.0.0.1:1/potato/handoff/v1'));
  try {
    c.write('not json');
    assert.equal((await c.next()).error.code, -32700);
    c.write(JSON.stringify([{ jsonrpc: '2.0', id: 1, method: 'ping' }]));
    assert.equal((await c.next()).error.code, -32600);
    c.write('"just a string"');
    assert.equal((await c.next()).error.code, -32600);
    c.write('x'.repeat(1024 * 1024 + 1));
    const big = await c.next();
    assert.equal(big.error.code, -32600);
    assert.equal(big.id, null);
    assert.deepEqual((await c.ask('ping')).result, {});
  } finally { c.close(); }
});
