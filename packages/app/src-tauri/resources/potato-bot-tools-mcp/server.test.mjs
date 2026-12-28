// node --test server.test.mjs : runs server.mjs over stdio against a tiny fake of the app's route on 127.0.0.1.
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { createInterface } from 'node:readline';
import { writeFileSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const server = join(dirname(fileURLToPath(import.meta.url)), 'server.mjs');

function fakeApp() {
  const seen = [];
  const srv = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => (body += c));
    req.on('end', () => {
      seen.push({ url: req.url, body });
      if (req.headers['x-pm-bot-tools-token'] !== 'right') { res.writeHead(403).end('{}'); return; }
      const out = req.url.endsWith('/list') ? { tools: [{ name: 'bot_write_file', inputSchema: { type: 'object' } }] } : { ok: true, text: 'done' };
      res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify(out));
    });
  });
  return new Promise((r) => srv.listen(0, '127.0.0.1', () => r({ srv, seen, port: srv.address().port })));
}

const linkFile = (link) => {
  const file = join(mkdtempSync(join(tmpdir(), 'bot-tools-')), 'link.json');
  if (link) writeFileSync(file, JSON.stringify(link));
  return file;
};

async function talk(link, messages) {
  const child = spawn(process.execPath, [server, '--info', linkFile(link)], { stdio: ['pipe', 'pipe', 'inherit'] });
  const answers = [];
  const lines = createInterface({ input: child.stdout });
  const all = new Promise((resolve) => lines.on('line', (l) => { answers.push(JSON.parse(l)); if (answers.length === messages.length) resolve(); }));
  for (const [i, m] of messages.entries()) child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id: i, ...m })}\n`);
  await all;
  child.kill();
  return answers.sort((a, b) => a.id - b.id);
}

const call = { method: 'tools/call', params: { name: 'bot_write_file', arguments: { path: 'a.txt' } } };

test('the tools come from the app and a call goes to it with the run token', async () => {
  const app = await fakeApp();
  const url = `http://127.0.0.1:${app.port}/potato/bot-tools/v1/nimbus`;
  const [list, done] = await talk({ url, token: 'right' }, [{ method: 'tools/list' }, call]);
  assert.deepEqual(list.result.tools.map((t) => t.name), ['bot_write_file']);
  assert.deepEqual(done.result, { content: [{ type: 'text', text: 'done' }] });
  assert.deepEqual(app.seen.map((s) => s.url), ['/potato/bot-tools/v1/nimbus/list', '/potato/bot-tools/v1/nimbus/call']);
  assert.deepEqual(JSON.parse(app.seen[1].body), call.params);
  app.srv.close();
});

test('a dead token, a removed link file, no token and an address off this PC give no tool', async () => {
  const app = await fakeApp();
  const url = `http://127.0.0.1:${app.port}/potato/bot-tools/v1/nimbus`;
  const [dead] = await talk({ url, token: 'old' }, [call]);
  assert.equal(dead.result.isError, true);
  assert.match(dead.result.content[0].text, /run has ended/);
  for (const link of [null, { url, token: '' }, { url: 'http://example.test/x', token: 'right' }]) {
    const [list, answer] = await talk(link, [{ method: 'tools/list' }, call]);
    assert.deepEqual(list.result.tools, []);
    assert.equal(answer.result.isError, true);
  }
  assert.equal(app.seen.length, 1);
  app.srv.close();
});
