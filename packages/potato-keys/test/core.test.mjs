import test from 'node:test';
import assert from 'node:assert/strict';
import { world, device, unb64 } from './helpers.mjs';

const CK = Buffer.alloc(32, 1).toString('base64url'); // a fake content key

async function published(w) {
  const r = await w.sellerCall('/v1/publish', { id: 'mochi', version: '1', contentKey: CK });
  assert.equal(r.status, 200);
  return r.body.ref;
}
async function newKey(w, ref, label = 'Yuki') {
  const r = await w.sellerCall('/v1/keys/new', { ref, label });
  assert.equal(r.status, 200);
  assert.match(r.body.code, /^POTATO-[A-Z2-9]{4}-[A-Z2-9]{4}-[A-Z2-9]{4}$/);
  return r.body;
}
const unlockBody = async (ref, code, dev, over = {}) => ({ ref, version: 1, code, devicePub: dev, nonce: 'n'.repeat(20), ...over });

test('publish binds the ref to the seller key, and a second publish of a version is refused', async () => {
  const w = await world();
  const ref = await published(w);
  assert.equal(ref, await w.ref('mochi'));
  const again = await w.sellerCall('/v1/publish', { id: 'mochi', version: '1', contentKey: CK });
  assert.equal(again.status, 409);
});

test('new key, unlock binds the first PC and returns a wrapped key and a signed lease', async () => {
  const w = await world();
  const ref = await published(w);
  const { code } = await newKey(w, ref);
  const dev = await device();
  const r = await w.call('/v1/unlock', await unlockBody(ref, code.toLowerCase(), dev));
  assert.equal(r.status, 200);
  assert.equal(unb64(r.body.wrapped).length, 65 + 32 + 16);
  assert.match(r.body.lease.text, /^ref: [0-9a-f]{64}\nkey: [0-9a-f]{12}\ndevice: [0-9a-f]{64}\nissued: \d+\nuntil: \d+\nnonce: n{20}$/);
  const until = Number(/until: (\d+)/.exec(r.body.lease.text)[1]);
  assert.equal(until - w.clock.now(), 7 * 86400);
  const list = (await w.sellerCall('/v1/keys/list', { ref })).body.keys;
  assert.equal(list.length, 1);
  assert.equal(list[0].state, 'in use');
  assert.match(list[0].pc, /^PC-[0-9A-F]{4}$/);
  // The same PC can unlock again.
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, code, dev))).status, 200);
});

test('another PC is refused and counted; the code is stored only as a hash', async () => {
  const w = await world();
  const ref = await published(w);
  const { code } = await newKey(w, ref);
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, code, await device()))).status, 200);
  const other = await w.call('/v1/unlock', await unlockBody(ref, code, await device()));
  assert.equal(other.status, 403);
  assert.equal(other.body.error, 'used_elsewhere');
  const k = (await w.sellerCall('/v1/keys/list', { ref })).body.keys[0];
  assert.equal(k.otherTries, 1);
  const stored = await w.store.get(`t:${ref}`);
  assert.ok(!stored.includes(code) && !stored.includes(CK), 'neither the code nor the content key is stored in the clear');
});

test('renew: ok on the bound PC, signed "moved" for another, signed "revoked" after revoke', async () => {
  const w = await world();
  const ref = await published(w);
  const { code, keyId } = await newKey(w, ref);
  const dev = await device();
  await w.call('/v1/unlock', await unlockBody(ref, code, dev));
  w.clock.advance(3600);
  const ok = await w.call('/v1/renew', { ref, keyId, devicePub: dev, version: 1, nonce: 'r'.repeat(20) });
  assert.equal(ok.status, 200);
  assert.ok(ok.body.lease.sig && ok.body.wrapped);
  const moved = await w.call('/v1/renew', { ref, keyId, devicePub: await device(), nonce: 'm'.repeat(20) });
  assert.equal(moved.body.refused, 'moved');
  assert.match(moved.body.signed.text, new RegExp(`nonce: ${'m'.repeat(20)}\\nrefused: moved$`));
  await w.sellerCall('/v1/keys/revoke', { ref, keyId });
  const gone = await w.call('/v1/renew', { ref, keyId, devicePub: dev, nonce: 'v'.repeat(20) });
  assert.equal(gone.body.refused, 'revoked');
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, code, dev))).body.error, 'revoked');
});

test('reset frees the key for a new PC; the old PC then gets "moved"', async () => {
  const w = await world();
  const ref = await published(w);
  const { code, keyId } = await newKey(w, ref);
  const a = await device();
  const b = await device();
  await w.call('/v1/unlock', await unlockBody(ref, code, a));
  await w.sellerCall('/v1/keys/reset', { ref, keyId });
  assert.equal((await w.sellerCall('/v1/keys/list', { ref })).body.keys[0].state, 'unused');
  assert.equal((await w.call('/v1/renew', { ref, keyId, devicePub: a, nonce: 'a'.repeat(20) })).body.refused, 'moved');
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, code, b))).status, 200);
  assert.equal((await w.call('/v1/renew', { ref, keyId, devicePub: a, nonce: 'b'.repeat(20) })).body.refused, 'moved');
});

test('seller calls: bad signature, other seller, time skew, replay, wrong path are all refused', async () => {
  const w = await world();
  const ref = await published(w);
  const forged = await w.sellerCall('/v1/keys/new', { ref, label: 'x' }, { sig: 'A'.repeat(86) });
  assert.equal(forged.status, 401);
  const skew = await w.sellerCall('/v1/keys/new', { ref, label: 'x' }, { time: w.clock.now() - 400 });
  assert.equal(skew.body.error, 'bad_time');
  const same = await w.sellerCall('/v1/keys/new', { ref, label: 'x' }, { nonce: 'fixednonce0000000001' });
  assert.equal(same.status, 200);
  const replay = await w.sellerCall('/v1/keys/new', { ref, label: 'x' }, { nonce: 'fixednonce0000000001' });
  assert.equal(replay.body.error, 'replay');
  // A signature for one path does not work on another.
  const f = { path: '/v1/keys/list', seller: w.seller.pub, time: w.clock.now(), nonce: 'crosspath000000000001', ref };
  const { signText, D_SELLER } = await import('../src/core.ts');
  const text = Object.entries(f).map(([k, v]) => `${k}: ${v}`).join('\n');
  const sig = await signText(w.seller.key, D_SELLER, text);
  assert.equal((await w.call('/v1/keys/revoke', { text, sig })).status, 401);
  // Another seller key cannot touch this template.
  const { sellerFrom } = await import('./helpers.mjs');
  const other = await sellerFrom(6);
  const g = { path: '/v1/keys/list', seller: other.pub, time: w.clock.now(), nonce: 'otherseller0000000001', ref };
  const t2 = Object.entries(g).map(([k, v]) => `${k}: ${v}`).join('\n');
  assert.equal((await w.call('/v1/keys/list', { text: t2, sig: await signText(other.key, D_SELLER, t2) })).status, 404);
});

test('wrong codes are rate limited per client and per template, and the limit resets', async () => {
  const w = await world();
  const ref = await published(w);
  const dev = await device();
  for (let i = 0; i < 10; i++) assert.equal((await w.call('/v1/unlock', await unlockBody(ref, 'POTATO-AAAA-BBBB-CCCC', dev))).body.error, 'wrong_code');
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, 'POTATO-AAAA-BBBB-CCCC', dev))).status, 429);
  // Other clients are limited per template: 30 in the hour.
  let blocked = 0;
  for (let i = 0; i < 25; i++) if ((await w.call('/v1/unlock', await unlockBody(ref, 'POTATO-AAAA-BBBB-CCCC', dev), `other${i}`)).status === 429) blocked++;
  assert.ok(blocked > 0);
  w.clock.advance(3700);
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, 'POTATO-AAAA-BBBB-CCCC', dev))).body.error, 'wrong_code');
});

test('a day brings at most 200 new keys', async () => {
  const w = await world();
  const ref = await published(w);
  for (let i = 0; i < 200; i++) assert.equal((await w.sellerCall('/v1/keys/new', { ref, label: `k${i}` })).status, 200);
  assert.equal((await w.sellerCall('/v1/keys/new', { ref, label: 'one more' })).status, 429);
});

test('nothing secret is ever logged', async () => {
  const seen = [];
  const names = ['log', 'info', 'warn', 'error', 'debug'];
  const old = names.map((n) => console[n]);
  names.forEach((n) => (console[n] = (...a) => seen.push(a.join(' '))));
  let code, dev, lease;
  try {
    const w = await world();
    const ref = await published(w);
    const k = await newKey(w, ref);
    code = k.code;
    dev = await device();
    const r = await w.call('/v1/unlock', await unlockBody(ref, code, dev));
    lease = r.body.lease.sig;
    await w.call('/v1/unlock', await unlockBody(ref, 'POTATO-ZZZZ-ZZZZ-ZZZZ', dev));
    await w.call('/v1/renew', { ref, keyId: k.keyId, devicePub: dev, nonce: 'r'.repeat(20) });
  } finally {
    names.forEach((n, i) => (console[n] = old[i]));
  }
  const all = seen.join('\n');
  for (const secret of [code, dev, lease, CK]) assert.ok(!all.includes(secret));
  assert.equal(seen.length, 0, 'the core does not log at all');
});

test('junk at a public template ref cannot lock a real buyer out, and a right key is never limited', async () => {
  const w = await world();
  const ref = await published(w);
  const { code } = await newKey(w, ref);
  const dev = await device();
  // Wrong-shaped codes and unknown templates count for nothing.
  for (let i = 0; i < 40; i++) assert.equal((await w.call('/v1/unlock', await unlockBody(ref, 'nope', dev), `shape${i}`)).status, 403);
  for (let i = 0; i < 40; i++) assert.equal((await w.call('/v1/unlock', await unlockBody('a'.repeat(64), 'POTATO-AAAA-BBBB-CCCC', dev), `ghost${i}`)).status, 403);
  // Well-shaped misses from many clients fill the per-template limit (and other misses are then refused) ...
  let blocked = 0;
  for (let i = 0; i < 40; i++) if ((await w.call('/v1/unlock', await unlockBody(ref, 'POTATO-AAAA-BBBB-CCCC', dev), `junk${i}`)).status === 429) blocked++;
  assert.ok(blocked > 0);
  // ... but the real buyer, with the right key, still gets in.
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, code, dev), 'buyer')).status, 200);
});

test('publishing is bounded: versions per template, templates per seller key, publishes per day', async () => {
  const w = await world();
  for (let v = 1; v <= 30; v++) assert.equal((await w.sellerCall('/v1/publish', { id: 'mochi', version: String(v), contentKey: CK })).status, 200);
  assert.equal((await w.sellerCall('/v1/publish', { id: 'mochi', version: '31', contentKey: CK })).status, 429); // 30 a day
  w.clock.advance(86400 + 10);
  for (let v = 31; v <= 50; v++) assert.equal((await w.sellerCall('/v1/publish', { id: 'mochi', version: String(v), contentKey: CK })).status, 200);
  assert.equal((await w.sellerCall('/v1/publish', { id: 'mochi', version: '51', contentKey: CK })).status, 429); // 50 versions
  const w2 = await world();
  for (let i = 0; i < 20; i++) {
    assert.equal((await w2.sellerCall('/v1/publish', { id: `t${i}`, version: '1', contentKey: CK })).status, 200);
    if (i % 10 === 9) w2.clock.advance(86400 + 10);
  }
  assert.equal((await w2.sellerCall('/v1/publish', { id: 'one-too-many', version: '1', contentKey: CK })).status, 429); // 20 templates
});

test('the rate-limit salt is its own value, not a slice of the at-rest secret', async () => {
  const w = await world();
  assert.notEqual(w.env.salt, Buffer.alloc(8, 9).toString('base64url'));
  assert.ok(w.env.salt.length >= 20);
});

test('a client that has missed too often learns nothing more: even the right key gets "rate" from it, while other clients get in', async () => {
  const w = await world();
  const ref = await published(w);
  const { code } = await newKey(w, ref);
  const dev = await device();
  for (let i = 0; i < 10; i++) assert.equal((await w.call('/v1/unlock', await unlockBody(ref, 'POTATO-AAAA-BBBB-CCCC', dev), 'guesser')).body.error, 'wrong_code');
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, code, dev), 'guesser')).status, 429);
  assert.equal((await w.call('/v1/unlock', await unlockBody(ref, code, dev), 'buyer')).status, 200);
});
