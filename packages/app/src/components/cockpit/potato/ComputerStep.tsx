// The bot's computer as one optional row: the sandbox's own status and the one button that moves it on. It is not on the
// first screen; "Finish setting up" (the next slice) shows it, and `phaseOf` is its rule for what is still to do.
import { useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { openSettingsAt } from '../../../lib/openSettingsAt';
import { COMPUTER_COPY } from '../../../lib/potato-computer';
import { STATE_WORD, installFailure, plainSandboxError, type SandboxTransport, type SandboxView } from '../../../lib/potato-sandbox';
import { useSandbox } from '../../settings/sandbox/useSandbox';
import { useSandboxActions } from './ComputerMaintenance';

/** "Later" was pressed: kept for this run of the app, because Settings unmounts the page. */
const LATER_KEY = 'ck-potato-welcome-later';

export interface ComputerStepProps {
  sandbox: SandboxTransport;
  /** Opens the computer's set up wizard. */
  onSetUpComputer?: () => void;
  /** The wizard is open over the page: the status is read again when it closes. */
  wizardOpen?: boolean;
}

interface Computer {
  view: SandboxView | null;
  transport: SandboxTransport;
  refresh: () => Promise<void>;
  /** The Computer tab's Start, for a computer that is set up but did not start. */
  start: () => Promise<void>;
  starting: boolean;
  startError: string | null;
}

export function ComputerStep(props: ComputerStepProps) {
  const { view, failed, refresh } = useSandbox(props.sandbox);
  const [startError, setStartError] = useState<string | null>(null);
  const actions = useSandboxActions(props.sandbox, refresh, setStartError);
  useEffect(() => {
    if (!props.wizardOpen) void refresh();
  }, [props.wizardOpen, refresh]);
  const start = () => {
    setStartError(null);
    return actions.start();
  };
  // Without a status (the Labs switch is off) there is no computer to set up.
  if (failed && !view) return null;
  return (
    <ol className="ck-potato-welcome-steps">
      <Row onSetUpComputer={props.onSetUpComputer} computer={{ view, transport: props.sandbox, refresh, start, starting: actions.busy === 'start', startError }} />
    </ol>
  );
}

type Phase = 'loading' | 'ready' | 'blocked' | 'setting' | 'unfinished' | 'failed' | 'broken' | 'done';

export function phaseOf(view: SandboxView | null): Phase {
  if (!view) return 'loading';
  if (view.state === 'installing') return view.install.state === 'failed' ? 'failed' : 'setting';
  if (view.state === 'failed') return 'broken'; // set up, but it did not start
  if (view.state === 'incomplete') return 'unfinished';
  if (view.state !== 'not_installed') return 'done';
  if (view.restartPending || (view.linuxFeature && view.reason)) return 'blocked';
  return view.install.state === 'failed' ? 'failed' : 'ready';
}

function Row({ onSetUpComputer, computer }: { onSetUpComputer?: () => void; computer: Computer }) {
  const [later, setLater] = useState(() => sessionStorage.getItem(LATER_KEY) === '1');
  const [busy, setBusy] = useState(false);
  const row = useRef<HTMLLIElement>(null);
  const [error, setError] = useState<string | null>(null);
  const view = computer.view;
  const phase = phaseOf(view);
  const todo = phase === 'ready' || phase === 'unfinished' || phase === 'failed' || phase === 'broken';
  const button = `ck-btn ck-btn--${later ? 'secondary' : 'primary'} ck-btn--sm`;
  // Start takes its button away once it works: the keyboard goes on to the next step.
  const started = useRef(false);
  useEffect(() => {
    if (started.current && phase === 'done' && document.activeElement === document.body) row.current?.focus();
  }, [phase]);

  const carryOn = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await computer.transport.continueInstall();
    } catch (e) {
      setError(plainSandboxError(e, 'Set up could not start.'));
    } finally {
      setBusy(false);
      await computer.refresh();
    }
  };

  const computerLine = (): string => {
    if (!view) return t('Loading…');
    const purpose = t("Optional. A small private computer for it, with a browser and files. It can't see yours.");
    switch (phase) {
      case 'setting':
        return `${COMPUTER_COPY.settingUp(view.install.percent)}\n${t('You can go on; it keeps going while the app is open.')}`;
      case 'blocked':
        return t(view.reason || 'Restart your PC to finish, then come back.');
      case 'unfinished':
      case 'failed': {
        if (view.install.state === 'failed') {
          return /LEFTOVER_DISK /.test(view.install.error?.message ?? '')
            ? t('Set up needs your OK before it can go on. Press Show.')
            : installFailure(view.install.error?.message, view.canContinue);
        }
        if (view.install.state === 'cancelled') return t('Set up was stopped. What is already done is kept.');
        return view.canContinue ? COMPUTER_COPY.unfinishedBody : COMPUTER_COPY.unfinishedBodyNoResume;
      }
      case 'broken':
        return view.reason ? t('{state}. {reason}', { state: STATE_WORD.failed, reason: view.reason }) : STATE_WORD.failed;
      case 'done':
        return view.state === 'starting' ? t('Starting…') : t('Its computer is ready');
      default:
        return view.linuxFeature ? purpose : `${purpose} ${t("Needs Windows' Linux feature (admin + restart).")}`;
    }
  };

  const computerButtons = () => {
    if (phase === 'setting') {
      return (
        <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={onSetUpComputer}>
          {t('Show')}
        </button>
      );
    }
    if (!todo) return null;
    return (
      <>
        {phase === 'broken' ? (
          <button
            type="button"
            className={button}
            aria-disabled={computer.starting}
            onClick={() => {
              started.current = true;
              void computer.start();
            }}
          >
            {computer.starting ? t('Starting…') : COMPUTER_COPY.start}
          </button>
        ) : phase === 'unfinished' && view!.canContinue ? (
          <button type="button" className={button} aria-disabled={busy} onClick={() => void carryOn()}>
            {busy ? COMPUTER_COPY.continuing : COMPUTER_COPY.continueSetUp}
          </button>
        ) : (
          <button
            type="button"
            className={button}
            // A cut-off set up that cannot be carried on needs Start over, which lives in Settings.
            onClick={phase === 'unfinished' ? () => openSettingsAt('potato', 'potato-sandbox') : onSetUpComputer}
          >
            {phase === 'ready' ? t('Set up') : t('Show')}
          </button>
        )}
        {!later && (
          <button
            type="button"
            className="ck-btn ck-btn--plain ck-btn--sm"
            onClick={() => {
              sessionStorage.setItem(LATER_KEY, '1');
              setLater(true);
              row.current?.focus(); // this button goes away
            }}
          >
            {t('Later')}
          </button>
        )}
      </>
    );
  };

  return (
    <li ref={row} tabIndex={-1} className={phase === 'done' ? 'is-done' : undefined} data-step="computer">
      <span className="ck-potato-welcome-n" aria-hidden="true">{phase === 'done' ? '✓' : ''}</span>
      <span className="ck-potato-welcome-text">
        {phase === 'done' ? <span role="status">{computerLine()}</span> : t('Set up its computer')}
      </span>
      {computerButtons()}
      {phase !== 'done' && (
        <span className="ck-sub ck-potato-welcome-state" role="status">
          {computerLine()}
        </span>
      )}
      {(error ?? computer.startError) && (
        <span className="ck-sub ck-potato-welcome-state" role="alert">
          {error ?? computer.startError}
        </span>
      )}
    </li>
  );
}
