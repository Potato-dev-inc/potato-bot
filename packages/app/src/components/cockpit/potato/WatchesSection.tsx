// "Watches": the watches (wake this bot when an app on your phone rings), under Routines. Made on the phone or in
// chat, since this PC does not know the phone's apps; here you can turn one off, change its orders, its limit and quiet
// hours, or delete it. Session `life-pc`.
import { useCallback, useEffect, useState } from 'react';
import { t } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import type { Watch, WatchChange } from '../../../lib/potato-watch';
import { knownAppName } from '../../../lib/potato-templates';
import { isSwitchedOff, tauriWatchTransport, type WatchTransport } from '../../../lib/potato-life-screen';
import '../../../styles/cockpit-potato-routines.css';
import '../../../styles/cockpit-potato-life.css';

export function minutesAgo(at: number | undefined, now: number): string {
  if (!at) return t('not seen yet');
  const m = Math.max(0, Math.round((now - at) / 60000));
  return m < 60 ? t('last seen {n} min ago', { n: m }) : m < 1440 ? t('last seen {n} h ago', { n: Math.round(m / 60) }) : t('last seen {n} days ago', { n: Math.round(m / 1440) });
}

function today(w: Watch): string {
  const parts = [t('{n} of {max} looks today', { n: w.wokeToday, max: w.maxPerDay })];
  if (w.dismissedToday) parts.push(t('{n} dismissed', { n: w.dismissedToday }));
  if (w.askedToday) parts.push(t('{n} asked', { n: w.askedToday }));
  if (w.workedToday) parts.push(t('{n} acted on', { n: w.workedToday }));
  return parts.join(' · ');
}

/** Why nothing is looked at right now. */
function stopped(w: Watch): string | null {
  if (w.nobody) return t('Nobody can look: the helper or the team is gone or switched off.');
  if (w.wokeToday >= w.maxPerDay) return t('Limit reached. Back tomorrow.');
  return w.botLimit ? t('This helper has used all its looks for today. Back tomorrow.') : null;
}

export function WatchesSection({ bot, transport = tauriWatchTransport, now }: { bot: { id: string }; transport?: WatchTransport; now?: number }) {
  const [watches, setWatches] = useState<Watch[] | null>(null);
  const [state, setState] = useState<'loading' | 'ready' | 'error' | 'off'>('loading');
  const [error, setError] = useState<string | null>(null);
  const [note, setNote] = useState<string | null>(null);

  const load = useCallback(() => {
    setState('loading');
    transport.list(bot.id).then(
      (w) => { setWatches(w); setState('ready'); },
      (e: unknown) => setState(isSwitchedOff(e) ? 'off' : 'error'),
    );
  }, [bot.id, transport]);
  useEffect(load, [load]);

  const save = (w: Watch, change: Omit<WatchChange, 'id'>) => {
    setError(null);
    transport.save({ id: w.id, ...change }).then(
      // The names and the bot's limit are filled when the list is read, not when one is saved.
      (saved) => setWatches((l) => (l ?? []).map((x) => (x.id === saved.id ? { ...saved, roomName: x.roomName, nobody: x.nobody, botLimit: x.botLimit } : x))),
      (e: unknown) => setError(plainError(e, t("Couldn't save that change."))),
    );
  };
  const remove = (w: Watch) => {
    setError(null);
    transport.remove(w.id).then(
      () => { setWatches((l) => (l ?? []).filter((x) => x.id !== w.id)); setNote(t('Watch deleted.')); },
      (e: unknown) => setError(plainError(e, t("Couldn't delete that."))),
    );
  };
  const clock = now ?? Date.now();

  return (
    <section className="ck-potato-routines ck-life-watches" aria-label={t('Watches')}>
      <span className="ck-potato-routines-title">{t('Watches')}</span>
      <p className="ck-sub">{t("The helper looks when an app on your phone notifies you. It drops the boring ones and asks you about the rest. The words of the notifications are read by the helper's AI.")}</p>
      {state === 'loading' ? <p className="ck-loading ck-sub">{t('Checking your watches…')}</p> : null}
      {state === 'off' ? <p className="ck-sub" role="status">{t('Watches are switched off. Your watches are kept, but nothing will wake the helper.')}</p> : null}
      {state === 'error' ? (
        <div>
          <p role="alert" className="ck-potato-routine-error">{t("Couldn't load your watches.")}</p>
          <button type="button" className="ck-potato-routine-btn" onClick={load}>{t('Try again')}</button>
        </div>
      ) : null}
      {error ? <p role="alert" className="ck-potato-routine-error">{error}</p> : null}
      {note ? <p role="status" className="ck-potato-routines-notice">{note}</p> : null}
      {state === 'ready' && watches && watches.length === 0 ? (
        <p className="ck-sub">{t("No watches yet. They are normally set up on your phone, or by asking the helper in chat. This PC doesn't know your phone's apps.")}</p>
      ) : null}
      {state === 'ready' && watches && watches.length > 0 ? (
        <ul className="ck-potato-routines-list">
          {watches.map((w) => (
            <li key={w.id} className="ck-potato-routine" data-paused={!w.enabled}>
              <div className="ck-potato-routine-main">
                <span className="ck-potato-routine-name">{knownAppName(w.package ?? '') ?? w.appName}</span>
                {w.package ? <span className="ck-potato-routine-when" data-testid="watch-package">{t('App: {package}', { package: w.package })}{knownAppName(w.package) && knownAppName(w.package) !== w.appName ? ` · ${t('named "{name}" by whoever set it up', { name: w.appName })}` : ''}</span> : null}
                {w.roomName ? <span className="ck-potato-routine-when">{t('For the team {name}', { name: w.roomName })}</span> : null}
                {w.job ? <span className="ck-potato-routine-when">{t('Asks first: {job}', { job: w.job })}</span> : null}
                <span className="ck-potato-routine-line">{w.package ? <>{today(w)} · {minutesAgo(w.lastSeenAt, clock)}</> : t('Waiting for the phone')}</span>
                {stopped(w) ? <span className="ck-potato-routine-line" role="status">{stopped(w)}</span> : null}
              </div>
              <label className="ck-life-field ck-life-orders">{t('Orders')}
                <textarea key={w.orders ?? ''} className="ck-life-input" rows={2} maxLength={500} defaultValue={w.orders ?? ''} placeholder={t('None. For example: check if it is an order. Ignore ads.')}
                  onBlur={(e) => { const orders = e.target.value.trim(); if (orders !== (w.orders ?? '')) save(w, { orders }); }} />
              </label>
              {w.orders ? <p className="ck-sub">{t('It starts on these without asking. Sign-ins, money, messages to others and deleting still ask you.')}</p> : null}
              {w.job && !w.orders ? <button type="button" className="ck-potato-routine-btn" onClick={() => save(w, { orders: w.job, job: '' })}>{t('Do it without asking')}</button> : null}
              <div className="ck-life-watchset">
                <label className="ck-life-field">{t('Looks per day')}
                  <input className="ck-life-input ck-life-num" type="number" min={1} max={50} defaultValue={w.maxPerDay} onBlur={(e) => { const n = Math.min(50, Math.max(1, Math.round(Number(e.target.value) || w.maxPerDay))); if (n !== w.maxPerDay) save(w, { maxPerDay: n }); }} />
                </label>
                <label className="ck-life-field">{t('Quiet from')}
                  <input className="ck-life-input" type="time" defaultValue={w.quietFrom ?? ''} onBlur={(e) => { if ((e.target.value || undefined) !== w.quietFrom) save(w, { quietFrom: e.target.value || null }); }} />
                </label>
                <label className="ck-life-field">{t('to')}
                  <input className="ck-life-input" type="time" defaultValue={w.quietTo ?? ''} onBlur={(e) => { if ((e.target.value || undefined) !== w.quietTo) save(w, { quietTo: e.target.value || null }); }} />
                </label>
              </div>
              <div className="ck-potato-routine-actions">
                <button type="button" role="switch" aria-checked={w.enabled} aria-label={w.enabled ? t('Turn off {title}', { title: w.appName }) : t('Turn on {title}', { title: w.appName })} className="ck-potato-routine-switch" onClick={() => save(w, { enabled: !w.enabled })}>
                  <span className="ck-potato-routine-knob" aria-hidden="true" />
                </button>
                <button type="button" className="ck-potato-routine-btn" aria-label={`${t('Delete')} ${w.appName}`} onClick={() => remove(w)}>{t('Delete')}</button>
              </div>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}
