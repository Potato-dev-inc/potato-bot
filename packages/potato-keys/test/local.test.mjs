import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { sellerFrom, device } from './helpers.mjs';
import { signText, D_SELLER } from '../src/core.ts';

test('the local server answers on 127.0.0.1 and its log holds only method, path, status and time', async () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'pk-test-'));
  const port = 18000 + Math.floor(Math.random() * 1000);
  const child = spawn(process.execPath, [new URL('../scripts/local.mjs', import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')], { env: { ...process.env, TEMP: tmp, TMP: tmp, TMPDIR: tmp, POTATO_KEYS_PORT: String(port) } });
  let out = '';
  child.stdout.on('data', (d) => (out += d));
  child.stderr.on('data', (d) => (out += d));
  try {
    for (let i = 0; i < 50 && !out.includes('public key'); i++) await new Promise((r) => setTimeout(r, 100));
    assert.ok(out.includes('127.0.0.1'));
    const seller = await sellerFrom(5);
    const call = async (p, fields) => {
      const text = Object.entries({ path: p, seller: seller.pub, time: Math.floor(Date.now() / 1000), nonce: Math.random().toString(36).slice(2).padEnd(20, 'x'), ...fields }).map(([k, v]) => `${k}: ${v}`).join('\n');
      const r = await fetch(`http://127.0.0.1:${port}${p}`, { method: 'POST', body: JSON.stringify({ text, sig: await signText(seller.key, D_SELLER, text) }) });
      return r.json();
    };
    const content = Buffer.alloc(32, 2).toString('base64url');
    const { ref } = await call('/v1/publish', { id: 'mochi', version: '1', contentKey: content });
    const { code } = await call('/v1/keys/new', { ref, label: 'Yuki' });
    const dev = await device();
    const r = await fetch(`http://127.0.0.1:${port}/v1/unlock`, { method: 'POST', body: JSON.stringify({ ref, version: 1, code, devicePub: dev, nonce: 'n'.repeat(20) }) });
    assert.equal(r.status, 200);
    await new Promise((x) => setTimeout(x, 200));
    for (const secret of [code, dev, content, ref]) assert.ok(!out.includes(secret));
    assert.match(out, /POST \/v1\/unlock 200 \d+ms/);
    assert.ok(!/127\.0\.0\.1:\d+\n.*127\.0\.0\.1/.test(out.split('public key')[1] ?? ''), 'no client address in the log');
  } finally {
    child.kill();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});
