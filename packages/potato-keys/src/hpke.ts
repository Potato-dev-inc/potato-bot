// HPKE (RFC 9180) base mode: DHKEM(P-256, HKDF-SHA256) + HKDF-SHA256 + AES-128-GCM, with WebCrypto only.
// This is exactly what the app opens with `P256Secret::open`. Single shot, sealing only (the server never opens).

type U8 = Uint8Array<ArrayBuffer>;
const enc = new TextEncoder();
const cat = (...p: U8[]): U8 => {
  const out = new Uint8Array(p.reduce((n, x) => n + x.length, 0));
  let at = 0;
  for (const x of p) {
    out.set(x, at);
    at += x.length;
  }
  return out;
};
const i2 = (n: number): U8 => new Uint8Array([(n >> 8) & 255, n & 255]);
const KEM = cat(enc.encode('KEM'), i2(0x10));
const SUITE = cat(enc.encode('HPKE'), i2(0x10), i2(1), i2(1));

async function hmac(key: U8, data: U8): Promise<U8> {
  // An empty salt is a zero key of the hash length (HMAC pads with zeros anyway); WebCrypto refuses a zero-length key.
  const k = await crypto.subtle.importKey('raw', key.length ? key : new Uint8Array(32), { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']);
  return new Uint8Array(await crypto.subtle.sign('HMAC', k, data));
}
const extract = (salt: U8, suite: U8, label: string, ikm: U8) => hmac(salt, cat(enc.encode('HPKE-v1'), suite, enc.encode(label), ikm));
async function expand(prk: U8, suite: U8, label: string, info: U8, len: number): Promise<U8> {
  const labeled = cat(i2(len), enc.encode('HPKE-v1'), suite, enc.encode(label), info);
  let t = new Uint8Array(0);
  let out = new Uint8Array(0);
  for (let i = 1; out.length < len; i++) {
    t = await hmac(prk, cat(t, labeled, new Uint8Array([i])));
    out = cat(out, t);
  }
  return out.slice(0, len);
}

/** `enc (65 bytes) || ciphertext+tag` for the recipient's uncompressed P-256 public key. */
export async function hpkeSeal(recipientPublic: U8, info: U8, plaintext: U8): Promise<U8> {
  const curve = { name: 'ECDH', namedCurve: 'P-256' };
  const pkR = await crypto.subtle.importKey('raw', recipientPublic, curve, false, []);
  const eph = (await crypto.subtle.generateKey(curve, true, ['deriveBits'])) as CryptoKeyPair;
  const pkE = new Uint8Array(await crypto.subtle.exportKey('raw', eph.publicKey));
  const dh = new Uint8Array(await crypto.subtle.deriveBits({ name: 'ECDH', public: pkR } as never, eph.privateKey, 256));
  const shared = await expand(await extract(new Uint8Array(0), KEM, 'eae_prk', dh), KEM, 'shared_secret', cat(pkE, recipientPublic), 32);
  const ctx = cat(new Uint8Array([0]), await extract(new Uint8Array(0), SUITE, 'psk_id_hash', new Uint8Array(0)), await extract(new Uint8Array(0), SUITE, 'info_hash', info));
  const secret = await extract(shared, SUITE, 'secret', new Uint8Array(0));
  const key = await crypto.subtle.importKey('raw', await expand(secret, SUITE, 'key', ctx, 16), 'AES-GCM', false, ['encrypt']);
  const nonce = await expand(secret, SUITE, 'base_nonce', ctx, 12);
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv: nonce }, key, plaintext));
  return cat(pkE, ct);
}
