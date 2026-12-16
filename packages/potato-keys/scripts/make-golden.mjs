// Writes test/fixtures/golden.json: things the TS server made, which the app's Rust tests must accept. Fake keys only.
// Run: node scripts/make-golden.mjs   (the fixture is committed; rerun only if the formats change)
import fs from 'node:fs';
import { b64, signText, D_SELLER } from '../src/core.ts';
import { hpkeSeal } from '../src/hpke.ts';
import { world, device, unb64 } from '../test/helpers.mjs';

const w = await world();
// HPKE: a fresh fake P-256 recipient, sealed by hpke.ts.
const kp = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']);
const secret = (await crypto.subtle.exportKey('jwk', kp.privateKey)).d;
const pub = new Uint8Array(await crypto.subtle.exportKey('raw', kp.publicKey));
const info = 'pm/potato-template-key/v1\nref\n1';
const plain = new Uint8Array(32).fill(1);
const wrapped = b64(await hpkeSeal(pub, new TextEncoder().encode(info), plain));
// Lease + refusal, made by the real core with the fake server key (seed 7s).
const pubB = await w.sellerCall('/v1/publish', { id: 'mochi', version: '1', contentKey: b64(plain) });
const ref = pubB.body.ref;
const { body: k } = await w.sellerCall('/v1/keys/new', { ref, label: 'Yuki' });
const dev = await device();
const un = await w.call('/v1/unlock', { ref, version: 1, code: k.code, devicePub: dev, nonce: 'n'.repeat(20) });
const gone = await w.call('/v1/renew', { ref, keyId: k.keyId, devicePub: await device(), nonce: 'm'.repeat(20) });
const sellerText = `path: /v1/keys/new\nseller: ${w.seller.pub}\ntime: 1800000000\nnonce: ${'s'.repeat(20)}\nref: ${ref}\nlabel: Yuki`;
const out = {
  note: 'Made by packages/potato-keys/scripts/make-golden.mjs with fake keys. Rust tests in template/lock_tests.rs read it.',
  hpke: { secret, info, plain: b64(plain), wrapped },
  server: { publicKey: w.env.publicKey },
  lease: { ...un.body.lease, devicePub: dev, key: k.keyId, ref, nonce: 'n'.repeat(20) },
  refusal: { ...gone.body.signed },
  seller: { seed: 5, id: 'mochi', publicKey: w.seller.pub, ref, text: sellerText, sig: await signText(w.seller.key, D_SELLER, sellerText) },
};
fs.writeFileSync(new URL('../test/fixtures/golden.json', import.meta.url), JSON.stringify(out, null, 2) + '\n');
console.log('written');
