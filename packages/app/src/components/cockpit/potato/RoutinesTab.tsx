// The Routines tab of the bot panel: the bot's routines as a short list (name, schedule in words, next run, a pause
// switch, Run now, Delete), and "New routine" for a small form. Routines run in the bot's own thread as a message from
// "routine"; the list only shows and changes them. The Advanced tab and the editor come later.
import { useCallback, useEffect, useState } from 'react';
import { plainError } from '../../../lib/potato';
import { tauriTrashTransport, type TrashTransport } from '../../../lib/potato-trash';
import {
  ROUTINE_COPY,
  ROUTINE_EXAMPLES,
  lastRanLine,
  routineToForm,
  routineStatusLine,
  scheduleWords,
  type RoutineFormValues,
  runWhenWords,
  nextLookWords,
  type RoutineRunView,
  tauriRoutinesTransport,
  WAIT_COPY,
  type WaitView,
  type RoutinesTransport,
  type RoutineView,
} from '../../../lib/potato-routines';
import '../../../styles/cockpit-potato-routines.css';
import { RoutineForm } from './RoutineForm';
import { UndoToast } from './UndoToast';
import { t } from '../../../lib/i18n';
import type { WorkflowsTransport } from '../../../lib/potato-workflows';
import { WorkflowsTab } from './WorkflowsTab';
import { useLabsFlag } from './LifeTab';

/** The line after a routine is deleted (Undo for 10 s; the routine waits in Recently deleted for 7 days). */
export const ROUTINE_DELETED_COPY = 'Routine deleted.';

export interface RoutinesTabProps {
  /** `agents`: it chats with an agent on this PC, so no routine can be saved for it. */
  bot: { id: string; name: string; brainState?: string; pcAgent?: string | null };
  onChangeModel?: () => void;
  transport?: RoutinesTransport;
  trash?: TrashTransport;
  /** The clock for "next run" words (tests pass a fixed one). */
  now?: number;
  /** A run's "Show reply": opens that message of the bot's thread. Absent: no link. */
  onOpenMessage?: (messageId: string) => void;
  /** Workflows (Labs). Absent: shown only while the Labs switch is on, over the real commands. Tests pass a fake. */
  workflows?: WorkflowsTransport;
}

export function RoutinesTab({ bot, transport = tauriRoutinesTransport, trash = tauriTrashTransport, now, onOpenMessage, workflows, onChangeModel }: RoutinesTabProps) {
  const workflowsFlag = useLabsFlag('potato_workflows_enabled');
  const chatOnly = bot.brainState === 'agents' || !!bot.pcAgent;
  const [routines, setRoutines] = useState<RoutineView[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [runs, setRuns] = useState<RoutineRunView[]>([]);
  const [waits, setWaits] = useState<WaitView[]>([]);
  const [making, setMaking] = useState(false);
  const [editingId, setEditingId] = useState<string | null>(null);
  const [seed, setSeed] = useState<Partial<RoutineFormValues> | undefined>(undefined);
  const [notice, setNotice] = useState<string | null>(null);
  const [undo, setUndo] = useState<{ trashId: string } | null>(null);
  const clock = now ?? Date.now();

  // The history is a bonus: if it cannot be read the routines still show.
  const loadRuns = useCallback(() => {
    transport.runs(bot.id).then(setRuns, () => setRuns([]));
  }, [bot.id, transport]);

  // The open waits are a bonus too: no waits, or a failure to read them, shows nothing.
  const loadWaits = useCallback(() => {
    transport.waits(bot.id).then(setWaits, () => setWaits([]));
  }, [bot.id, transport]);

  const load = useCallback(() => {
    setLoadError(null);
    loadWaits();
    transport.list(bot.id).then(setRoutines, (e: unknown) => setLoadError(plainError(e, ROUTINE_COPY.loadFailed)));
    loadRuns();
  }, [bot.id, transport, loadRuns, loadWaits]);

  useEffect(() => {
    setRoutines(null);
    setRuns([]);
    setWaits([]);
    setMaking(false);
    setEditingId(null);
    setSeed(undefined);
    setNotice(null);
    setUndo(null);
    load();
  }, [load]);

  // "Sent to Mochi." is a short note, not a banner that stays until the person leaves the tab.
  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), 5000);
    return () => clearTimeout(timer);
  }, [notice]);
  // After Run now the row's "Last ran" and "Next run" are old: read the list again.
  const refreshList = () => transport.list(bot.id).then(setRoutines, () => undefined);

  const replace = (next: RoutineView) => setRoutines((list) => (list ?? []).map((r) => (r.id === next.id ? next : r)));
  const drop = (routine: RoutineView, trashId: string) => {
    setRoutines((list) => (list ?? []).filter((r) => r.id !== routine.id));
    setUndo({ trashId });
  };

  const undoDelete = async () => {
    if (!undo) return;
    const { trashId } = undo;
    setUndo(null);
    try {
      await trash.restore(trashId);
      load();
    } catch (e) {
      setLoadError(plainError(e, ROUTINE_COPY.actionFailed));
    }
  };

  return (
    <section className="ck-potato-routines" aria-label={ROUTINE_COPY.title}>
      <div className="ck-potato-routines-head">
        <span className="ck-potato-routines-title">
          {ROUTINE_COPY.title}
          {routines && routines.length > 0 ? <span className="ck-potato-routines-count"> · {routines.length}</span> : null}
        </span>
        {!making && !chatOnly ? (
          <button type="button" className="ck-potato-routine-btn" onClick={() => {
              setSeed(undefined);
              setEditingId(null);
              setMaking(true);
            }}>
            {ROUTINE_COPY.newRoutine}
          </button>
        ) : null}
      </div>
      {chatOnly ? (
        <p className="ck-sub" role="status">
          {t('This helper chats through an agent on this PC, so it cannot run routines or join teams. Change its model first.')}{' '}
          <button type="button" className="ck-potato-routine-btn" onClick={onChangeModel}>
            {t('Change model')}
          </button>
        </p>
      ) : null}
      {making && !chatOnly ? (
        <RoutineForm
          key={seed?.title ?? 'new'}
          botId={bot.id}
          transport={transport}
          initial={seed}
          onCancel={() => setMaking(false)}
          onSaved={(routine) => {
            setMaking(false);
            setRoutines((list) => [...(list ?? []), routine]);
          }}
        />
      ) : null}
      {notice ? (
        <p role="status" className="ck-potato-routines-notice">
          {notice}
        </p>
      ) : null}
      {loadError ? (
        <p role="alert" className="ck-potato-routine-error">
          {loadError}
        </p>
      ) : null}
      {waits.length > 0 ? (
        <div className="ck-potato-waits" role="group" aria-label={WAIT_COPY.title}>
          <span className="ck-potato-routines-title">{WAIT_COPY.title}</span>
          <p className="ck-sub">{WAIT_COPY.line}</p>
          <ul className="ck-potato-routines-list">
            {waits.map((wait) => (
              <WaitRow key={wait.id} wait={wait} now={clock} transport={transport} onGone={() => setWaits((list) => list.filter((w) => w.id !== wait.id))} onFailed={() => setLoadError(WAIT_COPY.cancelFailed)} />
            ))}
          </ul>
        </div>
      ) : null}
      {workflows || workflowsFlag ? <WorkflowsTab bot={bot} transport={workflows} /> : null}
      {routines === null && !loadError ? <p className="ck-loading ck-sub ck-potato-routines-empty">{t('Loading…')}</p> : null}
      {routines && routines.length === 0 && !making && !chatOnly ? (
        <div className="ck-potato-routines-empty">
          <p className="ck-sub">{ROUTINE_COPY.empty}</p>
          <p className="ck-sub ck-potato-routines-examples-title">{ROUTINE_COPY.examplesTitle}</p>
          <div className="ck-potato-routines-examples">
            {ROUTINE_EXAMPLES.map((example) => (
              <button
                key={example.label}
                type="button"
                className="ck-potato-routine-btn"
                onClick={() => {
                  setSeed({ ...example.values, title: t(example.values.title ?? ''), prompt: t(example.values.prompt ?? '') });
                  setEditingId(null);
              setMaking(true);
                }}
              >
                {t(example.label)}
              </button>
            ))}
          </div>
        </div>
      ) : null}
      {undo ? <UndoToast message={t(ROUTINE_DELETED_COPY)} onUndo={() => void undoDelete()} onExpire={() => setUndo(null)} /> : null}
      {routines && routines.length > 0 ? (
        <ul className="ck-potato-routines-list">
          {routines.map((routine) => routine.id === editingId ? (
            <li key={routine.id} className="ck-potato-routine">
              <RoutineForm
                botId={bot.id}
                transport={transport}
                editing={routine}
                initial={routineToForm(routine)}
                onCancel={() => setEditingId(null)}
                onSaved={(next) => {
                  setEditingId(null);
                  replace(next);
                }}
              />
            </li>
          ) : (
            <RoutineRow
              key={routine.id}
              routine={routine}
              botName={bot.name}
              noRuns={chatOnly}
              transport={transport}
              line={routineStatusLine(routine, clock)}
              runs={runs.filter((r) => r.routineId === routine.id)}
              onRan={() => {
                loadRuns();
                void refreshList();
              }}
              onOpenMessage={onOpenMessage}
              onEdit={() => {
                setMaking(false);
                setEditingId(routine.id);
              }}
              onChanged={replace}
              onDeleted={drop}
              onNotice={setNotice}
            />
          ))}
        </ul>
      ) : null}
    </section>
  );
}

interface RoutineRowProps {
  routine: RoutineView;
  botName: string;
  /** This helper takes no routines: the notice above says why. */
  noRuns: boolean;
  transport: RoutinesTransport;
  line: string;
  runs: RoutineRunView[];
  /** After Run now: read the history again. */
  onRan: () => void;
  onOpenMessage?: (messageId: string) => void;
  onEdit: () => void;
  onChanged: (routine: RoutineView) => void;
  onDeleted: (routine: RoutineView, trashId: string) => void;
  onNotice: (text: string | null) => void;
}

function RoutineRow({ routine, botName, noRuns, transport, line, runs, onRan, onOpenMessage, onEdit, onChanged, onDeleted, onNotice }: RoutineRowProps) {
  const [busy, setBusy] = useState(false);
  const [showRuns, setShowRuns] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const latest = runs[0] ?? null; // newest first

  const fail = (e: unknown) => {
    setError(plainError(e, ROUTINE_COPY.actionFailed));
    setBusy(false);
  };

  const togglePause = () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    transport.pause(routine.id, !routine.paused).then(
      (next) => {
        setBusy(false);
        onChanged(next);
      },
      fail,
    );
  };

  const runNow = () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    transport.runNow(routine.id).then(
      () => {
        setBusy(false);
        onNotice(ROUTINE_COPY.sent(botName));
        onRan();
      },
      fail,
    );
  };

  const remove = () => {
    if (busy) return;
    setBusy(true);
    transport.remove(routine.id).then(
      (trashId) => onDeleted(routine, trashId),
      fail,
    );
  };

  return (
    <li className="ck-potato-routine" data-paused={routine.paused}>
      <div className="ck-potato-routine-main">
        <span className="ck-potato-routine-name" title={routine.title}>{routine.title}</span>
        <span className="ck-potato-routine-when">{scheduleWords(routine)}</span>
        <span className="ck-potato-routine-line">{line}</span>
        {routine.lastRunMs ? (
          <span className="ck-potato-routine-line">
            {lastRanLine(routine)}
            {latest ? <> · <span className="ck-potato-routine-chip" data-result={latest.result}>{ROUTINE_COPY.runResult[latest.result]}</span></> : null}
            {latest?.replyId && onOpenMessage ? <> · <button type="button" className="ck-potato-routine-run-link" onClick={() => onOpenMessage(latest.replyId!)}>{ROUTINE_COPY.showReply}</button></> : null}
          </span>
        ) : null}
        {latest?.result === 'failed' ? <span className="ck-potato-routine-line ck-potato-routine-failed" role="status">{latest.text} {ROUTINE_COPY.retryHint}</span> : null}
        {routine.watch ? (
          <span className="ck-potato-routine-line ck-potato-wait-check">
            {ROUTINE_COPY.watching(routine.watch.check)} · {routine.watch.lastCheckedMs ? ROUTINE_COPY.lastLook(runWhenWords(routine.watch.lastCheckedMs)) : ROUTINE_COPY.notLooked}
          </span>
        ) : null}
      </div>
      <div className="ck-potato-routine-actions">
        <button
          type="button"
          role="switch"
          aria-checked={!routine.paused}
          aria-label={routine.paused ? t('Turn on {title}', { title: routine.title }) : t('Pause {title}', { title: routine.title })}
          className="ck-potato-routine-switch"
          disabled={busy || routine.status === 'done'}
          onClick={togglePause}
        >
          <span className="ck-potato-routine-knob" aria-hidden="true" />
        </button>
        {noRuns ? null : (
        <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={runNow}>
          {busy ? ROUTINE_COPY.sending : ROUTINE_COPY.runNow}
        </button>
        )}
        <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={onEdit}>
          {ROUTINE_COPY.edit}
        </button>
        <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={remove}>
          {ROUTINE_COPY.delete}
        </button>
      </div>
      {runs.length > 0 ? (
        <div className="ck-potato-routine-history">
          <button type="button" className="ck-potato-routine-btn" aria-expanded={showRuns} onClick={() => setShowRuns((was) => !was)}>
            {`${ROUTINE_COPY.history} (${runs.length})`}
          </button>
          {showRuns ? (
            <ol className="ck-potato-routine-runs" aria-label={`${routine.title} ${ROUTINE_COPY.history}`}>
              {runs.map((run) => (
                <li key={`${run.atMs}-${run.replyId ?? run.text}`} className="ck-potato-routine-run" data-result={run.result}>
                  <span className="ck-potato-routine-run-when">{runWhenWords(run.atMs)}</span>
                  <span className="ck-potato-routine-run-result">{ROUTINE_COPY.runResult[run.result]}</span>
                  <span className="ck-potato-routine-run-text">{run.text}</span>
                  {run.replyId && onOpenMessage ? (
                    <button type="button" className="ck-potato-routine-run-link" onClick={() => onOpenMessage(run.replyId!)}>
                      {ROUTINE_COPY.showReply}
                    </button>
                  ) : null}
                </li>
              ))}
            </ol>
          ) : null}
        </div>
      ) : null}
      {error ? (
        <p role="alert" className="ck-potato-routine-error">
          {error}
        </p>
      ) : null}
    </li>
  );
}

function WaitRow({ wait, now, transport, onGone, onFailed }: { wait: WaitView; now: number; transport: RoutinesTransport; onGone: () => void; onFailed: () => void }) {
  const [busy, setBusy] = useState(false);
  const cancel = () => {
    if (busy) return;
    setBusy(true);
    transport.cancelWait(wait.id).then(onGone, () => {
      setBusy(false);
      onFailed();
    });
  };
  return (
    <li className="ck-potato-routine ck-potato-wait">
      <div className="ck-potato-routine-main">
        <span className="ck-potato-routine-name">{wait.title}</span>
        {wait.title !== wait.check ? <span className="ck-potato-routine-when ck-potato-wait-check">{wait.check}</span> : null}
        <span className="ck-potato-routine-line">
          {WAIT_COPY.looks(wait.checks, wait.everyWords)} · {WAIT_COPY.next(nextLookWords(wait.nextCheckMs, now))} · {WAIT_COPY.until(nextLookWords(wait.deadlineMs, now))}
        </span>
        {wait.last ? <span className="ck-potato-routine-line ck-potato-wait-last">{wait.last}</span> : null}
      </div>
      <div className="ck-potato-routine-actions">
        <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={cancel}>
          {WAIT_COPY.cancel}
        </button>
      </div>
    </li>
  );
}
