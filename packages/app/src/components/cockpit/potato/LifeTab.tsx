// The "Notes" tab of the bot panel: the bot's notebooks (one per big part of the owner's life), and "What I know about
// you". Nothing shows until the Labs switch `potato_life_enabled` is on. Session `life-pc`.
import { useCallback, useEffect, useState, type FormEvent } from 'react';
import { t } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import type { LifeSummary } from '../../../lib/potato-life';
import { isSwitchedOff, onLifeChanged, tauriLifeTransport, type LifeTransport } from '../../../lib/potato-life-screen';
import { loadSettings } from '../../../lib/settings';
import { subscribeSettingsRefresh } from '../../../lib/settings-sync';
import '../../../styles/cockpit-potato-routines.css';
import '../../../styles/cockpit-potato-life.css';
import { LifeKnown } from './LifeKnown';
import { LifeNotebookView } from './LifeNotebook';
import { UndoToast } from './UndoToast';

export const LIFE_TAB_READY = true;

export const LIFE_TAB = { id: 'life' as const, label: 'Notes' };

/** True while a Labs switch is on (read from the settings, again on every change). */
export function useLabsFlag(key: 'potato_life_enabled' | 'potato_watch_enabled' | 'potato_workflows_enabled' | 'potato_templates_enabled' | 'potato_template_locks_enabled' | 'potato_duet_enabled', ready = true): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    if (!ready) return undefined;
    let live = true;
    const read = () => {
      loadSettings().then(
        (settings) => live && setOn((settings as Record<string, unknown>)[key] === true),
        () => live && setOn(false),
      );
    };
    read();
    const unsubscribe = subscribeSettingsRefresh(read);
    return () => {
      live = false;
      unsubscribe();
    };
  }, [key, ready]);
  return on;
}

/** True when the tab may show: built, and the Labs switch is on. */
export const useLifeTabOn = (): boolean => useLabsFlag('potato_life_enabled', LIFE_TAB_READY);

type Load = { s: 'loading' } | { s: 'error'; text: string } | { s: 'off' } | { s: 'ready'; rows: LifeSummary[] };

export function LifeTab({ bot, active, transport = tauriLifeTransport }: { bot: { id: string; name: string }; active: boolean; transport?: LifeTransport }) {
  const [view, setView] = useState<'notebooks' | 'know'>('notebooks');
  const [open, setOpen] = useState<string | null>(null);
  const [load, setLoad] = useState<Load>({ s: 'loading' });
  const [making, setMaking] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [archivedId, setArchivedId] = useState<string | null>(null);

  const reload = useCallback((quiet?: boolean) => {
    if (quiet !== true) setLoad({ s: 'loading' });
    transport.list(bot.id).then(
      (rows) => setLoad({ s: 'ready', rows }),
      (e: unknown) => setLoad(isSwitchedOff(e) ? { s: 'off' } : { s: 'error', text: plainError(e, t("Couldn't open your notes.")) }),
    );
  }, [bot.id, transport]);
  useEffect(() => {
    setOpen(null);
    setMaking(false);
    if (!active) return;
    reload();
    return onLifeChanged(transport, bot.id, () => reload(true));
  }, [active, reload, transport, bot.id]);

  const create = (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    const title = (new FormData(e.currentTarget).get('title') as string).trim();
    if (!title) return;
    setError(null);
    transport.create(bot.id, title).then(
      (nb) => { setMaking(false); setOpen(nb.id); },
      (err: unknown) => setError(plainError(err, t("Couldn't make that page."))),
    );
  };

  const rows = load.s === 'ready' ? load.rows : [];
  const live = rows.filter((r) => r.status === 'active');
  const archived = rows.filter((r) => r.status === 'archived');
  const row = (r: LifeSummary) => (
    <li key={r.id} className="ck-potato-routine">
      <button type="button" className="ck-life-rowbtn" onClick={() => setOpen(r.id)}>
        <span className="ck-potato-routine-name">{r.title}</span>
        {r.summary ? <span className="ck-potato-routine-when">{r.summary}</span> : null}
        <span className="ck-potato-routine-line">
          {r.openTodos > 0 ? (r.nextDue ? t('{n} to do · next due {date}', { n: r.openTodos, date: r.nextDue }) : t('{n} to do', { n: r.openTodos })) : t('Nothing to do')}
        </span>
      </button>
    </li>
  );

  return (
    <section className="ck-potato-routines ck-life" aria-label={t('Notes')}>
      <div className="ck-life-switch" role="group" aria-label={t('Notes')}>
        <button type="button" className="ck-potato-routine-btn" aria-pressed={view === 'notebooks'} onClick={() => setView('notebooks')}>{t('Pages')}</button>
        <button type="button" className="ck-potato-routine-btn" aria-pressed={view === 'know'} onClick={() => { setView('know'); setOpen(null); }}>{t('What I know about you')}</button>
      </div>
      {view === 'know' ? <LifeKnown bot={bot.id} transport={transport} active={active} /> : null}
      {view === 'notebooks' && open ? (
        <LifeNotebookView bot={bot.id} id={open} transport={transport} onBack={() => { setOpen(null); reload(); }} onArchived={(id) => { setOpen(null); setArchivedId(id); reload(); }} />
      ) : null}
      {view === 'notebooks' && !open ? (
        <>
          <p className="ck-sub">{t('Pages the helper keeps for you.')}</p>
          {making ? (
            <form className="ck-life-form" onSubmit={create} onKeyDown={(e) => e.key === 'Escape' && setMaking(false)}>
              <input name="title" className="ck-life-input" aria-label={t('Title')} placeholder={t('Title, e.g. Moving house')} autoFocus />
              <span className="ck-life-actions">
                <button type="submit" className="ck-potato-routine-btn">{t('Create')}</button>
                <button type="button" className="ck-potato-routine-btn" onClick={() => setMaking(false)}>{t('Cancel')}</button>
              </span>
            </form>
          ) : load.s === 'ready' || load.s === 'error' ? (
            <div><button type="button" className="ck-potato-routine-btn" onClick={() => setMaking(true)}>{t('New page')}</button></div>
          ) : null}
          {error ? <p role="alert" className="ck-potato-routine-error">{error}</p> : null}
          {archivedId ? (
            <UndoToast message={t('Page archived.')} onUndo={() => { const id = archivedId; setArchivedId(null); transport.apply(bot.id, id, { op: 'restore' }).then(() => reload(), (e: unknown) => setError(plainError(e, t("Couldn't save that change.")))); }} onExpire={() => setArchivedId(null)} />
          ) : null}
          {load.s === 'loading' ? <p className="ck-loading ck-sub">{t('Opening your notes…')}</p> : null}
          {load.s === 'off' ? <p className="ck-sub" role="status">{t('Notes are switched off. Turn them on in Settings.')}</p> : null}
          {load.s === 'error' ? (
            <div>
              <p role="alert" className="ck-potato-routine-error">{load.text}</p>
              <button type="button" className="ck-potato-routine-btn" onClick={() => reload()}>{t('Try again')}</button>
            </div>
          ) : null}
          {load.s === 'ready' && rows.length === 0 && !making ? <p className="ck-sub">{t('No pages yet. Start one, or ask the helper to.')}</p> : null}
          {live.length > 0 ? <ul className="ck-potato-routines-list">{live.map(row)}</ul> : null}
          {archived.length > 0 ? (
            <details className="ck-life-fold">
              <summary>{t('Archived ({n})', { n: archived.length })}</summary>
              <ul className="ck-potato-routines-list">{archived.map(row)}</ul>
            </details>
          ) : null}
        </>
      ) : null}
    </section>
  );
}
