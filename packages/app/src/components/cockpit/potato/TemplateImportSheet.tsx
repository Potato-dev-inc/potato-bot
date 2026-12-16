// "From a template": open a helper template (a file, a link or a code), see everything it would set up, optionally ask a helper to
// fit it to you (a list of changes the app worked out, each new ability needs your yes), then Install into a NEW paused helper.
// The seller's words are shown apart and never used to label what the app shows. Nothing is made before "Install".
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { useEffect, useRef, useState } from 'react';
import { plainError } from '../../../lib/potato';
import { t } from '../../../lib/i18n';
import { changeKey, flagWords, isLocked, isRebound, knownAppName, TEMPLATE_COPY, type TemplatesTransport, type TplChanges, type TplOpened, type TplOpenedLocked, type TplPreview } from '../../../lib/potato-templates';
import type { StarterTransports } from '../../../lib/potato-starters';
import { lineDiff } from '../../chat/chatDiff';
import { useSheetKeys } from '../Sheet';
import '../../../styles/cockpit-potato-templates.css';

export interface TemplateImportSheetProps {
  templates: TemplatesTransport;
  transports: Pick<StarterTransports, 'companions' | 'potato'>;
  /** An existing helper that can think: "Fit it to me" runs there. Absent: that button is not drawn. */
  thinkerBotId?: string;
  onMade: (botId: string) => void;
  onClose: () => void;
}

/** What a key looks like, as a hint in the field (not a sentence, so it is not translated). */
const KEY_SHAPE = ['POTATO', 'XXXX', 'XXXX', 'XXXX'].join('-');
const SELLER_NOTE = 'Seller name is not checked by Potato';

function PreviewView({ p }: { p: TplPreview }) {
  return (
    <div className="ck-tpl-preview" data-testid="template-preview">
      <h3 className="ck-tpl-name">{p.name}</h3>
      <p className="ck-sub">{t('By {seller} (key {key}). {note}.', { seller: p.seller, key: p.seller_key.slice(0, 10), note: t(p.seller_note) })}</p>
      <p className="ck-sub">
        {t('{w} workflows, {s} steps, {n} sites, {m} sends (each waits for your tap), {x} watches, {b} notebooks', { w: p.counts.workflows, s: p.counts.steps, n: p.counts.sites, m: p.counts.sends, x: p.counts.watches, b: p.counts.notebooks })}
      </p>
      <p className="ck-sub">{t(p.money)}</p>
      {p.watches.map((w) => (
        <p key={w.app} className="ck-tpl-line" data-testid="template-watch">
          <span className="ck-tpl-chip">{flagWords(w.flag)}</span>{' '}
          {t('Reads the notifications of the app {app} ({package}), at most {n} a day.', { app: knownAppName(w.package) ?? t('an app Potato does not know'), package: w.package, n: w.per_day })}{' '}
          <span className="ck-sub">{t('The seller calls it "{name}".', { name: w.app })}</span>
        </p>
      ))}
      {p.workflows.map((w) => (
        <div key={w.folder} className="ck-tpl-wf">
          <strong>{w.name}</strong>
          {w.starts.length > 0 && <p className="ck-sub">{t('Starts by itself on: {starts}', { starts: w.starts.join('; ') })}</p>}
          {w.sites.length > 0 && <p className="ck-sub">{t('Sites: {sites}', { sites: w.sites.join(', ') })}</p>}
          {w.calls.length > 0 && <p className="ck-sub">{t('Starts these other workflows: {calls}', { calls: w.calls.join(', ') })}</p>}
          {w.limits.length > 0 && <p className="ck-sub">{t('Limits: {limits}', { limits: w.limits.join('; ') })}</p>}
          {w.samples > 0 && <p className="ck-sub">{t('{n} practice sample(s)', { n: w.samples })}</p>}
          <ol className="ck-tpl-steps">
            {w.steps.map((s) => (
              <li key={s.name}>
                {s.text} {s.flags.map((f) => <span key={f} className="ck-tpl-chip">{flagWords(f)}</span>)}
                {s.arrows.length > 0 && <span className="ck-sub"> {t('Then: {arrows}', { arrows: s.arrows.join('; ') })}</span>}
              </li>
            ))}
          </ol>
        </div>
      ))}
      <div className="ck-tpl-says" aria-label={t(TEMPLATE_COPY.sellerNote)}>
        <span className="ck-sub">{t(TEMPLATE_COPY.sellerNote)}</span>
        {p.seller_says && <p>{p.seller_says}</p>}
        <pre>{p.instructions}</pre>
        {p.rules.length > 0 && <ul>{p.rules.map((r) => <li key={r}>{r}</li>)}</ul>}
        {p.watches.filter((w) => w.orders).map((w) => <pre key={w.app}>{w.orders}</pre>)}
      </div>
    </div>
  );
}

export function TemplateImportSheet({ templates, transports, thinkerBotId, onMade, onClose }: TemplateImportSheetProps) {
  const box = useSheetKeys(onClose);
  const [opened, setOpened] = useState<TplOpened | null>(null);
  // A locked pack shows its open header and a key field; the preview comes only after the key worked.
  const [locked, setLocked] = useState<TplOpenedLocked | null>(null);
  const [code, setCode] = useState('');
  const [rebound, setRebound] = useState(false);
  const [link, setLink] = useState('');
  const [wish, setWish] = useState('');
  const [fit, setFit] = useState<TplChanges | null>(null);
  const [fitting, setFitting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [yes, setYes] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState<string | null>(null);
  const poll = useRef<ReturnType<typeof setInterval> | null>(null);
  useEffect(() => () => { if (poll.current) clearInterval(poll.current); }, []);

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

  const accept = (o: TplOpened | TplOpenedLocked) => {
    setFit(null);
    setCode('');
    if (isLocked(o)) {
      setOpened(null);
      setLocked(o);
    } else {
      setLocked(null);
      setOpened(o);
    }
  };
  const openThat = (input: { path?: string; link?: string }) => run(async () => accept(await templates.open(input)));
  const pickFile = () => run(async () => {
    const picked = await openDialog({ multiple: false, filters: [{ name: t('Potato template'), extensions: ['txt'] }] });
    if (typeof picked === 'string') accept(await templates.open({ path: picked, link: link.trim() || undefined }));
  });
  const unlock = () => run(async () => {
    if (!locked) return;
    const o = await templates.unlock(locked.incoming, code.trim());
    setCode('');
    setLocked(null);
    if (isRebound(o)) setRebound(true);
    else setOpened(o);
  });

  const startFit = () => run(async () => {
    if (!opened || !thinkerBotId) return;
    await templates.adapt(opened.incoming, thinkerBotId, wish);
    setFitting(true);
    const look = async () => {
      const c = await templates.changes(opened.incoming);
      if (c.status.startsWith('running')) return;
      if (poll.current) clearInterval(poll.current);
      setFitting(false);
      setYes([]);
      setFit(c);
    };
    poll.current = setInterval(() => void look().catch(() => undefined), 2000);
    void look().catch(() => undefined);
  });

  const useAdapted = !!fit && fit.changes.length > 0 && !fit.refused;
  const shown = useAdapted ? fit!.preview : opened?.preview;
  const seen = useAdapted ? fit!.hash : opened?.hash;
  // Each change that adds an ability needs its own tick before Install.
  const needing = useAdapted ? fit!.changes.filter((c) => c.needs_yes) : [];
  const allYes = needing.every((c) => yes.includes(changeKey(c)));

  const install = () => run(async () => {
    if (!opened || !shown || !seen) return;
    // A NEW helper is made first and removed again if the install fails, so a refused template leaves nothing behind.
    const agents = await transports.companions.agents();
    const agentType = agents.find((a) => a.ok)?.id;
    if (!agentType) throw new Error('No agent is ready yet. Set one up first.');
    const view = await transports.companions.create({ name: shown.name, avatar: 'mochi', persona: 'plain', agentType, folder: '', autoStart: false, memoryReview: true, napAt: { h: 4, m: 0 }, checkins: [] });
    try {
      await transports.potato.addBot(view.id);
      await templates.install(opened.incoming, useAdapted, seen, yes, view.id);
    } catch (e) {
      await transports.companions.delete?.(view.id).catch(() => undefined);
      throw e;
    }
    setDone(view.id);
  });

  return (
    <div className="ck-potato-starters-overlay" role="presentation">
      <section ref={box} className="ck-potato-starters ck-tpl-sheet" role="dialog" aria-modal="true" aria-label={t(TEMPLATE_COPY.importTitle)}>
        <header className="ck-potato-starters-head">
          <h2 className="ck-potato-starters-title">{t(TEMPLATE_COPY.importTitle)}</h2>
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onClose}>{t('Close')}</button>
        </header>
        {error && <p role="alert" className="ck-potato-starters-error">{error}</p>}
        {done ? (
          <>
            <p role="status">{t('Helper made, paused. Do a practice run before switching on.')}</p>
            <p className="ck-sub">{t('It is not running. Start it yourself when you have read what it was told. Its instructions are marked as coming from the seller.')}</p>
            <button type="button" className="ck-btn ck-btn--secondary" onClick={() => onMade(done)}>{t('Open it')}</button>
          </>
        ) : rebound ? (
          <p role="status" className="ck-sub" data-testid="template-rebound">{t('Key accepted. The helper runs again.')}</p>
        ) : locked ? (
          <div className="ck-tpl-preview" data-testid="template-locked">
            <h3 className="ck-tpl-name">{locked.head.name} <span className="ck-tpl-chip">{t('Locked')}</span></h3>
            <p className="ck-sub">{t('By {seller} (key {key}). {note}.', { seller: locked.head.seller, key: locked.fingerprint, note: t(SELLER_NOTE) })}</p>
            {locked.head.about && (
              <div className="ck-tpl-says" aria-label={t(TEMPLATE_COPY.sellerNote)}>
                <span className="ck-sub">{t(TEMPLATE_COPY.sellerNote)}</span>
                <p>{locked.head.about}</p>
              </div>
            )}
            <p className="ck-sub">{t('The steps are hidden until you enter the key from the seller. You will see every step before anything is installed.')}</p>
            {locked.ready ? (
              <label className="ck-tpl-row">
                <input className="ck-input" value={code} maxLength={40} autoComplete="off" spellCheck={false} placeholder={KEY_SHAPE} aria-label={t('Key from the seller')} onChange={(e) => setCode(e.target.value)} />
                <button type="button" className="ck-btn ck-btn--primary" disabled={busy || !code.trim()} onClick={() => void unlock()}>{t('Unlock')}</button>
              </label>
            ) : (
              <p className="ck-sub">{t('Locking needs a key server. Not set up yet.')}</p>
            )}
          </div>
        ) : !opened ? (
          <>
            <p className="ck-sub">{t('A template is a file from someone else. It is only read until you press Install. Nothing in it can run by itself.')}</p>
            <div className="ck-tpl-row">
              <button type="button" className="ck-btn ck-btn--secondary" disabled={busy} onClick={() => void pickFile()}>{t('Open a file')}</button>
            </div>
            <label className="ck-tpl-row">
              <span className="ck-sub">{t('Or paste a link or a code')}</span>
              <input className="ck-input" value={link} onChange={(e) => setLink(e.target.value)} aria-label={t('Template link or code')} />
              <button type="button" className="ck-btn ck-btn--secondary" disabled={busy || !link.trim()} onClick={() => void openThat({ link: link.trim() })}>{t('Open')}</button>
            </label>
          </>
        ) : (
          <>
            {shown && <PreviewView p={shown} />}
            {thinkerBotId && !fit && (
              <div className="ck-tpl-row">
                <input className="ck-input" value={wish} maxLength={500} placeholder={t('For example: I sell on another site')} aria-label={t('How should it be fitted to you?')} onChange={(e) => setWish(e.target.value)} />
                <button type="button" className="ck-btn ck-btn--secondary" disabled={busy || fitting || !wish.trim()} onClick={() => void startFit()}>{fitting ? t('Fitting…') : t('Fit it to me')}</button>
              </div>
            )}
            {fit && (
              <div className="ck-tpl-changes" role="group" aria-label={t('What changed')}>
                {(fit.status === 'failed' || fit.status === 'ended') && fit.changes.length === 0 ? <p className="ck-sub">{t('The helper did not finish. Nothing was changed.')}</p> : null}
                {fit.refused ? <p role="alert" className="ck-potato-starters-error">{t('Refused: {why}', { why: fit.refused })}</p> : null}
                {fit.changes.length === 0 && !fit.refused ? <p className="ck-sub">{t('No changes.')}</p> : null}
                {fit.changes.map((c) => (
                  <div key={`${c.file}:${c.what}`} className="ck-tpl-change" data-needs-yes={c.needs_yes}>
                    <strong>{c.what}</strong> {c.needs_yes && <span className="ck-tpl-chip">{t('Needs your yes')}</span>}
                    {c.needs_yes && (
                      <label className="ck-tpl-row">
                        <input type="checkbox" checked={yes.includes(changeKey(c))} onChange={(e) => setYes((y) => (e.target.checked ? [...y, changeKey(c)] : y.filter((k) => k !== changeKey(c))))} />
                        <span>{t('Yes, allow this')}</span>
                      </label>
                    )}
                    <pre className="ck-tpl-diff">{lineDiff(c.before, c.after).map((l) => `${l.op === 'add' ? '+' : l.op === 'del' ? '-' : ' '} ${l.text}`).join('\n')}</pre>
                  </div>
                ))}
                <div className="ck-tpl-row">
                  <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => void run(async () => { await templates.keepOriginal(opened.incoming); setFit(null); })}>{t('Keep original')}</button>
                </div>
              </div>
            )}
            <div className="ck-tpl-row">
              <button type="button" className="ck-btn ck-btn--primary" disabled={busy || !!fit?.refused || !allYes} onClick={() => void install()}>
                {useAdapted ? t('Approve and install') : t('Install')}
              </button>
            </div>
          </>
        )}
      </section>
    </div>
  );
}
