// A LOCAL key server for tests and the proof film. Listens on 127.0.0.1 only, keeps a JSON file in %TEMP%\potato-keys-local\.
// Prints the server's public key (the app's debug env POTATO_KEY_SERVICE_KEY) and the address (POTATO_KEY_SERVICE_URL).
// Log lines are `method path status ms` and nothing else. POTATO_KEYS_LEASE_SECONDS shortens the lease (local only, for the film).
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { handle, makeEnv, b64 } from '../src/core.ts';
import { memoryStore } from '../src/store.ts';

const dir = path.join(os.tmpdir(), 'potato-keys-local');
fs.mkdirSync(dir, { recursive: true });
const file = path.join(dir, 'store.json');
const secrets = path.join(dir, 'secrets.json');
let sec;
try {
  sec = JSON.parse(fs.readFileSync(secrets, 'utf8'));
} catch {
  sec = { seed: b64(crypto.getRandomValues(new Uint8Array(32))), rest: b64(crypto.getRandomValues(new Uint8Array(32))) };
  fs.writeFileSync(secrets, JSON.stringify(sec));
}
const un = (s) => Uint8Array.from(Buffer.from(s, 'base64url'));
let initial = {};
try {
  initial = JSON.parse(fs.readFileSync(file, 'utf8'));
} catch {}
const store = memoryStore(undefined, initial, (all) => fs.writeFileSync(file, JSON.stringify(all)));
const lease = Number(process.env.POTATO_KEYS_LEASE_SECONDS) || undefined;
const env = await makeEnv({ signSeed: un(sec.seed), atRestSecret: un(sec.rest), leaseSeconds: lease });
const port = Number(process.env.POTATO_KEYS_PORT) || 8799;

http
  .createServer((req, res) => {
    const t0 = Date.now();
    const chunks = [];
    let size = 0;
    req.on('data', (c) => {
      size += c.length;
      if (size <= 30000) chunks.push(c);
    });
    req.on('end', async () => {
      const reply = req.method === 'POST' && size <= 30000 ? await handle(req.url ?? '', Buffer.concat(chunks).toString('utf8'), store, env, req.socket.remoteAddress ?? '') : { status: 405, body: {} };
      res.writeHead(reply.status, { 'content-type': 'application/json' });
      res.end(JSON.stringify(reply.body));
      console.log(`${req.method} ${(req.url ?? '').split('?')[0]} ${reply.status} ${Date.now() - t0}ms`);
    });
  })
  .listen(port, '127.0.0.1', () => {
    console.log(`potato-keys local server: http://127.0.0.1:${port}`);
    console.log(`public key: ${env.publicKey}`);
    console.log(`lease seconds: ${env.leaseSeconds}`);
  });
