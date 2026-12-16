// node --test server.test.mjs : runs server.mjs over stdio against a tiny fake bridge on 127.0.0.1.
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const server = join(dirname(fileURLToPath(import.meta.url)), 'server.mjs');

function fakeBridge() {
  const seen = [];
  const srv = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => (body += c));
    req.on('end', () => {
      seen.push({ url: req.url, token: req.headers['x-pm-computer-token'], body });
      if (req.headers['x-pm-computer-token'] !== 'right') { res.writeHead(403).end('{"error":"Not allowed."}'); return; }
      const action = req.url.split('/').pop();
      const out = action === 'screenshot' ? { mime: 'image/png', data: 'AAAA', width: 2, height: 2 } : action === 'act' ? { ok: true, done: 1 } : { on: true };
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(out));
    });
  });
  return new Promise((r) => srv.listen(0, '127.0.0.1', () => r({ srv, seen, port: srv.address().port })));
}

function client(info) {
  const child = spawn(process.execPath, [server, '--info', info], { stdio: ['pipe', 'pipe', 'inherit'] });
  let buf = '';
  const waiting = new Map();
  child.stdout.on('data', (d) => {
    buf += d;
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const m = JSON.parse(buf.slice(0, i));
      buf = buf.slice(i + 1);
      waiting.get(m.id)?.(m);
    }
  });
  let n = 0;
  const ask = (method, params) => new Promise((r) => { const id = ++n; waiting.set(id, r); child.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n'); });
  return { ask, notify: (method) => child.stdin.write(JSON.stringify({ jsonrpc: '2.0', method }) + '\n'), close: () => child.kill() };
}

test('initialize, tools/list, screenshot, act, wrong token, missing file', async () => {
  const { srv, seen, port } = await fakeBridge();
  const dir = mkdtempSync(join(tmpdir(), 'pm-mcp-'));
  const info = join(dir, 'computer-agent.json');
  const c = client(info);
  try {
    const init = await c.ask('initialize', { protocolVersion: '2024-11-05' });
    assert.equal(init.result.serverInfo.name, 'potato-computer');
    c.notify('notifications/initialized');
    assert.deepEqual((await c.ask('ping')).result, {});
    const list = await c.ask('tools/list');
    assert.deepEqual(list.result.tools.map((t) => t.name), ['computer_status', 'computer_screenshot', 'computer_act', 'computer_run']);

    const missing = await c.ask('tools/call', { name: 'computer_status', arguments: {} });
    assert.equal(missing.result.isError, true);
    assert.equal(missing.result.content[0].text, 'Turn on Computer mode in Potato Bot first.');

    const url = `http://127.0.0.1:${port}/potato/computer-agent/v1`;
    writeFileSync(info, JSON.stringify({ url, token: 'right' }));
    const shot = await c.ask('tools/call', { name: 'computer_screenshot', arguments: {} });
    assert.deepEqual(shot.result.content[0], { type: 'image', data: 'AAAA', mimeType: 'image/png' });
    assert.equal(seen.at(-1).url, '/potato/computer-agent/v1/screenshot');

    const act = await c.ask('tools/call', { name: 'computer_act', arguments: { actions: [{ kind: 'click', x: 1, y: 2 }] } });
    assert.equal(act.result.isError, undefined);
    assert.deepEqual(JSON.parse(seen.at(-1).body).actions, [{ kind: 'click', x: 1, y: 2 }]);

    writeFileSync(info, JSON.stringify({ url: 'http://example.com/potato/computer-agent/v1', token: 'right' }));
    const foreign = await c.ask('tools/call', { name: 'computer_status', arguments: {} });
    assert.equal(foreign.result.isError, true);
    assert.match(foreign.result.content[0].text, /does not point to this PC/);
    assert.equal(seen.filter((s) => s.url.includes('example')).length, 0);

    writeFileSync(info, JSON.stringify({ url, token: 'old' }));
    const refused = await c.ask('tools/call', { name: 'computer_status', arguments: {} });
    assert.equal(refused.result.content[0].text, 'Turn on Computer mode in Potato Bot first.');
  } finally {
    c.close();
    srv.close();
  }
});
