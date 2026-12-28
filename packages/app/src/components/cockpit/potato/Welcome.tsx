// The first run, with no bots yet: the AI key, the bot's computer (optional), the helper, hello. The primary button sits on
// the first step still to do. The computer step shows the sandbox's own status; without one (no transport, or the Labs
// switch is off and the status cannot be read) it is left out.
import { useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { openSettingsAt } from '../../../lib/openSettingsAt';
import { GET_KEY_URL } from '../../../lib/potato';
import { COMPUTER_COPY } from '../../../lib/potato-computer';
import { STATE_WORD, installFailure, plainSandboxError, type SandboxTransport, type SandboxView } from '../../../lib/potato-sandbox';
import { tauri } from '../../../lib/tauri';
import { useSandbox } from '../../settings/sandbox/useSandbox';
import { useSandboxActions } from './ComputerMaintenance';

/** "Later" was pressed: kept for this run of the app, because Settings unmounts the page. */
const LATER_KEY = 'ck-potato-welcome-later';

export interface WelcomeProps {
  keySet: boolean;
  onNewBot: () => void;
  /** The sandbox's commands. Absent: there is no computer step. */
  sandbox?: SandboxTransport;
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

export function Welcome(props: WelcomeProps) {
  return props.sandbox ? <WithComputer {...props} sandbox={props.sandbox} /> : <Steps {...props} computer={null} />;
}

function WithComputer(props: WelcomeProps & { sandbox: SandboxTransport }) {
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
  const computer = { view, transport: props.sandbox, refresh, start, starting: actions.busy === 'start', startError };
  return <Steps {...props} computer={failed && !view ? null : computer} />;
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

function Steps({ keySet, onNewBot, onSetUpComputer, computer }: WelcomeProps & { computer: Computer | null }) {
  const [later, setLater] = useState(() => sessionStorage.getItem(LATER_KEY) === '1');
  const [busy, setBusy] = useState(false);
  const newBot = useRef<HTMLButtonElement>(null);
  const [error, setError] = useState<string | null>(null);
  const view = computer?.view ?? null;
  const phase = computer ? phaseOf(view) : null;
  const todo = phase === 'ready' || phase === 'unfinished' || phase === 'failed' || phase === 'broken';
  const next = !keySet ? 'key' : todo && !later ? 'computer' : 'bot';
  const button = (step: string) => `ck-btn ck-btn--${next === step ? 'primary' : 'secondary'} ck-btn--sm`;
  const number = (n: number) => (computer ? n + 1 : n);
  // Start takes its button away once it works: the keyboard goes on to the next step.
  const started = useRef(false);
  useEffect(() => {
    if (started.current && phase === 'done' && document.activeElement === document.body) newBot.current?.focus();
  }, [phase]);

  const carryOn = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await computer!.transport.continueInstall();
    } catch (e) {
      setError(plainSandboxError(e, 'Set up could not start.'));
    } finally {
      setBusy(false);
      await computer!.refresh();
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
            className={button('computer')}
            aria-disabled={computer!.starting}
            onClick={() => {
              started.current = true;
              void computer!.start();
            }}
          >
            {computer!.starting ? t('Starting…') : COMPUTER_COPY.start}
          </button>
        ) : phase === 'unfinished' && view!.canContinue ? (
          <button type="button" className={button('computer')} aria-disabled={busy} onClick={() => void carryOn()}>
            {busy ? COMPUTER_COPY.continuing : COMPUTER_COPY.continueSetUp}
          </button>
        ) : (
          <button
            type="button"
            className={button('computer')}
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
              newBot.current?.focus(); // this button goes away
            }}
          >
            {t('Later')}
          </button>
        )}
      </>
    );
  };

  return (
    <div className="ck-potato-blank ck-potato-welcome">
      <h2>{t('Make your first helper')}</h2>
      <p className="ck-sub">{computer ? t('Four steps. The second one is optional.') : t('Three steps, about a minute.')}</p>
      <ol className="ck-potato-welcome-steps">
        <li className={keySet ? 'is-done' : undefined}>
          <span className="ck-potato-welcome-n" aria-hidden="true">{keySet ? '✓' : '1'}</span>
          <span className="ck-potato-welcome-text">{keySet ? t('AI key saved') : t('Add your AI key')}</span>
          {!keySet && (
            <button type="button" className={button('key')} onClick={() => openSettingsAt('potato', 'potato-key', { focusField: true })}>
              {t('Add key')}
            </button>
          )}
        </li>
        {computer && (
          <li className={phase === 'done' ? 'is-done' : undefined} data-step="computer">
            <span className="ck-potato-welcome-n" aria-hidden="true">{phase === 'done' ? '✓' : '2'}</span>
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
        )}
        <li>
          <span className="ck-potato-welcome-n" aria-hidden="true">{number(2)}</span>
          <span className="ck-potato-welcome-text">{t('Make your helper')}</span>
          <button type="button" ref={newBot} className={button('bot')} onClick={onNewBot}>
            {t('New helper')}
          </button>
        </li>
        <li>
          <span className="ck-potato-welcome-n" aria-hidden="true">{number(3)}</span>
          <span className="ck-potato-welcome-text">{t('Say hello')}</span>
        </li>
      </ol>
      {!keySet && (
        <p className="ck-sub ck-potato-welcome-help">
          {t('A key is a secret code from an AI company. It lets your helper think and reply. Get one on their site, then paste it in Settings.')}
          <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => void Promise.resolve(tauri.openExternalUrl(GET_KEY_URL)).catch(() => {})}>
            {t('Get a key')}
          </button>
        </p>
      )}
    </div>
  );
}
