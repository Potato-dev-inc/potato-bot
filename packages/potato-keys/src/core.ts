// The Potato template key server, as one pure function: `handle(path, body, store, env, client)`. NOT deployed (founder decision).
// Keys, one PC each, revoke, a 7-day lease. It never learns what a template says: it holds a 32-byte content key per
// template version (sealed at rest) and hands it to the one PC a key is bound to.
// Nothing here logs. Codes, content keys, leases, device keys and IPs must never reach a log (test/core.test.mjs spies on it).
// shortcut: requests are serialised by one in-process queue; a real deployment needs a Durable Object per ref for the same guarantee.
import { hpkeSeal } from './hpke.ts';

export interface Store {
  get(key: string): Promise<string | null>;
  put(key: string, value: string, ttlSeconds?: number): Promise<void>;
  del(key: string): Promise<void>;
}
export interface Env {
  now(): number; // unix seconds
  sign: CryptoKey; // ed25519 private
  publicKey: string; // base64url of the ed25519 public key
  atRest: CryptoKey; // AES-GCM, seals content keys in the store
  leaseSeconds: number;
  salt: string; // client hashes are sha256(ip + day + salt)
}
export interface Reply {
  status: number;
  body: Record<string, unknown>;
}

export const D_LEASE = 'pm/potato-template-lease/v1';
export const D_REFUSAL = 'pm/potato-keys-refusal/v1';
export const D_SELLER = 'pm/potato-keys-seller/v1';
export const LEASE_SECONDS = 7 * 86400;
const ALPHABET = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789'; // 32 letters, no 0 O 1 I
const KEYS_PER_DAY = 200;
const MAX_KEYS = 2000;
const TRIES_PER_CLIENT = 10;
const TRIES_PER_REF = 30;
const MAX_VERSIONS = 50; // per template
const MAX_TEMPLATES = 20; // per seller key
const PUBLISH_PER_DAY = 30; // per seller key
type U8 = Uint8Array<ArrayBuffer>;
const enc = new TextEncoder();

// ---- small helpers -------------------------------------------------------------------------------------------------
export const b64 = (b: U8): string => btoa(String.fromCharCode(...b)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
export function unb64(s: string): U8 | null {
  if (typeof s !== 'string' || !/^[A-Za-z0-9_-]*$/.test(s) || s.length % 4 === 1) return null;
  const bin = atob(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}
const hex = (b: U8): string => [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
export async function sha256Hex(text: string | U8): Promise<string> {
  return hex(new Uint8Array(await crypto.subtle.digest('SHA-256', typeof text === 'string' ? enc.encode(text) : text)));
}
const rand = (n: number): U8 => crypto.getRandomValues(new Uint8Array(n));
const frame = (domain: string, text: string): U8 => {
  const d = enc.encode(domain);
  const t = enc.encode(text);
  const out = new Uint8Array(1 + d.length + t.length);
  out[0] = d.length;
  out.set(d, 1);
  out.set(t, 1 + d.length);
  return out;
};
export async function signText(key: CryptoKey, domain: string, text: string): Promise<string> {
  return b64(new Uint8Array(await crypto.subtle.sign('Ed25519', key, frame(domain, text))));
}
async function verifyText(publicB64: string, domain: string, text: string, sig: string): Promise<boolean> {
  const pub = unb64(publicB64);
  const s = unb64(sig);
  if (!pub || pub.length !== 32 || !s || s.length !== 64) return false;
  try {
    const k = await crypto.subtle.importKey('raw', pub, { name: 'Ed25519' }, false, ['verify']);
    return await crypto.subtle.verify('Ed25519', k, s, frame(domain, text));
  } catch {
    return false;
  }
}
/** `name: value` lines, no repeats. */
export function parseLines(text: string): Map<string, string> | null {
  const m = new Map<string, string>();
  for (const line of text.split('\n')) {
    const at = line.indexOf(': ');
    if (at < 1) return null;
    const k = line.slice(0, at);
    if (m.has(k)) return null;
    m.set(k, line.slice(at + 2));
  }
  return m;
}
const fail = (status: number, error: string, say: string): Reply => ({ status, body: { error, say } });
const NONCE = /^[A-Za-z0-9_-]{16,64}$/;
const HEX64 = /^[0-9a-f]{64}$/;

export async function makeEnv(o: { signSeed: U8; atRestSecret: U8; leaseSeconds?: number; salt?: string; now?: () => number }): Promise<Env> {
  const pkcs8 = new Uint8Array([0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20, ...o.signSeed]);
  const sign = await crypto.subtle.importKey('pkcs8', pkcs8, { name: 'Ed25519' }, true, ['sign']);
  // The public half comes from the JWK of the private key.
  const jwk = await crypto.subtle.exportKey('jwk', sign);
  return {
    now: o.now ?? (() => Math.floor(Date.now() / 1000)),
    sign,
    publicKey: jwk.x as string,
    atRest: await crypto.subtle.importKey('raw', o.atRestSecret, 'AES-GCM', false, ['encrypt', 'decrypt']),
    leaseSeconds: o.leaseSeconds ?? LEASE_SECONDS,
    // Its own value: an HMAC of the secret under a label, so the salt (which only feeds client hashes) is never key material.
    salt: o.salt ?? b64(new Uint8Array(await crypto.subtle.sign('HMAC', await crypto.subtle.importKey('raw', o.atRestSecret, { name: 'HMAC', hash: 'SHA-256' }, false, ['sign']), enc.encode('pm/potato-keys/salt/v1'))).slice(0, 16)),
  };
}

// ---- records -------------------------------------------------------------------------------------------------------
interface KeyRec {
  id: string;
  label: string;
  codeHash: string;
  state: 'unused' | 'in use' | 'revoked';
  device: string | null; // sha256 of the device public key, bound by the first unlock
  pc: string | null; // random label shown to the seller
  lastCheck: number | null;
  otherTries: number;
}
interface TplRec {
  seller: string;
  versions: Record<string, string>; // version -> content key sealed at rest (iv.ct)
  keys: KeyRec[];
}

async function sealAtRest(env: Env, ref: string, version: string, key: U8): Promise<string> {
  const iv = rand(12);
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: enc.encode(`${ref}\n${version}`) }, env.atRest, key));
  return `${b64(iv)}.${b64(ct)}`;
}
async function openAtRest(env: Env, ref: string, version: string, sealed: string): Promise<U8 | null> {
  const [iv, ct] = sealed.split('.').map(unb64);
  if (!iv || !ct) return null;
  try {
    return new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-GCM', iv, additionalData: enc.encode(`${ref}\n${version}`) }, env.atRest, ct));
  } catch {
    return null;
  }
}
async function load(store: Store, ref: string): Promise<TplRec | null> {
  const t = await store.get(`t:${ref}`);
  return t ? (JSON.parse(t) as TplRec) : null;
}
const save = (store: Store, ref: string, rec: TplRec) => store.put(`t:${ref}`, JSON.stringify(rec));

/** The server's name for a template: sha256(id \n seller key). The app computes the same. */
export const templateRef = (id: string, sellerKey: string): Promise<string> => sha256Hex(`${id}\n${sellerKey}`);

async function lease(env: Env, ref: string, key: string, device: string, nonce: string) {
  const issued = env.now();
  const text = `ref: ${ref}\nkey: ${key}\ndevice: ${device}\nissued: ${issued}\nuntil: ${issued + env.leaseSeconds}\nnonce: ${nonce}`;
  return { text, sig: await signText(env.sign, D_LEASE, text) };
}
async function refusal(env: Env, ref: string, key: string, nonce: string, why: 'revoked' | 'moved'): Promise<Reply> {
  const text = `ref: ${ref}\nkey: ${key}\nnonce: ${nonce}\nrefused: ${why}`;
  return { status: 200, body: { refused: why, signed: { text, sig: await signText(env.sign, D_REFUSAL, text) } } };
}

async function clientId(env: Env, client: string): Promise<string> {
  return (await sha256Hex(`${client}|${Math.floor(env.now() / 86400)}|${env.salt}`)).slice(0, 24);
}
async function bump(store: Store, key: string, ttl: number): Promise<number> {
  const n = Number((await store.get(key)) ?? 0) + 1;
  await store.put(key, String(n), ttl);
  return n;
}

// ---- one request at a time -----------------------------------------------------------------------------------------
let queue: Promise<unknown> = Promise.resolve();
export function handle(path: string, bodyText: string, store: Store, env: Env, client = ''): Promise<Reply> {
  const run = queue.then(() => route(path, bodyText, store, env, client)).catch((): Reply => fail(500, 'server', 'The key server had a problem.'));
  queue = run;
  return run;
}

async function route(path: string, bodyText: string, store: Store, env: Env, client: string): Promise<Reply> {
  if (bodyText.length > 20_000) return fail(413, 'too_big', 'That request is too big.');
  let body: Record<string, unknown>;
  try {
    body = JSON.parse(bodyText);
    if (!body || typeof body !== 'object' || Array.isArray(body)) throw new Error('shape');
  } catch {
    return fail(400, 'bad_request', 'That request could not be read.');
  }
  switch (path) {
    case '/v1/unlock':
      return unlock(body, store, env, client);
    case '/v1/renew':
      return renew(body, store, env);
    case '/v1/publish':
    case '/v1/keys/new':
    case '/v1/keys/list':
    case '/v1/keys/revoke':
    case '/v1/keys/reset':
      return seller(path, body, store, env);
    default:
      return fail(404, 'not_found', 'There is nothing here.');
  }
}

// ---- seller calls --------------------------------------------------------------------------------------------------
async function seller(path: string, body: Record<string, unknown>, store: Store, env: Env): Promise<Reply> {
  const { text, sig } = body;
  if (typeof text !== 'string' || typeof sig !== 'string') return fail(400, 'bad_request', 'That request could not be read.');
  const f = parseLines(text);
  const sellerKey = f?.get('seller');
  if (!f || !sellerKey || f.get('path') !== path || !(await verifyText(sellerKey, D_SELLER, text, sig))) return fail(401, 'bad_signature', 'The seller signature is not right.');
  const time = Number(f.get('time'));
  const nonce = f.get('nonce') ?? '';
  if (!Number.isFinite(time) || Math.abs(env.now() - time) > 300 || !NONCE.test(nonce)) return fail(401, 'bad_time', 'The clock of this computer is off, or the request is stale.');
  const nonceKey = `n:${await sha256Hex(sellerKey + nonce)}`;
  if (await store.get(nonceKey)) return fail(401, 'replay', 'This request was already used.');
  await store.put(nonceKey, '1', 600);

  const ref = f.get('ref') ?? '';
  if (path === '/v1/publish') {
    const id = f.get('id') ?? '';
    const version = f.get('version') ?? '';
    const ck = unb64(f.get('contentKey') ?? '');
    if (!/^[a-z0-9_-]{1,48}$/.test(id) || !/^[1-9][0-9]{0,5}$/.test(version) || !ck || ck.length !== 32) return fail(400, 'bad_request', 'The template id, version or key is not right.');
    const myRef = await templateRef(id, sellerKey);
    const rec = (await load(store, myRef)) ?? { seller: sellerKey, versions: {}, keys: [] };
    if (rec.versions[version]) return fail(409, 'version_exists', 'This version is already published. Raise the version number of the template first.');
    // Bounds, so one key pair cannot fill the store: versions per template, templates per seller key, publishes per day.
    const mine = `sp:${await sha256Hex(sellerKey)}`;
    const refs: string[] = JSON.parse((await store.get(mine)) ?? '[]');
    if (Object.keys(rec.versions).length >= MAX_VERSIONS || (!refs.includes(myRef) && refs.length >= MAX_TEMPLATES)) return fail(429, 'too_many_templates', 'This seller key has published as much as is allowed.');
    if ((await bump(store, `pd:${mine}:${Math.floor(env.now() / 86400)}`, 86400)) > PUBLISH_PER_DAY) return fail(429, 'too_many_publishes', 'Too many publishes today. Try again tomorrow.');
    if (!refs.includes(myRef)) await store.put(mine, JSON.stringify([...refs, myRef]));
    rec.versions[version] = await sealAtRest(env, myRef, version, ck);
    await save(store, myRef, rec);
    return { status: 200, body: { ref: myRef } };
  }
  const rec = HEX64.test(ref) ? await load(store, ref) : null;
  // The same answer for "no such template" and "not yours".
  if (!rec || rec.seller !== sellerKey) return fail(404, 'unknown_template', 'This template was not published from this seller key.');
  if (path === '/v1/keys/list') {
    return { status: 200, body: { keys: rec.keys.map((k) => ({ keyId: k.id, label: k.label, state: k.state, pc: k.pc, lastCheck: k.lastCheck, otherTries: k.otherTries })) } };
  }
  if (path === '/v1/keys/new') {
    const label = String(f.get('label') ?? '').replace(/[\u0000-\u001f\u007f​-‏‪-‮⁦-⁩]/g, '').trim().slice(0, 40);
    if (!label) return fail(400, 'bad_request', 'Give the key a name.');
    if (rec.keys.length >= MAX_KEYS || (await bump(store, `d:${ref}:${Math.floor(env.now() / 86400)}`, 86400)) > KEYS_PER_DAY) return fail(429, 'too_many_keys', 'Too many keys made today.');
    const chars = rand(12);
    const body12 = [...chars].map((c) => ALPHABET[c & 31]).join('');
    const code = `POTATO-${body12.slice(0, 4)}-${body12.slice(4, 8)}-${body12.slice(8, 12)}`;
    const id = hex(rand(6));
    rec.keys.push({ id, label, codeHash: await codeHash(ref, code), state: 'unused', device: null, pc: null, lastCheck: null, otherTries: 0 });
    await save(store, ref, rec);
    return { status: 200, body: { keyId: id, code } };
  }
  const k = rec.keys.find((x) => x.id === f.get('keyId'));
  if (!k) return fail(404, 'unknown_key', 'There is no such key.');
  if (path === '/v1/keys/revoke') k.state = 'revoked';
  else {
    // Reset: a new PC may take this key. A revoked key stays revoked.
    k.device = null;
    k.pc = null;
    k.otherTries = 0;
    if (k.state === 'in use') k.state = 'unused';
  }
  await save(store, ref, rec);
  return { status: 200, body: { ok: true } };
}

const normCode = (c: unknown): string | null => {
  const s = String(c ?? '').toUpperCase().replace(/[\s]/g, '');
  return /^POTATO-[A-Z2-9]{4}-[A-Z2-9]{4}-[A-Z2-9]{4}$/.test(s) ? s : null;
};
const codeHash = (ref: string, code: string) => sha256Hex(`pm/potato-key-code/v1\n${ref}\n${code}`);
const pcLabel = () => `PC-${hex(rand(2)).toUpperCase()}`;

// ---- buyer calls ---------------------------------------------------------------------------------------------------
async function wrap(env: Env, rec: TplRec, ref: string, version: string, devicePub: U8): Promise<string | null> {
  const sealed = rec.versions[version];
  const key = sealed ? await openAtRest(env, ref, version, sealed) : null;
  if (!key) return null;
  return b64(await hpkeSeal(devicePub, enc.encode(`pm/potato-template-key/v1\n${ref}\n${version}`), key));
}
function devicePubOf(v: unknown): U8 | null {
  const b = typeof v === 'string' ? unb64(v) : null;
  return b && b.length === 65 && b[0] === 4 ? b : null;
}

async function unlock(body: Record<string, unknown>, store: Store, env: Env, client: string): Promise<Reply> {
  const { ref, version, nonce } = body as Record<string, string>;
  const code = normCode(body.code);
  const devicePub = devicePubOf(body.devicePub);
  if (typeof ref !== 'string' || !HEX64.test(ref) || !/^[1-9][0-9]{0,5}$/.test(String(version)) || typeof nonce !== 'string' || !NONCE.test(nonce) || !devicePub) {
    return fail(400, 'bad_request', 'That request could not be read.');
  }
  const hour = Math.floor(env.now() / 3600);
  const mine = `r:${ref}:${await clientId(env, client)}:${hour}`;
  const all = `r:${ref}:*:${hour}`;
  const miss = async (r: Reply) => {
    await bump(store, mine, 3600);
    await bump(store, all, 3600);
    return r;
  };
  // The per-CLIENT limit comes first, before any lookup: a poster who has missed too often learns nothing more, right or wrong.
  if (Number((await store.get(mine)) ?? 0) >= TRIES_PER_CLIENT) return fail(429, 'rate', 'Too many tries. Wait an hour and try again.');
  const rec = await load(store, ref);
  const hash = code ? await codeHash(ref, code) : null;
  const k = rec && hash ? rec.keys.find((x) => x.codeHash === hash) : undefined;
  // Only a MISS counts. The per-template limit applies to misses only, so junk posts at a public template ref cannot lock real
  // buyers out; the per-client limit above applies to everything that client posts. A code of the wrong shape or a template that
  // does not exist counts for nothing, so it cannot fill the store either.
  if (!code || !rec) return fail(403, 'wrong_code', 'That key is not right.');
  if (!k) {
    if (Number((await store.get(all)) ?? 0) >= TRIES_PER_REF) return fail(429, 'rate', 'Too many tries. Wait an hour and try again.');
    return miss(fail(403, 'wrong_code', 'That key is not right.'));
  }
  if (k.state === 'revoked') return fail(403, 'revoked', 'The seller turned off this key.');
  const device = await sha256Hex(devicePub);
  if (k.device && k.device !== device) {
    k.otherTries += 1;
    await save(store, ref, rec);
    return fail(403, 'used_elsewhere', 'This key is already used on another PC.');
  }
  const wrapped = await wrap(env, rec, ref, String(version), devicePub);
  if (!wrapped) return fail(404, 'no_version', 'This version of the template was not published.');
  if (!k.device) {
    k.device = device;
    k.pc = pcLabel();
  }
  k.state = 'in use';
  k.lastCheck = env.now();
  await save(store, ref, rec);
  return { status: 200, body: { keyId: k.id, wrapped, lease: await lease(env, ref, k.id, device, nonce) } };
}

async function renew(body: Record<string, unknown>, store: Store, env: Env): Promise<Reply> {
  const { ref, keyId, version, nonce } = body as Record<string, string>;
  const devicePub = devicePubOf(body.devicePub);
  if (typeof ref !== 'string' || !HEX64.test(ref) || typeof keyId !== 'string' || !/^[0-9a-f]{12}$/.test(keyId) || typeof nonce !== 'string' || !NONCE.test(nonce) || !devicePub) {
    return fail(400, 'bad_request', 'That request could not be read.');
  }
  const rec = await load(store, ref);
  const k = rec?.keys.find((x) => x.id === keyId);
  if (!rec || !k) return fail(404, 'unknown_key', 'The key server does not know this key.');
  if (k.state === 'revoked') return refusal(env, ref, keyId, nonce, 'revoked');
  const device = await sha256Hex(devicePub);
  // A reset key has no PC until someone unlocks it again, so the old PC is "moved" too. Renewing never binds.
  if (k.device !== device) return refusal(env, ref, keyId, nonce, 'moved');
  k.lastCheck = env.now();
  await save(store, ref, rec);
  const out: Record<string, unknown> = { lease: await lease(env, ref, keyId, device, nonce) };
  if (/^[1-9][0-9]{0,5}$/.test(String(version))) {
    const w = await wrap(env, rec, ref, String(version), devicePub);
    if (w) out.wrapped = w;
  }
  return { status: 200, body: out };
}
