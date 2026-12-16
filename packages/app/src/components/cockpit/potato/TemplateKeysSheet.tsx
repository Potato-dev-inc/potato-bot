// "Keys" of a locked template, for the seller: how many keys are in use, unused and turned off, and for each one a random label of the
// PC that holds it ("PC-4F2A", never the PC's name), when it was last checked and how often it was tried on another PC. New key shows
// the code once. Revoke asks first. The seller sees no chats, notes or shop data of any buyer.
import { useCallback, useEffect, useState } from 'react';
import { plainError } from '../../../lib/potato';
import { t } from '../../../lib/i18n';
import { checkedWords, type TemplatesTransport, type TplKeyRow } from '../../../lib/potato-templates';
import { useSheetKeys } from '../Sheet';
import '../../../styles/cockpit-potato-templates.css';

export interface TemplateKeysSheetProps {
  bot: { id: string; name: string };
  templates: TemplatesTransport;
  /** The template to show keys of (just locked); absent: the first one published from this helper. */
  templateRef?: string;
  onClose: () => void;
}

const STATE_WORDS: Record<TplKeyRow['state'], string> = { unused: 'Unused', 'in use': 'In use', revoked: 'Turned off' };

export function TemplateKeysSheet({ bot, templates, templateRef, onClose }: TemplateKeysSheetProps) {
  const box = useSheetKeys(onClose);
  const [ref, setRef] = useState<string | null>(templateRef ?? null);
  const [rows, setRows] = useState<TplKeyRow[] | null>(null);
  const [now, setNow] = useState(0);
  const [label, setLabel] = useState('');
  const [fresh, setFresh] = useState<{ label: string; code: string } | null>(null);
  const [confirm, setConfirm] = useState<{ id: string; reset: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const run = async (what: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await what();
    } catch (e) {
      setError(plainError(e, t('That did not work. Try again.')));
    } finally {
      setBusy(false);
    }
  };

  const load = useCallback(async (r: string) => {
    const k = await templates.keys(r);
    setRows(k.keys);
    setNow(k.now);
  }, [templates]);

  useEffect(() => {
    let alive = true;
    (async () => {
      try {
        const r = ref ?? (await templates.published(bot.id))[0]?.ref ?? null;
        if (!alive) return;
        if (!r) {
          setRows([]);
          return;
        }
        setRef(r);
        await load(r);
      } catch (e) {
        if (alive) setError(plainError(e, t('That did not work. Try again.')));
      }
    })();
    return () => { alive = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bot.id, templates]);

  const count = (s: TplKeyRow['state']) => (rows ?? []).filter((r) => r.state === s).length;

  return (
    <div className="ck-potato-starters-overlay" role="presentation">
      <section ref={box} className="ck-potato-starters ck-tpl-sheet" role="dialog" aria-modal="true" aria-label={t('Keys of {name}', { name: bot.name })}>
        <header className="ck-potato-starters-head">
          <h2 className="ck-potato-starters-title">{t('Keys of {name}', { name: bot.name })}</h2>
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onClose}>{t('Close')}</button>
        </header>
        {error && <p role="alert" className="ck-potato-starters-error">{error}</p>}
        {rows && ref ? (
          <>
            <p className="ck-sub" data-testid="key-counts">{t('{a} in use, {b} unused, {c} turned off', { a: count('in use'), b: count('unused'), c: count('revoked') })}</p>
            <p className="ck-sub">{t('You see no chats, notes or shop data of the people who use your keys.')}</p>
            {rows.map((r) => (
              <div key={r.keyId} className="ck-tpl-key" data-state={r.state}>
                <span className="ck-tpl-key-main">
                  <strong>{r.label}</strong> <span className="ck-tpl-chip">{t(STATE_WORDS[r.state])}</span>
                  {r.pc && <span className="ck-sub"> {r.pc}</span>}
                </span>
                <span className="ck-sub">{checkedWords(r.lastCheck, now)}{r.otherTries > 0 ? ` · ${t('tried on another PC: {n}', { n: String(r.otherTries) })}` : ''}</span>
                {confirm?.id === r.keyId ? (
                  <span className="ck-tpl-row" role="group" aria-label={confirm.reset ? t('Turn off the key to use on a new PC?') : t('Turn off {label}?', { label: r.label })}>
                    <span className="ck-sub">{confirm.reset ? t('The person must enter the key again on the new PC. Until then the old one stops at its next check.') : t('They stop at the next check, or within 7 days offline. They keep their own notes.')}</span>
                    <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" disabled={busy} onClick={() => void run(async () => { await (confirm.reset ? templates.keyReset(ref, r.keyId) : templates.keyRevoke(ref, r.keyId)); setConfirm(null); await load(ref); })}>{confirm.reset ? t('Yes, reset it') : t('Yes, turn it off')}</button>
                    <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={() => setConfirm(null)}>{t('Cancel')}</button>
                  </span>
                ) : (
                  <span className="ck-tpl-row">
                    {r.state !== 'revoked' && <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => setConfirm({ id: r.keyId, reset: false })}>{t('Revoke')}</button>}
                    {r.state === 'in use' && <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => setConfirm({ id: r.keyId, reset: true })}>{t('Reset for a new PC')}</button>}
                  </span>
                )}
              </div>
            ))}
            {fresh && (
              <div role="status" className="ck-tpl-says">
                <span className="ck-sub">{t('The key for {label}. It is shown only now. Copy it and send it to them.', { label: fresh.label })}</span>
                <code className="ck-tpl-code">{fresh.code}</code>
                <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => { void navigator.clipboard?.writeText(fresh.code).then(() => setCopied(true), () => setCopied(false)); }}>{copied ? t('Copied') : t('Copy')}</button>
              </div>
            )}
            <label className="ck-tpl-row">
              <input className="ck-input" value={label} maxLength={40} placeholder={t('Who is it for? (only you see this)')} aria-label={t('Name of the new key')} onChange={(e) => setLabel(e.target.value)} />
              <button type="button" className="ck-btn ck-btn--primary" disabled={busy || !label.trim()} onClick={() => void run(async () => {
                const made = await templates.keyNew(ref, label.trim());
                setFresh({ label: label.trim(), code: made.code });
                setCopied(false);
                setLabel('');
                await load(ref);
              })}>{t('New key')}</button>
            </label>
          </>
        ) : rows ? (
          <p className="ck-sub">{t('Nothing locked has been shared from this helper yet.')}</p>
        ) : (
          <p className="ck-sub">{t('Loading…')}</p>
        )}
      </section>
    </div>
  );
}
