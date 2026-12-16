// Helper templates on the desktop (Labs switch `potato_templates_enabled`, which needs Workflows). Field names are the Rust ones
// (snake_case). A template is data until the person has seen every step: open gives a preview, "Fit it to me" gives a list of
// changes that Rust worked out, and Install needs the hash the person looked at. `fakeTemplatesTransport` is the in-memory twin.
import { invoke } from '@tauri-apps/api/core';
import { isTauri } from './cockpit-api';
import { t } from './i18n';

export interface TplStep { name: string; text: string; flags: string[]; arrows: string[] }
export interface TplWorkflow { folder: string; name: string; starts: string[]; sites: string[]; limits: string[]; steps: TplStep[]; sends: number; calls: string[]; samples: number }
export interface TplWatch { app: string; package: string; words: string[]; per_day: number; orders: string; flag: string }
export interface TplPreview {
  id: string;
  version: number;
  name: string;
  language: string;
  voice: string;
  seller: string;
  seller_key: string;
  seller_note: string;
  hash: string;
  seller_says: string;
  watches: TplWatch[];
  notebooks: string[];
  instructions: string;
  rules: string[];
  workflows: TplWorkflow[];
  counts: { watches: number; notebooks: number; workflows: number; steps: number; sends: number; sites: number; calls: number };
  money: string;
}
export interface TplOpened { incoming: number; preview: TplPreview; hash: string }
/** A locked pack: only its open header. The body is not readable until a key from the seller is entered. */
export interface TplLockedHead { id: string; version: number; name: string; about: string; language: string; seller: string }
export interface TplOpenedLocked { incoming: number; locked: true; head: TplLockedHead; fingerprint: string; ready: boolean }
export const isLocked = (o: TplOpened | TplOpenedLocked): o is TplOpenedLocked => 'locked' in o && o.locked === true;
export interface TplKeyRow { keyId: string; label: string; state: 'unused' | 'in use' | 'revoked'; pc: string | null; lastCheck: number | null; otherTries: number }
export interface TplPublished { ref: string; id: string; version: number }
/** What a locked helper's page shows. `until` and `checked` are seconds since 1970. */
export interface TplLockStatus { state: 'ok' | 'offline' | 'revoked' | 'moved' | 'no_server' | 'invalid'; ref: string; id: string; until: number; checked: number; say: string }
export interface TplChange { file: string; what: string; before: string; after: string; needs_yes: boolean }
export interface TplChanges {
  incoming: number;
  /** '' (no adapt), 'running <ms>', 'done', 'failed' or 'ended'. */
  status: string;
  changes: TplChange[];
  /** Why the adapted files were refused (a raised limit, a changed seller), or null. */
  refused: string | null;
  /** What would be installed, and its hash. */
  preview: TplPreview;
  hash: string;
  originalHash: string;
}
export interface TplSuspect { path: string; line: number; text: string; why: string; key: string }
export interface TplDraft {
  id: string;
  files: Record<string, string>;
  suspects: TplSuspect[];
  problems: string[];
  counts: { notebooks: number; workflows: number; samples: number };
}
export interface TplPacked { sha256: string; shareText: string; name: string; path?: string; locked?: boolean; ref?: string | null }

export interface TemplatesTransport {
  exportDraft(bot: string, seller: string): Promise<TplDraft>;
  exportEdit(id: string, path: string, text: string): Promise<TplDraft>;
  /** `ok`: keys of the suspects marked fine. `read`: every file path the seller read in full. */
  exportPack(id: string, ok: string[], read: string[], link: string | null, path: string | null, locked?: boolean): Promise<TplPacked>;
  /** A file path, or a link or code (never both required). A locked pack comes back as its header only. */
  open(input: { path?: string; link?: string }): Promise<TplOpened | TplOpenedLocked>;
  /** Template keys (Labs): whether this build has a key server, and the buyer's and seller's calls. The key is never kept. */
  locksReady(): Promise<boolean>;
  /** A key for a helper that was paused (turned off or moved) re-attaches that helper: `rebound` and nothing to install. */
  unlock(incoming: number, code: string): Promise<TplOpened | TplRebound>;
  published(bot: string): Promise<TplPublished[]>;
  keys(ref: string): Promise<{ keys: TplKeyRow[]; now: number }>;
  /** The code comes back once. */
  keyNew(ref: string, label: string): Promise<{ keyId: string; code: string }>;
  keyRevoke(ref: string, keyId: string): Promise<void>;
  keyReset(ref: string, keyId: string): Promise<void>;
  lockStatus(bot: string): Promise<TplLockStatus | null>;
  /** "Check now": `problem` says why the server could not be asked (the helper keeps running until its lease ends). */
  lockCheck(bot: string): Promise<{ status: TplLockStatus | null; problem: string | null }>;
  adapt(incoming: number, bot: string, wish: string): Promise<void>;
  changes(incoming: number): Promise<TplChanges>;
  keepOriginal(incoming: number): Promise<void>;
  /** `yes`: the `changeKey` of every change the person ticked. */
  install(incoming: number, useAdapted: boolean, seenHash: string, yes: string[], bot: string): Promise<{ bot: string; workflows: number }>;
}

const NOT_ON_DESKTOP = () => new Error(t('Templates work in the desktop app.'));
const desktop = <T,>(cmd: string, args: Record<string, unknown>): Promise<T> => (isTauri() ? invoke<T>(cmd, args) : Promise.reject(NOT_ON_DESKTOP()));

export const tauriTemplatesTransport: TemplatesTransport = {
  exportDraft: (bot, seller) => desktop('potato_template_export_draft', { bot, seller }),
  exportEdit: (id, path, text) => desktop('potato_template_export_edit', { id, path, text }),
  exportPack: (id, ok, read, link, path, locked) => desktop('potato_template_export_pack', { id, ok, read, link, path, locked: locked ?? false }),
  open: ({ path, link }) => desktop('potato_template_open', { path: path ?? null, link: link ?? null }),
  locksReady: () => desktop('potato_template_locks_ready', {}),
  unlock: (incoming, code) => desktop('potato_template_unlock', { incoming, code }),
  published: (bot) => desktop('potato_template_published', { bot }),
  keys: (templateRef) => desktop('potato_template_keys', { templateRef }),
  keyNew: (templateRef, label) => desktop('potato_template_key_new', { templateRef, label }),
  keyRevoke: (templateRef, keyId) => desktop('potato_template_key_revoke', { templateRef, keyId }),
  keyReset: (templateRef, keyId) => desktop('potato_template_key_reset', { templateRef, keyId }),
  lockStatus: (bot) => desktop('potato_template_lock_status', { bot }),
  lockCheck: (bot) => desktop('potato_template_lock_check', { bot }),
  adapt: (incoming, bot, wish) => desktop('potato_template_adapt', { incoming, bot, wish }),
  changes: (incoming) => desktop('potato_template_changes', { incoming }),
  keepOriginal: (incoming) => desktop('potato_template_keep_original', { incoming }),
  install: (incoming, useAdapted, seenHash, yes, bot) => desktop('potato_template_install', { incoming, useAdapted, seenHash, yes, bot }),
};

export const TEMPLATE_COPY = Object.freeze({
  fromTemplate: 'From a template',
  shareTitle: 'Share as a template',
  importTitle: 'Open a template',
  sellerNote: 'The seller says (not checked by Potato)',
});

/** The key the Rust side checks a tick against. */
export const changeKey = (c: TplChange): string => `${c.file}|${c.what}`;

/** Apps a person knows by name. A package that is not here is shown as an app Potato does not know: the package itself always shows. */
const KNOWN_APPS: Record<string, string> = {
  'com.shopee.seller': 'Shopee Seller',
  'com.shopee.tw': 'Shopee',
  'jp.naver.line.android': 'LINE',
  'com.google.android.apps.messaging': 'Messages (SMS)',
  'com.android.mms': 'Messages (SMS)',
  'com.whatsapp': 'WhatsApp',
  'org.telegram.messenger': 'Telegram',
  'com.facebook.orca': 'Messenger',
  'com.google.android.gm': 'Gmail',
  'com.ruten.app': 'Ruten',
};
/** "checked today", "checked 3 days ago" from a time in seconds. */
export interface TplRebound {
  incoming: number;
  rebound: true;
  bot: string;
}
export const isRebound = (o: TplOpened | TplRebound): o is TplRebound => 'rebound' in o;

export function checkedWords(seconds: number | null, nowSeconds: number): string {
  if (!seconds) return t('not checked yet');
  const days = Math.floor((nowSeconds - seconds) / 86_400);
  return days <= 0 ? t('checked today') : t('checked {n} days ago', { n: String(days) });
}

/** The words on a locked helper's page (one line) from its status; `until` is shown as a date in the person's language. */
export function lockLine(s: TplLockStatus, nowSeconds: number, locale?: string): string {
  if (s.state === 'ok') return t('Seller key: {checked}. Works offline until {date}.', { checked: checkedWords(s.checked, nowSeconds), date: new Date(s.until * 1000).toLocaleDateString(locale, { day: 'numeric', month: 'short' }) });
  if (s.state === 'revoked') return t('Paused: the seller turned off this key. Open the template file again and enter a new key to continue.');
  if (s.state === 'moved') return t('Paused: the seller moved this key to another computer. Open the template file again and enter the key to continue here.');
  if (s.state === 'no_server') return t('Paused: this version cannot check keys.');
  return t('Paused: connect to the internet so the key can be checked.');
}

export const knownAppName = (pkg: string): string | null => KNOWN_APPS[pkg] ?? null;

/** Short words for the flag chips a step or watch carries. */
export const flagWords = (flag: string): string => t(flag.charAt(0).toUpperCase() + flag.slice(1));

export function fakeTemplatesTransport(over: Partial<{ preview: TplPreview; changes: TplChanges; draft: TplDraft; locked: TplLockedHead; status: TplLockStatus | null; ready: boolean }> = {}): { transport: TemplatesTransport; calls: string[] } {
  const calls: string[] = [];
  const preview: TplPreview = over.preview ?? {
    id: 'shop-helper', version: 1, name: 'Shop helper', language: 'en', voice: 'potato', seller: 'Fake Seller', seller_key: 'k', seller_note: 'Seller name is not checked by Potato', hash: 'h-orig',
    seller_says: 'Hello from the seller.', watches: [{ app: 'Shopee Seller', package: 'com.shopee.seller', words: ['order'], per_day: 20, orders: 'Tell me.', flag: 'new app watch' }], notebooks: ['faq'],
    instructions: 'Be kind.', rules: ['Never promise a date.'],
    workflows: [{ folder: 'new-order', name: 'New order', starts: ['watch Shopee Seller'], sites: ['seller.shopee.tw'], limits: ['20 runs a day'], steps: [{ name: 'Send reply', text: 'Send: Send reply - waits for your tap', flags: ['needs tap'], arrows: [] }], sends: 1, calls: [], samples: 1 }],
    counts: { watches: 1, notebooks: 1, workflows: 1, steps: 1, sends: 1, sites: 1, calls: 0 }, money: 'No step can pay. Sending always waits for your tap.',
  };
  const adapted: TplChanges = over.changes ?? {
    incoming: 1, status: 'done', refused: null, hash: 'h-adapt', originalHash: 'h-orig', preview: { ...preview, hash: 'h-adapt' },
    changes: [{ file: 'workflows/new-order/workflow.md', what: 'new site seller.ruten.com.tw', before: 'sites: seller.shopee.tw', after: 'sites: seller.shopee.tw, seller.ruten.com.tw', needs_yes: true }],
  };
  let adaptedOn = false;
  const transport: TemplatesTransport = {
    exportDraft: async (bot, seller) => { calls.push(`exportDraft ${bot} ${seller}`); return over.draft ?? { id: 'shop-helper', files: { 'helper.md': 'x' }, suspects: [], problems: [], counts: { notebooks: 0, workflows: 1, samples: 0 } }; },
    exportEdit: async (id, path) => { calls.push(`exportEdit ${id} ${path}`); return { ...(over.draft ?? { id, files: {}, suspects: [], problems: [], counts: { notebooks: 0, workflows: 0, samples: 0 } }), suspects: [] }; },
    exportPack: async (id, ok, read, link, path, locked) => { calls.push(`exportPack ${id} ${ok.join(',')} read=${read.length} ${link ?? ''} ${path ?? ''}${locked ? ' locked' : ''}`); return { sha256: 'abc', shareText: `${link ?? ''}#potato-sha256=abc`, name: 'shop-helper.potato-template.txt', path: path ?? undefined, locked: !!locked, ref: locked ? 'r'.repeat(64) : null }; },
    open: async (input) => {
      calls.push(`open ${input.path ?? input.link}`);
      return over.locked ? { incoming: 1, locked: true as const, head: over.locked, fingerprint: 'fakefprint', ready: over.ready ?? true } : { incoming: 1, preview, hash: preview.hash };
    },
    locksReady: async () => over.ready ?? true,
    unlock: async (incoming, code) => {
      calls.push(`unlock ${incoming} ${code.length}`);
      if (code.trim().toUpperCase() !== 'POTATO-TEST-0000-0000') throw new Error(t('That key is not right.'));
      return { incoming, preview, hash: preview.hash };
    },
    published: async (bot) => { calls.push(`published ${bot}`); return [{ ref: 'r'.repeat(64), id: 'shop-helper', version: 1 }]; },
    keys: async (ref) => { calls.push(`keys ${ref.slice(0, 4)}`); return { now: 1_800_000_000, keys: [{ keyId: 'a1', label: 'Yuki', state: 'in use', pc: 'PC-4F2A', lastCheck: 1_800_000_000 - 3 * 86_400, otherTries: 2 }, { keyId: 'a2', label: 'Tester', state: 'unused', pc: null, lastCheck: null, otherTries: 0 }, { keyId: 'a3', label: 'Old', state: 'revoked', pc: 'PC-91C0', lastCheck: 1_800_000_000 - 9 * 86_400, otherTries: 0 }] }; },
    keyNew: async (ref, label) => { calls.push(`keyNew ${label}`); return { keyId: 'a9', code: 'POTATO-TEST-0000-0000' }; },
    keyRevoke: async (ref, keyId) => { calls.push(`keyRevoke ${keyId}`); },
    keyReset: async (ref, keyId) => { calls.push(`keyReset ${keyId}`); },
    lockStatus: async (bot) => { calls.push(`lockStatus ${bot}`); return over.status ?? null; },
    lockCheck: async (bot) => { calls.push(`lockCheck ${bot}`); return { status: over.status ?? null, problem: null }; },
    adapt: async (incoming, bot, wish) => { calls.push(`adapt ${incoming} ${bot} ${wish}`); adaptedOn = true; },
    changes: async (incoming) => (adaptedOn ? adapted : { incoming, status: '', changes: [], refused: null, preview, hash: preview.hash, originalHash: preview.hash }),
    keepOriginal: async (incoming) => { calls.push(`keepOriginal ${incoming}`); adaptedOn = false; },
    install: async (incoming, useAdapted, seenHash, yes, bot) => { calls.push(`install ${incoming} ${useAdapted} ${seenHash} yes=${yes.length} ${bot}`); return { bot, workflows: 1 }; },
  };
  return { transport, calls };
}
