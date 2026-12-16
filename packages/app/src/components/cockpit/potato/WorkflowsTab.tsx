// Workflows, a section of the Routines tab (Labs switch `potato_workflows_enabled`): one row per workflow with the chips the
// check computed (sends, sites, calls, practice coverage), Practice run, Switch on (asks first, listing what it may do) and Run
// now; below, the runs with their state and a Stop. "Open drawing" replaces this list with the workflow canvas (view and editor).
import { useCallback, useEffect, useState } from 'react';
import { plainError } from '../../../lib/potato';
import { runStateWords, tauriWorkflowsTransport, type PracticeResult, type RunView, type WorkflowRow, type WorkflowsTransport } from '../../../lib/potato-workflows';
import { t } from '../../../lib/i18n';
import { lockLine, tauriTemplatesTransport, type TemplatesTransport, type TplLockStatus } from '../../../lib/potato-templates';
import { WorkflowCanvas } from './workflow-canvas/WorkflowCanvas';

export interface WorkflowsTabProps {
  bot: { id: string; name: string };
  transport?: WorkflowsTransport;
  /** For the one status line of a helper that came from a locked template. */
  templates?: TemplatesTransport;
}

/** What switching on lets the workflow do, in plain words, from the checked file only. */
export function switchOnWords(row: WorkflowRow): string[] {
  const out: string[] = [];
  const sends = row.sends ?? 0;
  if (sends > 0) out.push(t('Send {n} message(s). Each one waits for your tap on the real text.', { n: String(sends) }));
  if (row.sites && row.sites.length > 0) out.push(t('Open these sites on its computer: {sites}.', { sites: row.sites.join(', ') }));
  if (row.sites && row.sites.length > 0) out.push(t('Its computer steps can still click buttons on those sites (they cannot type or send; only a Send step after your tap can).'));
  if (row.calls && row.calls.length > 0) out.push(t('Start these other workflows: {calls}.', { calls: row.calls.join(', ') }));
  if (row.starts && row.starts.length > 0) out.push(t('Start by itself on: {starts}.', { starts: row.starts.join('; ') }));
  return out;
}

export function WorkflowsTab({ bot, transport = tauriWorkflowsTransport, templates = tauriTemplatesTransport }: WorkflowsTabProps) {
  const [rows, setRows] = useState<WorkflowRow[] | null>(null);
  const [runs, setRuns] = useState<RunView[]>([]);
  const [practice, setPractice] = useState<Record<string, PracticeResult>>({});
  const [confirming, setConfirming] = useState<string | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);
  const [drawing, setDrawing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [lock, setLock] = useState<TplLockStatus | null>(null);
  const [lockNote, setLockNote] = useState<string | null>(null);
  const fromTemplate = (rows ?? []).some((r) => !!r.from);

  const load = useCallback(() => {
    transport.list(bot.id).then(setRows, () => setRows([]));
    transport.runs(bot.id).then(setRuns, () => setRuns([]));
  }, [bot.id, transport]);
  // Only a helper that came from a template can have a lock; asking costs one local file read.
  useEffect(() => {
    if (!fromTemplate) return;
    templates.lockStatus(bot.id).then(setLock, () => setLock(null));
  }, [bot.id, templates, fromTemplate, rows]);
  useEffect(() => {
    load();
    const timer = setInterval(load, 10_000);
    return () => clearInterval(timer);
  }, [load]);

  const act = (what: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    what().then(
      () => {
        setBusy(false);
        load();
      },
      (e) => {
        setBusy(false);
        setError(plainError(e, t('That did not work. Try again.')));
      },
    );
  };

  if (rows === null || (rows.length === 0 && runs.length === 0)) return null;
  if (drawing) {
    return (
      <div className="ck-potato-waits ck-potato-workflows" role="group" aria-label={t('Workflows')}>
        <WorkflowCanvas bot={bot} folder={drawing} transport={transport} onClose={() => { setDrawing(null); load(); }} onSwitchOn={(f) => { setDrawing(null); setConfirming(f); load(); }} />
      </div>
    );
  }
  const open = runs.filter((r) => r.state !== 'done' && r.state !== 'stopped' && r.state !== 'failed');
  return (
    <div className="ck-potato-waits ck-potato-workflows" role="group" aria-label={t('Workflows')}>
      <span className="ck-potato-routines-title">{t('Workflows')}</span>
      <p className="ck-sub">{t('Flowcharts {name} follows. Nothing is sent until you tap Send on the real text.', { name: bot.name })}</p>
      {error ? <p role="alert" className="ck-potato-routine-error">{error}</p> : null}
      {lock ? (
        <p className="ck-potato-routine-line" role="status" data-testid="lock-line" data-state={lock.state}>
          {lockLine(lock, Math.floor(Date.now() / 1000))}{' '}
          <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => act(async () => {
            const r = await templates.lockCheck(bot.id);
            setLock(r.status);
            setLockNote(r.problem);
          })}>{t('Check now')}</button>
          {lockNote ? <span className="ck-sub"> {lockNote}</span> : null}
        </p>
      ) : null}
      <ul className="ck-potato-routines-list">
        {rows.map((row) => {
          const p = practice[row.folder];
          return (
            <li key={row.folder} className="ck-potato-routine" data-paused={!row.live}>
              <div className="ck-potato-routine-main">
                <span className="ck-potato-routine-name">{row.name}</span>
                <span className="ck-potato-routine-line">
                  {(row.sends ?? 0) > 0 ? <span className="ck-potato-routine-chip">{t('{n} Send, gated', { n: String(row.sends) })}</span> : null}{' '}
                  {(row.sites ?? []).length > 0 ? <span className="ck-potato-routine-chip">{t('Sites: {n}', { n: String(row.sites?.length) })}</span> : null}{' '}
                  {(row.calls ?? []).length > 0 ? <span className="ck-potato-routine-chip">{t('Calls: {n}', { n: String(row.calls?.length) })}</span> : null}{' '}
                  {p ? <span className="ck-potato-routine-chip">{t('Practice {tried} of {total}', { tried: String(p.tried), total: String(p.total) })}</span> : null}{' '}
                  {row.from ? <span className="ck-potato-routine-chip">{t('From a template')}</span> : null}{' '}
                  <span className="ck-potato-routine-chip" data-result={row.live ? 'ok' : 'off'}>{row.live ? t('On') : row.changed ? t('Changed, off until you switch it on') : t('Off')}</span>
                </span>
                {row.errors.length > 0 ? <span className="ck-potato-routine-line ck-potato-routine-failed" role="status">{row.errors[0]}</span> : null}
                {p && p.runs[0]?.wouldSend.length ? <span className="ck-potato-routine-line">{t('Practice: would send at {nodes}. Nothing was sent.', { nodes: p.runs[0].wouldSend.join(', ') })}</span> : null}
              </div>
              <div className="ck-potato-routine-actions">
                <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => setDrawing(row.folder)}>{t('Open drawing')}</button>
                <button type="button" className="ck-potato-routine-btn" disabled={busy || row.errors.length > 0} onClick={() => act(async () => { const r = await transport.practice(bot.id, row.folder); setPractice((all) => ({ ...all, [row.folder]: r })); })}>
                  {t('Practice run')}
                </button>
                {row.live ? (
                  <>
                    <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => act(() => transport.run(bot.id, row.folder))}>{t('Run now')}</button>
                    <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => act(() => transport.switchOn(bot.id, row.folder, false))}>{t('Switch off')}</button>
                  </>
                ) : (
                  <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => setDeleting(row.folder)}>{t('Delete')}</button>
                )}
                {!row.live && (
                  <button type="button" className="ck-potato-routine-btn" disabled={busy || row.errors.length > 0 || (!!row.from && !row.practiced)} title={row.from && !row.practiced ? t('Do a practice run first. It must pass on this file.') : undefined} onClick={() => setConfirming(row.folder)}>{row.from && !row.practiced ? t('Practice first') : t('Switch on')}</button>
                )}
              </div>
              {deleting === row.folder ? (
                <div className="ck-potato-routine-main" role="group" aria-label={t('Delete {name}?', { name: row.name })}>
                  <span className="ck-potato-routine-name">{t('Delete {name}?', { name: row.name })}</span>
                  <span className="ck-potato-routine-line">{t('It moves to Recently deleted, where you can bring it back for 7 days.')}</span>
                  <span className="ck-potato-routine-actions">
                    <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => { setDeleting(null); act(() => transport.remove(bot.id, row.folder)); }}>{t('Yes, delete')}</button>
                    <button type="button" className="ck-potato-routine-btn" onClick={() => setDeleting(null)}>{t('Cancel')}</button>
                  </span>
                </div>
              ) : null}
              {confirming === row.folder ? (
                <div className="ck-potato-routine-main" role="group" aria-label={t('Switch on {name}?', { name: row.name })}>
                  <span className="ck-potato-routine-name">{t('Switch on {name}?', { name: row.name })}</span>
                  {switchOnWords(row).map((line) => <span key={line} className="ck-potato-routine-line">{line}</span>)}
                  <span className="ck-potato-routine-actions">
                    <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => { setConfirming(null); act(() => transport.switchOn(bot.id, row.folder, true, row.hash)); }}>{t('Yes, switch on')}</button>
                    <button type="button" className="ck-potato-routine-btn" onClick={() => setConfirming(null)}>{t('Cancel')}</button>
                  </span>
                </div>
              ) : null}
            </li>
          );
        })}
      </ul>
      {runs.length > 0 ? (
        <>
          <span className="ck-potato-routines-title">{t('Runs')}{open.length > 0 ? ` · ${open.length}` : ''}</span>
          <ul className="ck-potato-routines-list" aria-label={t('Runs')}>
            {runs.slice(0, 10).map((run) => (
              <li key={run.id} className="ck-potato-routine" data-run-state={run.state}>
                <div className="ck-potato-routine-main">
                  <span className="ck-potato-routine-name">{run.name}</span>
                  <span className="ck-potato-routine-line">
                    <span className="ck-potato-routine-chip" data-result={run.state === 'failed' ? 'failed' : undefined}>{runStateWords(run.state)}</span>
                    {run.current ? ` · ${run.current.node}` : run.ended?.why ? ` · ${run.ended.why}` : ''}
                    {` · ${run.cost.cents}¢`}
                  </span>
                </div>
                <div className="ck-potato-routine-actions">
                  {run.current ? <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => act(() => transport.stop(bot.id, run.id))}>{t('Stop')}</button> : null}
                </div>
              </li>
            ))}
          </ul>
        </>
      ) : null}
    </div>
  );
}
