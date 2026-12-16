// Settings > Vault: the logins, payment cards, identities and secure notes bots may use without seeing the secret part.
// The list is metadata only. A secret (password, card number, CVC, note text) is typed into a box the page does not own (an
// uncontrolled input: read once when Save is pressed, then emptied), is saved by the app in the OS credential store, and comes
// back only when the person presses Show or Copy. A shown secret hides itself after 30 seconds (and when the editor closes);
// Copy happens in the app, which empties the clipboard after 30 seconds if it still holds that text.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { localized, t } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import { SECRET_SHOWN_MS, tauriVaultTransport, type VaultInput, type VaultItem, type VaultKind, type VaultList, type VaultPart, type VaultTransport } from '../../../lib/vault';
import '../../../styles/settings-vault.css';
import type { ConfirmOptions } from '../model';
import { Btn, FieldInput, FieldLabel, Note } from '../settings-ui';

export const VAULT_COPY = localized({
  all: 'All',
  logins: 'Logins',
  payments: 'Payments',
  more: 'More',
  identities: 'Identities',
  notes: 'Notes',
  search: 'Search the Vault',
  newItem: 'New item',
  newLogin: 'Login',
  newCard: 'Card',
  newIdentity: 'Identity',
  newNote: 'Secure note',
  empty: 'Nothing saved yet. Add a login, a card or your details, and bots can use them without ever seeing the password or the card number.',
  noMatch: 'Nothing in the Vault matches that.',
  loadFailed: 'Could not load the Vault.',
  saveFailed: 'Could not save that.',
  noStore: 'Secure storage is not available on this computer, so the Vault cannot keep anything.',
  privacy: (label: string) => t('Passwords and card numbers are kept in {label}, not in a file. Bots never see them: the app types them into the page for you.', { label }),
});

type Filter = 'all' | VaultKind;

const KIND_WORD: Record<VaultKind, string> = { login: 'Login', card: 'Card', identity: 'Identity', note: 'Secure note' };

/** What a row says under its title. Never a secret: a user name, the last 4 digits, an email. */
export function subLine(item: VaultItem): string {
  if (item.kind === 'login') return item.username ?? '';
  if (item.kind === 'card') return `•••• ${item.last4 ?? ''}${item.exp ? ` · ${item.exp}` : ''}`;
  if (item.kind === 'identity') return item.email ?? item.fullName ?? item.phone ?? '';
  return t('Secure note');
}

const TILE_COLOURS = 6;
/** One of the theme's six bot colours, the same one for the same title every time. */
function tileColour(title: string): number {
  let sum = 0;
  for (const ch of title) sum = (sum * 31 + ch.codePointAt(0)!) % 997;
  return (sum % TILE_COLOURS) + 1;
}

function Glyph({ kind }: { kind: VaultKind | null }) {
  const common = { width: 16, height: 16, viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', strokeWidth: 1.8, strokeLinecap: 'round' as const, strokeLinejoin: 'round' as const, 'aria-hidden': true };
  if (kind === 'card') return <svg {...common}><rect x="3" y="6" width="18" height="12" rx="2" /><path d="M3 10h18" /></svg>;
  if (kind === 'identity') return <svg {...common}><circle cx="12" cy="9" r="3.5" /><path d="M5 20c1-4 4-5.5 7-5.5s6 1.5 7 5.5" /></svg>;
  if (kind === 'note') return <svg {...common}><path d="M6 3h9l3 3v15H6z" /><path d="M9 11h6M9 15h6" /></svg>;
  return <svg {...common}><circle cx="8" cy="12" r="3.5" /><path d="M11.5 12H21M17 12v3" /></svg>;
}

export function VaultTile({ item }: { item: VaultItem }) {
  if (item.kind === 'login') {
    return (
      <span className="vt-tile is-letter" data-colour={tileColour(item.title)} aria-hidden="true">
        {(item.title.trim().charAt(0) || '?').toUpperCase()}
      </span>
    );
  }
  return (
    <span className="vt-tile" aria-hidden="true">
      <Glyph kind={item.kind} />
    </span>
  );
}

function Chevron() {
  return (
    <svg className="vt-chevron" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M9 6l6 6-6 6" />
    </svg>
  );
}

export interface VaultPageProps {
  transport?: VaultTransport;
  confirm?: (options: ConfirmOptions) => Promise<boolean>;
}

export function VaultPage({ transport = tauriVaultTransport, confirm }: VaultPageProps) {
  const [data, setData] = useState<VaultList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [filter, setFilter] = useState<Filter>('all');
  const [query, setQuery] = useState('');
  const [menu, setMenu] = useState<'more' | 'new' | null>(null);
  const [editing, setEditing] = useState<{ item?: VaultItem; kind: VaultKind } | null>(null);

  const load = useCallback(() => {
    transport.list().then(
      (list) => setData(list),
      (e: unknown) => setError(plainError(e, VAULT_COPY.loadFailed)),
    );
  }, [transport]);
  useEffect(load, [load]);

  const counts = useMemo(() => {
    const c = { all: 0, login: 0, card: 0, identity: 0, note: 0 };
    for (const i of data?.items ?? []) {
      c.all++;
      if (i.kind) c[i.kind]++;
    }
    return c;
  }, [data]);

  const shown = useMemo(() => {
    const q = query.trim().toLowerCase();
    return (data?.items ?? [])
      .filter((i) => filter === 'all' || i.kind === filter)
      .filter((i) => q === '' || [i.title, i.site, subLine(i), i.fullName, i.email].some((v) => (v ?? '').toLowerCase().includes(q)))
      .sort((a, b) => a.title.localeCompare(b.title));
  }, [data, filter, query]);

  if (editing && data) {
    return (
      <Editor
        key={editing.item?.id ?? `new-${editing.kind}`}
        transport={transport}
        data={data}
        item={editing.item}
        kind={editing.kind}
        confirm={confirm}
        onClose={() => {
          setEditing(null);
          load();
        }}
      />
    );
  }

  const tab = (id: Filter, label: string, n: number) => (
    <button key={id} type="button" role="tab" aria-selected={filter === id} className="vt-tab" onClick={() => { setFilter(id); setMenu(null); }}>
      {label} <span className="vt-count">{n}</span>
    </button>
  );
  const moreOn = filter === 'identity' || filter === 'note';

  return (
    <section className="vt" aria-label={t('Vault')}>
      {error && <Note role="alert">{error}</Note>}
      {data && !data.secure && <Note role="alert">{VAULT_COPY.noStore}</Note>}
      <div className="vt-bar">
        <div className="vt-tabs" role="tablist" aria-label={t('Vault')}>
          {tab('all', VAULT_COPY.all, counts.all)}
          {tab('login', VAULT_COPY.logins, counts.login)}
          {tab('card', VAULT_COPY.payments, counts.card)}
          <span className="vt-menuwrap">
            <button type="button" role="tab" aria-selected={moreOn} aria-haspopup="menu" aria-expanded={menu === 'more'} className="vt-tab" onClick={() => setMenu(menu === 'more' ? null : 'more')}>
              {filter === 'identity' ? VAULT_COPY.identities : filter === 'note' ? VAULT_COPY.notes : VAULT_COPY.more} <span aria-hidden="true">▾</span>
            </button>
            {menu === 'more' && (
              <div className="vt-menu" role="menu">
                <button type="button" role="menuitem" onClick={() => { setFilter('identity'); setMenu(null); }}>
                  {VAULT_COPY.identities} <span className="vt-count">{counts.identity}</span>
                </button>
                <button type="button" role="menuitem" onClick={() => { setFilter('note'); setMenu(null); }}>
                  {VAULT_COPY.notes} <span className="vt-count">{counts.note}</span>
                </button>
              </div>
            )}
          </span>
        </div>
        <span className="vt-menuwrap">
          <Btn primary aria-haspopup="menu" aria-expanded={menu === 'new'} disabled={!data || !data.secure} onClick={() => setMenu(menu === 'new' ? null : 'new')}>
            {VAULT_COPY.newItem} ▾
          </Btn>
          {menu === 'new' && (
            <div className="vt-menu is-right" role="menu">
              {([['login', VAULT_COPY.newLogin], ['card', VAULT_COPY.newCard], ['identity', VAULT_COPY.newIdentity], ['note', VAULT_COPY.newNote]] as [VaultKind, string][]).map(([kind, label]) => (
                <button key={kind} type="button" role="menuitem" onClick={() => { setMenu(null); setEditing({ kind }); }}>
                  <Glyph kind={kind} /> {label}
                </button>
              ))}
            </div>
          )}
        </span>
      </div>
      <input className="st-field vt-search" type="search" aria-label={VAULT_COPY.search} placeholder={VAULT_COPY.search} value={query} onChange={(e) => setQuery(e.target.value)} />
      {data === null && !error ? <p className="st-note">{t('Loading…')}</p> : null}
      {data && shown.length === 0 && <p className="st-note">{data.items.length === 0 ? VAULT_COPY.empty : VAULT_COPY.noMatch}</p>}
      {shown.length > 0 && (
        <ul className="vt-list">
          {shown.map((item) => (
            <li key={item.id}>
              <button type="button" className="vt-row" aria-label={t('Open {title}', { title: item.title })} onClick={() => setEditing({ item, kind: item.kind ?? 'login' })}>
                <VaultTile item={item} />
                <span className="vt-main">
                  <span className="vt-title">{item.title}</span>
                  <span className="vt-sub">{subLine(item)}</span>
                </span>
                <Chevron />
              </button>
            </li>
          ))}
        </ul>
      )}
      {data && <p className="st-note">{VAULT_COPY.privacy(data.label)}</p>}
    </section>
  );
}

// ---- the editor ---------------------------------------------------------------------------------------------------------

interface SecretBoxProps {
  label: string;
  part: VaultPart;
  item?: VaultItem;
  transport: VaultTransport;
  boxRef: React.RefObject<HTMLInputElement | HTMLTextAreaElement>;
  multiline?: boolean;
  inputMode?: 'numeric';
  onError: (message: string) => void;
}

/** A secret box: empty (the page never holds a saved secret), with Show and Copy when one is saved. */
function SecretBox({ label, part, item, transport, boxRef, multiline, inputMode, onError }: SecretBoxProps) {
  const saved = item?.secrets.includes(part) ?? false;
  const [value, setValue] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  // A shown secret hides itself after 30 seconds, and the moment the editor goes away.
  useEffect(() => {
    if (value === null) return undefined;
    const timer = window.setTimeout(() => setValue(null), SECRET_SHOWN_MS);
    return () => window.clearTimeout(timer);
  }, [value]);

  const show = () => {
    if (!item) return;
    transport.reveal(item.id, part).then(setValue, (e: unknown) => onError(plainError(e, VAULT_COPY.saveFailed)));
  };
  const copy = () => {
    if (!item) return;
    transport.copy(item.id, part).then(
      () => {
        setCopied(true);
        window.setTimeout(() => setCopied(false), 2000);
      },
      (e: unknown) => onError(plainError(e, VAULT_COPY.saveFailed)),
    );
  };
  const common = { name: `vault-${part}`, autoComplete: 'off', autoCapitalize: 'off', autoCorrect: 'off', spellCheck: false, placeholder: saved ? t('Saved. Type to replace it.') : '', 'aria-label': t(label) };
  return (
    <div className="vt-field">
      <FieldLabel>{label}</FieldLabel>
      <div className="vt-secret">
        {multiline ? (
          <textarea ref={boxRef as React.RefObject<HTMLTextAreaElement>} className="st-field vt-textarea" rows={4} {...common} />
        ) : (
          <input ref={boxRef as React.RefObject<HTMLInputElement>} className="st-field" type={part === 'password' || part === 'cvc' ? 'password' : 'text'} inputMode={inputMode} {...common} />
        )}
        {saved && (
          <>
            <Btn small onClick={value === null ? show : () => setValue(null)}>{value === null ? t('Show') : t('Hide')}</Btn>
            <Btn small onClick={copy}>{copied ? t('Copied') : t('Copy')}</Btn>
          </>
        )}
      </div>
      {value !== null && (
        <p className="vt-shown" role="status">
          <code>{value}</code> <span className="st-note">{t('Hides in 30 seconds.')}</span>
        </p>
      )}
    </div>
  );
}

function ago(at: number): string {
  return new Date(at).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

interface EditorProps {
  transport: VaultTransport;
  data: VaultList;
  item?: VaultItem;
  kind: VaultKind;
  confirm?: (options: ConfirmOptions) => Promise<boolean>;
  onClose: () => void;
}

function Editor({ transport, data, item, kind, confirm, onClose }: EditorProps) {
  const autoOn = data.autoSigninEnabled === true;
  const [f, setF] = useState({
    title: item?.title ?? '',
    site: item?.site?.replace(/^https:\/\//, '') ?? '',
    username: item?.username ?? '',
    autoSignIn: item?.autoSignIn ?? false,
    exp: item?.exp ?? '',
    holder: item?.holder ?? '',
    fullName: item?.fullName ?? '',
    email: item?.email ?? '',
    phone: item?.phone ?? '',
    address: item?.address ?? '',
  });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const secretBox = useRef<HTMLInputElement | HTMLTextAreaElement>(null);
  const cvcBox = useRef<HTMLInputElement | HTMLTextAreaElement>(null);
  const set = (key: keyof typeof f) => (e: { target: { value: string } }) => setF((cur) => ({ ...cur, [key]: e.target.value }));

  const uses = (data.uses ?? []).filter((u) => item && u.item === item.id).slice(-5).reverse();
  const approvals = (data.approvals ?? []).filter((a) => item && a.item === item.id);
  const botName = (id: string) => data.bots[id] ?? id;

  const save = async () => {
    if (busy) return;
    setError(null);
    // Read once, then the boxes are emptied before anything is awaited.
    const main = secretBox.current?.value ?? '';
    const cvc = cvcBox.current?.value ?? '';
    if (secretBox.current) secretBox.current.value = '';
    if (cvcBox.current) cvcBox.current.value = '';
    const input: VaultInput = { id: item?.id, kind, title: f.title };
    if (kind === 'login') Object.assign(input, { site: f.site, username: f.username, autoSignIn: f.autoSignIn, password: main });
    if (kind === 'card') Object.assign(input, { number: main, cvc, exp: f.exp, holder: f.holder });
    if (kind === 'identity') Object.assign(input, { fullName: f.fullName, email: f.email, phone: f.phone, address: f.address });
    if (kind === 'note') Object.assign(input, { note: main });
    setBusy(true);
    try {
      await transport.save(input);
      onClose();
    } catch (e) {
      setError(plainError(e, VAULT_COPY.saveFailed));
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!item) return;
    const ok = confirm
      ? await confirm({ title: t('Delete {title}?', { title: item.title }), body: t('It and its saved secrets are removed from this computer. Bots that used it lose access.'), confirmLabel: t('Delete') })
      : true;
    if (!ok) return;
    try {
      await transport.remove(item.id);
      onClose();
    } catch (e) {
      setError(plainError(e, VAULT_COPY.saveFailed));
    }
  };

  const text = (key: keyof typeof f, label: string, extra: { placeholder?: string; type?: string } = {}) => (
    <div className="vt-field">
      <FieldLabel>{label}</FieldLabel>
      <FieldInput value={String(f[key])} onChange={set(key)} aria-label={t(label)} autoComplete="off" spellCheck={false} {...extra} />
    </div>
  );

  return (
    <section className="vt vt-editor" aria-label={t('Vault')}>
      <div className="vt-bar">
        <Btn onClick={onClose}>{t('Back')}</Btn>
        <span className="vt-editor-kind">
          {item && <VaultTile item={item} />} {t(KIND_WORD[kind])}
        </span>
      </div>
      {error && <Note role="alert">{error}</Note>}
      {text('title', t('Name'))}
      {kind === 'login' && (
        <>
          {text('site', t('Website'), { placeholder: 'example.com' })}
          {text('username', t('User name or email'))}
          <SecretBox label={t('Password')} part="password" item={item} transport={transport} boxRef={secretBox} onError={setError} />
          <label className="vt-check">
            <input type="checkbox" checked={f.autoSignIn && autoOn} disabled={!autoOn} onChange={(e) => setF((cur) => ({ ...cur, autoSignIn: e.target.checked }))} />
            <span>
              {t('Let bots sign in here without asking')}
              <small className="st-note">{autoOn ? t('Off by default. When on, the app signs in by itself when a bot reaches this exact site, and tells you in the chat.') : t('Coming soon: needs the safer bot computer')}</small>
            </span>
          </label>
        </>
      )}
      {kind === 'card' && (
        <>
          <SecretBox label={t('Card number')} part="number" item={item} transport={transport} boxRef={secretBox} inputMode="numeric" onError={setError} />
          {item?.last4 && <p className="st-note">{`${item.brand ?? t('Card')} •••• ${item.last4}`}</p>}
          {text('exp', t('Expiry'), { placeholder: 'MM/YY' })}
          <SecretBox label={t('Security code')} part="cvc" item={item} transport={transport} boxRef={cvcBox} inputMode="numeric" onError={setError} />
          {text('holder', t('Name on the card'))}
          <p className="st-note">{data.paymentsEnabled ? t('A card is filled into a page only when you press Fill and pay on the bot\'s card. Every time.') : t('Paying with saved cards is coming soon.')}</p>
        </>
      )}
      {kind === 'identity' && (
        <>
          {text('fullName', t('Full name'))}
          {text('email', t('Email'))}
          {text('phone', t('Phone'))}
          {text('address', t('Address'))}
          <p className="st-note">{t('A bot asks first. You allow it once per bot, and can remove access below.')}</p>
        </>
      )}
      {kind === 'note' && <SecretBox label={t('Note')} part="note" item={item} transport={transport} boxRef={secretBox} multiline onError={setError} />}
      <div className="vt-actions">
        <Btn primary disabled={busy || f.title.trim() === ''} onClick={() => void save()}>{t('Save')}</Btn>
        {item && <Btn onClick={() => void remove()}>{t('Delete')}</Btn>}
      </div>
      {item && (
        <section className="vt-used" aria-label={t('Used by')}>
          <h3>{t('Used by')}</h3>
          {uses.length === 0 && approvals.length === 0 && <p className="st-note">{t('No bot has used this yet.')}</p>}
          {uses.map((u) => (
            <p key={`${u.bot}-${u.at}`} className="st-note">
              {t('{bot}: {what} on {when}', { bot: botName(u.bot), what: t(u.what), when: ago(u.at) })}
            </p>
          ))}
          {approvals.map((a) => (
            <p key={a.bot} className="vt-approval">
              <span>{t('{bot} may use this', { bot: botName(a.bot) })}</span>
              <Btn small aria-label={t('Remove access for {bot}', { bot: botName(a.bot) })} onClick={() => void transport.revoke(a.bot, item.id).then(onClose, (e: unknown) => setError(plainError(e, VAULT_COPY.saveFailed)))}>
                {t('Remove access')}
              </Btn>
            </p>
          ))}
        </section>
      )}
    </section>
  );
}
