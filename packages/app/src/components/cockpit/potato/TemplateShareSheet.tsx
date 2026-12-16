// "Share as a template": the review copy of one helper. The app has already removed what it knows is private (names, phone numbers,
// emails, ids, tokens, query strings). Lines that still look private are listed: edit, remove or mark "This is fine". Save stays
// off until every one is dealt with. The file is signed with this computer's seller key; a link and QR are optional.
import { save as saveDialog } from '@tauri-apps/plugin-dialog';
import { useEffect, useState } from 'react';
import QRCode from 'qrcode';
import { plainError } from '../../../lib/potato';
import { t } from '../../../lib/i18n';
import { TEMPLATE_COPY, type TemplatesTransport, type TplDraft } from '../../../lib/potato-templates';
import { useSheetKeys } from '../Sheet';
import { TemplateKeysSheet } from './TemplateKeysSheet';
import '../../../styles/cockpit-potato-templates.css';

export interface TemplateShareSheetProps {
  bot: { id: string; name: string };
  templates: TemplatesTransport;
  /** The Labs switch Template keys is on: Free / Locked is offered. */
  locks?: boolean;
  onClose: () => void;
}

export function TemplateShareSheet({ bot, templates, locks = false, onClose }: TemplateShareSheetProps) {
  const box = useSheetKeys(onClose);
  const [seller, setSeller] = useState('');
  const [draft, setDraft] = useState<TplDraft | null>(null);
  const [fine, setFine] = useState<string[]>([]);
  const [read, setRead] = useState<string[]>([]);
  const [host, setHost] = useState('');
  const [saved, setSaved] = useState<{ path?: string; shareText: string; ref?: string | null } | null>(null);
  const [locked, setLocked] = useState(false);
  const [ready, setReady] = useState(false);
  const [keys, setKeys] = useState(false);
  const [qr, setQr] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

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

  useEffect(() => {
    if (!locks) return undefined;
    let alive = true;
    templates.locksReady().then((r) => alive && setReady(r), () => alive && setReady(false));
    return () => { alive = false; };
  }, [locks, templates]);

  useEffect(() => {
    if (!saved?.shareText.includes('#potato-sha256=')) return;
    let alive = true;
    QRCode.toDataURL(saved.shareText, { width: 192, margin: 1 }).then((src: string) => alive && setQr(src), () => alive && setQr(null));
    return () => { alive = false; };
  }, [saved]);

  const left = (draft?.suspects ?? []).filter((s) => !fine.includes(s.key));
  const paths = Object.keys(draft?.files ?? {});
  const blocked = left.length > 0 || (draft?.problems.length ?? 0) > 0 || paths.some((p) => !read.includes(p));
  const counts = draft?.counts;

  return (
    <div className="ck-potato-starters-overlay" role="presentation">
      <section ref={box} className="ck-potato-starters ck-tpl-sheet" role="dialog" aria-modal="true" aria-label={t(TEMPLATE_COPY.shareTitle)}>
        <header className="ck-potato-starters-head">
          <h2 className="ck-potato-starters-title">{t(TEMPLATE_COPY.shareTitle)}</h2>
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onClose}>{t('Close')}</button>
        </header>
        {error && <p role="alert" className="ck-potato-starters-error">{error}</p>}
        {!draft ? (
          <>
            <p className="ck-sub">{t('Makes a copy of {name} that you can look through before anything is saved. Keys, tokens, chats and people\'s names are never in it.', { name: bot.name })}</p>
            <label className="ck-tpl-row">
              <span className="ck-sub">{t('Seller name shown to others')}</span>
              <input className="ck-input" value={seller} maxLength={40} onChange={(e) => setSeller(e.target.value)} aria-label={t('Seller name')} />
            </label>
            <button type="button" className="ck-btn ck-btn--secondary" disabled={busy || !seller.trim()} onClick={() => void run(async () => setDraft(await templates.exportDraft(bot.id, seller)))}>{t('Make the review copy')}</button>
          </>
        ) : (
          <>
            <p className="ck-sub" data-testid="what-goes-in">{t('What goes in: {w} workflows, {n} notebooks, {s} sample files.', { w: counts?.workflows ?? 0, n: counts?.notebooks ?? 0, s: counts?.samples ?? 0 })}</p>
            {draft.problems.map((p) => <p key={p} role="alert" className="ck-potato-starters-error">{p}</p>)}
            {draft.suspects.length > 0 && <p className="ck-sub">{t('These lines may still hold something private:')}</p>}
            {draft.suspects.map((s) => (
              <div key={s.key} className="ck-tpl-suspect" data-fine={fine.includes(s.key)}>
                <span className="ck-sub">{s.path}:{s.line} · {s.why}</span>
                <code>{s.text}</code>
                <span className="ck-tpl-row">
                  <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => void run(async () => {
                    // Remove: the line is cut out of the review copy; the app re-reads the file afterwards.
                    const text = (draft.files[s.path] ?? '').split('\n').filter((l) => l !== s.text).join('\n');
                    setDraft({ ...(await templates.exportEdit(draft.id, s.path, text)) });
                    setRead((r) => r.filter((p) => p !== s.path));
                  })}>{t('Remove')}</button>
                  <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" aria-pressed={fine.includes(s.key)} onClick={() => setFine((f) => (f.includes(s.key) ? f.filter((k) => k !== s.key) : [...f, s.key]))}>{t('This is fine')}</button>
                </span>
              </div>
            ))}
            <p className="ck-sub">{t('Read every file below in full. Anything you leave in is published and signed with your name.')}</p>
            {paths.map((p) => (
              <details key={p} className="ck-tpl-file" data-file={p}>
                <summary>{p}</summary>
                <pre className="ck-tpl-diff">{draft.files[p]}</pre>
                <label className="ck-tpl-row">
                  <input type="checkbox" checked={read.includes(p)} onChange={(e) => setRead((r) => (e.target.checked ? [...r, p] : r.filter((x) => x !== p)))} />
                  <span>{t('I read this file')}</span>
                </label>
              </details>
            ))}
            {locks && (
              <fieldset className="ck-tpl-choice" disabled={busy}>
                <legend className="ck-sub">{t('Who can open it?')}</legend>
                <label className="ck-tpl-row"><input type="radio" name="tpl-lock" checked={!locked} onChange={() => setLocked(false)} /><span>{t('Free: anyone with the file')}</span></label>
                <label className="ck-tpl-row"><input type="radio" name="tpl-lock" checked={locked} disabled={!ready} onChange={() => setLocked(true)} /><span>{t('Locked: needs a key from you')}</span></label>
                {!ready && <p className="ck-sub">{t('Locking needs a key server. Not set up yet.')}</p>}
                <p className="ck-sub">{t('A lock is a deterrent, not copy protection. The buyer\'s computer has to open the template to run it, so someone with a valid key can still read every step and retype it. What a key does: the file and a used key are useless on another computer, and you can turn a key off. What it really gives your buyers: updates, fixes and your name.')}</p>
              </fieldset>
            )}
            <label className="ck-tpl-row">
              <span className="ck-sub">{t('Link where you will host the file (optional, https)')}</span>
              <input className="ck-input" value={host} onChange={(e) => setHost(e.target.value)} aria-label={t('Hosted link')} />
            </label>
            <div className="ck-tpl-row">
              <button type="button" className="ck-btn ck-btn--primary" disabled={busy || blocked} onClick={() => void run(async () => {
                const picked = await saveDialog({ defaultPath: `${draft.id}.potato-template.txt`, filters: [{ name: t('Potato template'), extensions: ['txt'] }] });
                if (typeof picked !== 'string') return;
                const done = await templates.exportPack(draft.id, fine, read, host.trim() || null, picked, locked);
                setSaved({ path: done.path, shareText: done.shareText, ref: done.ref });
                if (done.locked) setKeys(true);
              })}>{locked ? t('Lock and save file') : t('Save file')}</button>
            </div>
            {saved && (
              <div role="status">
                <p>{t('Saved to {path}', { path: saved.path ?? '' })}</p>
                <label className="ck-tpl-row"><span className="ck-sub">{t('Copy link')}</span><input className="ck-input" readOnly value={saved.shareText} aria-label={t('Copy link')} onFocus={(e) => e.currentTarget.select()} /></label>
                {qr && <img className="ck-tpl-qr" src={qr} alt={t('QR code of the link')} />}
                {saved.ref && <button type="button" className="ck-btn ck-btn--secondary" onClick={() => setKeys(true)}>{t('Keys')}</button>}
              </div>
            )}
          </>
        )}
        {keys && <TemplateKeysSheet bot={bot} templates={templates} templateRef={saved?.ref ?? undefined} onClose={() => setKeys(false)} />}
      </section>
    </div>
  );
}
