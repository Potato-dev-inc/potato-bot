// The Vault (Settings > Vault): logins, payment cards, identities and secure notes bots can use without seeing the secret part.
// Rust (`potato/vault.rs`, `commands/potato_vault.rs`) keeps every secret in the OS credential store and the rest in a file in
// the app's data folder. The list below is metadata only: a password, card number, CVC or note text never comes back in it.
// The one call that returns a secret is `reveal` (a deliberate Show click); `copy` puts it on the clipboard from Rust.
import { invoke } from '@tauri-apps/api/core';
import { isTauri } from './cockpit-api';
import { t } from './i18n';

export type VaultKind = 'login' | 'card' | 'identity' | 'note';
/** The saved parts a person can Show or Copy. */
export type VaultPart = 'password' | 'number' | 'cvc' | 'note';

export interface VaultItem {
  id: string;
  kind: VaultKind | null;
  title: string;
  /** Login: the https site it is saved for. */
  site?: string | null;
  username?: string | null;
  autoSignIn: boolean;
  brand?: string | null;
  last4?: string | null;
  exp?: string | null;
  holder?: string | null;
  fullName?: string | null;
  email?: string | null;
  phone?: string | null;
  address?: string | null;
  /** Which secret parts are saved (names only). */
  secrets: string[];
  createdMs: number;
  updatedMs: number;
}

export interface VaultApproval {
  bot: string;
  item: string;
  at: number;
}

export interface VaultUse {
  bot: string;
  item: string;
  what: string;
  at: number;
}

export interface VaultList {
  items: VaultItem[];
  approvals: VaultApproval[];
  uses: VaultUse[];
  /** Bot id to its name. */
  bots: Record<string, string>;
  /** False when the OS credential store does not work: nothing can be saved then. */
  secure: boolean;
  label: string;
  /** The app's two hard switches: paying with a saved card, and signing in without asking. Both are off until the safer bot computer. */
  paymentsEnabled?: boolean;
  autoSigninEnabled?: boolean;
}

/** What the editor sends. A secret part left out of an edit stays as it was. */
export interface VaultInput {
  id?: string;
  kind?: VaultKind;
  title: string;
  site?: string;
  username?: string;
  autoSignIn?: boolean;
  password?: string;
  number?: string;
  cvc?: string;
  exp?: string;
  holder?: string;
  fullName?: string;
  email?: string;
  phone?: string;
  address?: string;
  note?: string;
}

/** What a sign-in card may offer: a login saved for exactly the card's site. No secret. */
export interface SavedLogin {
  id: string;
  title: string;
  username: string;
  autoSignIn: boolean;
}

export interface VaultTransport {
  list(): Promise<VaultList>;
  save(input: VaultInput): Promise<VaultItem>;
  remove(id: string): Promise<void>;
  /** The one call that returns a secret. */
  reveal(id: string, part: VaultPart): Promise<string>;
  /** Puts the secret on the clipboard from the app; the app empties the clipboard after 30 seconds if it still holds it. */
  copy(id: string, part: VaultPart): Promise<void>;
  setAuto(id: string, on: boolean): Promise<void>;
  revoke(botId: string, itemId: string): Promise<void>;
}

/** How long a shown secret stays on screen, and how long a copied one stays on the clipboard. */
export const SECRET_SHOWN_MS = 30_000;

const notOnDesktop = () => t('The Vault needs the Potato Bot desktop app.');
const desktop = <T,>(work: () => Promise<T>): Promise<T> => (isTauri() ? work() : Promise.reject(new Error(notOnDesktop())));

export const tauriVaultTransport: VaultTransport = {
  list: () => desktop(() => invoke<VaultList>('vault_list')),
  save: (input) => desktop(() => invoke<VaultItem>('vault_save', { input })),
  remove: (id) => desktop(() => invoke<void>('vault_delete', { id })),
  reveal: (id, part) => desktop(() => invoke<string>('vault_reveal', { id, part })),
  copy: (id, part) => desktop(() => invoke<void>('vault_copy', { id, part })),
  setAuto: (id, on) => desktop(() => invoke<void>('vault_set_auto', { id, on })),
  revoke: (botId, itemId) => desktop(() => invoke<void>('vault_revoke', { botId, itemId })),
};

export interface FakeVaultTransport extends VaultTransport {
  readonly calls: { method: keyof VaultTransport; args: unknown[] }[];
  readonly items: VaultItem[];
}

export interface FakeVaultSeed {
  items?: VaultItem[];
  approvals?: VaultApproval[];
  uses?: VaultUse[];
  bots?: Record<string, string>;
  secure?: boolean;
  payments?: boolean;
  autoSignin?: boolean;
  /** Secret parts by `${id}:${part}`; only `reveal` returns them. */
  secrets?: Record<string, string>;
  fail?: string;
}

const luhnBrand = (digits: string) => (digits.startsWith('4') ? 'Visa' : /^5[1-5]/.test(digits) ? 'Mastercard' : /^3[47]/.test(digits) ? 'Amex' : 'Card');

/** An in-memory `VaultTransport` for tests and the screenshot pages. The call log never holds a secret (a secret shows as `[hidden]`). */
export function fakeVaultTransport(seed: FakeVaultSeed = {}): FakeVaultTransport {
  const items = (seed.items ?? []).map((i) => ({ ...i }));
  const approvals = [...(seed.approvals ?? [])];
  const secrets = { ...(seed.secrets ?? {}) };
  const calls: FakeVaultTransport['calls'] = [];
  let next = 1;
  const run = <T,>(method: keyof VaultTransport, args: unknown[], work: () => T): Promise<T> => {
    calls.push({ method, args });
    if (seed.fail) return Promise.reject(new Error(seed.fail));
    return Promise.resolve().then(work);
  };
  return {
    calls,
    items,
    list: () => run('list', [], () => ({ items: items.map((i) => ({ ...i })), approvals: [...approvals], uses: [...(seed.uses ?? [])], bots: seed.bots ?? {}, secure: seed.secure ?? true, label: 'Windows Credential Manager', paymentsEnabled: seed.payments ?? false, autoSigninEnabled: seed.autoSignin ?? false })),
    save: (input) =>
      run('save', [{ ...input, password: input.password ? '[hidden]' : undefined, number: input.number ? '[hidden]' : undefined, cvc: input.cvc ? '[hidden]' : undefined, note: input.note ? '[hidden]' : undefined }], () => {
        const old = items.find((i) => i.id === input.id);
        const id = old?.id ?? `v${next++}`;
        const digits = (input.number ?? '').replace(/\D/g, '');
        const item: VaultItem = {
          ...(old ?? { id, kind: input.kind ?? 'login', autoSignIn: false, secrets: [], createdMs: 1, updatedMs: 1 }),
          title: input.title,
          site: input.site ? `https://${input.site.replace(/^https:\/\//, '')}` : old?.site,
          username: input.username ?? old?.username,
          autoSignIn: input.autoSignIn ?? old?.autoSignIn ?? false,
          exp: input.exp ?? old?.exp,
          holder: input.holder ?? old?.holder,
          fullName: input.fullName ?? old?.fullName,
          email: input.email ?? old?.email,
          phone: input.phone ?? old?.phone,
          address: input.address ?? old?.address,
          brand: digits ? luhnBrand(digits) : old?.brand,
          last4: digits ? digits.slice(-4) : old?.last4,
          secrets: [...(old?.secrets ?? [])],
        };
        for (const [part, value] of [['password', input.password], ['number', digits || undefined], ['cvc', input.cvc], ['note', input.note]] as const) {
          if (!value) continue;
          secrets[`${id}:${part}`] = value;
          if (!item.secrets.includes(part)) item.secrets.push(part);
        }
        if (old) Object.assign(old, item);
        else items.push(item);
        return { ...item };
      }),
    remove: (id) =>
      run('remove', [id], () => {
        const at = items.findIndex((i) => i.id === id);
        if (at >= 0) items.splice(at, 1);
        for (const key of Object.keys(secrets)) if (key.startsWith(`${id}:`)) delete secrets[key];
      }),
    reveal: (id, part) => run('reveal', [id, part], () => secrets[`${id}:${part}`] ?? ''),
    copy: (id, part) => run('copy', [id, part], () => undefined),
    setAuto: (id, on) =>
      run('setAuto', [id, on], () => {
        const item = items.find((i) => i.id === id);
        if (item) item.autoSignIn = on;
      }),
    revoke: (botId, itemId) =>
      run('revoke', [botId, itemId], () => {
        const at = approvals.findIndex((a) => a.bot === botId && a.item === itemId);
        if (at >= 0) approvals.splice(at, 1);
      }),
  };
}
