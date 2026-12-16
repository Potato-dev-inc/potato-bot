// "What I know about you": the facts the bot saved (each with its date and source) and the sites you confirmed.
// Both only hints, never proof; each can be removed. Session `life-pc`.
import { useCallback, useEffect, useState } from 'react';
import { t } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import type { LifeAppSite, LifeFact } from '../../../lib/potato-life';
import { isSwitchedOff, sourceText, type LifeTransport } from '../../../lib/potato-life-screen';

const day = (ms: number) => new Date(ms).toISOString().slice(0, 10);

export function LifeKnown({ bot, transport, active }: { bot: string; transport: LifeTransport; active: boolean }) {
  const [state, setState] = useState<'loading' | 'ready' | 'error' | 'off'>('loading');
  const [facts, setFacts] = useState<LifeFact[]>([]);
  const [sites, setSites] = useState<LifeAppSite[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(() => {
    setState('loading');
    Promise.all([transport.facts(bot), transport.sites(bot)]).then(
      ([f, s]) => { setFacts(f); setSites(s); setState('ready'); },
      (e: unknown) => { setState(isSwitchedOff(e) ? 'off' : 'error'); },
    );
  }, [bot, transport]);
  useEffect(() => { if (active) load(); }, [active, load]);

  const drop = (call: () => Promise<void>, then: () => void) => {
    setError(null);
    call().then(() => { then(); setNote(t("Removed. I won't use it any more.")); }, (e: unknown) => setError(plainError(e, t("Couldn't remove that."))));
  };

  return (
    <div className="ck-life-view">
      <span className="ck-potato-routines-title">{t('What I know about you')}</span>
      <p className="ck-sub">{t('These are only hints to help me. They are never proof of anything.')}</p>
      {state === 'loading' ? <p className="ck-loading ck-sub">{t('Getting what I know…')}</p> : null}
      {state === 'off' ? <p className="ck-sub" role="status">{t('Remembering is switched off. Nothing new is saved.')}</p> : null}
      {state === 'error' ? (
        <div>
          <p role="alert" className="ck-potato-routine-error">{t("Couldn't load this list.")}</p>
          <button type="button" className="ck-potato-routine-btn" onClick={load}>{t('Try again')}</button>
        </div>
      ) : null}
      {error ? <p role="alert" className="ck-potato-routine-error">{error}</p> : null}
      {note ? <p role="status" className="ck-potato-routines-notice">{note}</p> : null}
      {state === 'ready' ? (
        <>
          <section className="ck-life-section" aria-label={t('Facts')}>
            <span className="ck-potato-routines-title">{t('Facts')}</span>
            {facts.length === 0 ? <p className="ck-sub">{t("I haven't saved anything about you yet.")}</p> : null}
            <ul className="ck-potato-routines-list">
              {facts.map((f) => (
                <li key={f.id} className="ck-potato-routine">
                  <div className="ck-potato-routine-main">
                    <span className="ck-potato-routine-name">{f.text}</span>
                    <span className="ck-potato-routine-line">{t('Kind: {kind}', { kind: t(f.kind) })} · {t('Saved {date}', { date: day(f.savedAt) })}</span>
                    <span className="ck-potato-routine-line">{t('From {source}', { source: sourceText(f.source) })}</span>
                  </div>
                  <div className="ck-potato-routine-actions">
                    <button type="button" className="ck-potato-routine-btn" aria-label={`${t('Remove')} ${f.text}`} onClick={() => drop(() => transport.removeFact(bot, f.id), () => setFacts((l) => l.filter((x) => x.id !== f.id)))}>{t('Remove')}</button>
                  </div>
                </li>
              ))}
            </ul>
          </section>
          <section className="ck-life-section" aria-label={t('Confirmed sites')}>
            <span className="ck-potato-routines-title">{t('Confirmed sites')}</span>
            <p className="ck-sub">{t('You said these addresses are the real ones.')}</p>
            {sites.length === 0 ? <p className="ck-sub">{t('No confirmed sites yet.')}</p> : null}
            <ul className="ck-potato-routines-list">
              {sites.map((s) => (
                <li key={s.app} className="ck-potato-routine">
                  <div className="ck-potato-routine-main">
                    <span className="ck-potato-routine-name">{s.label || s.app}</span>
                    <span className="ck-potato-routine-line ck-life-url">{s.site}</span>
                    <span className="ck-potato-routine-line">{t('Confirmed {date}', { date: day(s.confirmedAt) })}</span>
                  </div>
                  <div className="ck-potato-routine-actions">
                    <button type="button" className="ck-potato-routine-btn" aria-label={`${t('Remove')} ${s.label || s.app}`} onClick={() => drop(() => transport.removeSite(bot, s.app), () => setSites((l) => l.filter((x) => x.app !== s.app)))}>{t('Remove')}</button>
                  </div>
                </li>
              ))}
            </ul>
          </section>
        </>
      ) : null}
    </div>
  );
}
