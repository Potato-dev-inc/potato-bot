// Test helpers. Every key here is obviously fake (a repeated byte or a fresh random one) and nothing is secret.
import { b64, makeEnv, handle, templateRef, D_SELLER, signText, unb64 } from '../src/core.ts';
import { memoryStore } from '../src/store.ts';

const PKCS8 = [0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
export async function sellerFrom(byte) {
  const key = await crypto.subtle.importKey('pkcs8', new Uint8Array([...PKCS8, ...new Uint8Array(32).fill(byte)]), { name: 'Ed25519' }, true, ['sign']);
  const pub = (await crypto.subtle.exportKey('jwk', key)).x;
  return { key, pub };
}
export async function device() {
  const kp = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, true, ['deriveBits']);
  return b64(new Uint8Array(await crypto.subtle.exportKey('raw', kp.publicKey)));
}
export async function world(opts = {}) {
  let t = 1_800_000_000;
  const clock = { now: () => t, advance: (s) => (t += s) };
  const env = await makeEnv({ signSeed: new Uint8Array(32).fill(7), atRestSecret: new Uint8Array(32).fill(9), now: clock.now, ...opts });
  const store = memoryStore(clock.now);
  const call = async (path, body, client = 'c1') => handle(path, JSON.stringify(body), store, env, client);
  const seller = await sellerFrom(5);
  let n = 0;
  const sellerCall = async (path, fields, over = {}) => {
    const f = { path, seller: seller.pub, time: clock.now(), nonce: `nonce${String(++n).padStart(14, '0')}`, ...fields, ...over };
    const text = Object.entries(f).map(([k, v]) => `${k}: ${v}`).join('\n');
    return call(path, { text, sig: over.sig ?? (await signText(seller.key, D_SELLER, text)) });
  };
  return { env, store, clock, call, seller, sellerCall, ref: (id) => templateRef(id, seller.pub) };
}
export { unb64 };
