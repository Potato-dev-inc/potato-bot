// The Claude plan is used up or signed out (the only plan the app says this about): the card names it, offers Try again,
// Sign in and "Switch to" a choice that is really ready. A switch changes this one helper, never the default.
import { useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { PLAN_SIGNED_OUT, plainError, type BrainKind, type PotatoTransport } from '../../../lib/potato';
import { MODEL_CHANGED_EVENT, tauriBotSettingsTransport, type BotSettingsTransport } from '../../../lib/potato-botsettings';
import { useBrainReadiness } from '../../../lib/potato-brains';
import { tauriClaudePlanApi, type ClaudePlanApi } from '../../../lib/potato-claude';
import '../../../styles/cockpit-potato-cards.css';

export interface PlanStopCardProps {
  botId: string;
  name: string;
  /** The `lastError` that stopped it: `plan_limit` or `plan_signed_out`. */
  code: string;
  transport: PotatoTransport;
  botSettings?: BotSettingsTransport;
  claudeApi?: ClaudePlanApi;
  lastAsked: string | null;
  onRetry: (text: string) => unknown;
  /** Told before the switch is saved (and `null` if it fails): saving it clears the error that shows this card. */
  onSwitch?: (kind: BrainKind | null) => void;
  onOpenBotSettings?: () => void;
  onChanged: () => void;
}

const SWITCH_NAME: Partial<Record<BrainKind, string>> = { go: 'OpenCode Go', deepseek: 'DeepSeek' };

export function PlanStopCard({ botId, name, code, transport, botSettings = tauriBotSettingsTransport, claudeApi = tauriClaudePlanApi, lastAsked, onRetry, onSwitch, onOpenBotSettings, onChanged }: PlanStopCardProps) {
  const [switched, setSwitched] = useState<BrainKind | null>(null);
  const [keyReady, setKeyReady] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const busy = useRef(false);
  const { claude, go, waiting, signInProblem, signIn, checkGo } = useBrainReadiness(transport, claudeApi);
  useEffect(() => {
    let live = true;
    void transport.state().then((s) => live && setKeyReady(s.key.set && !!s.key.checkedOk), () => {});
    return () => {
      live = false;
    };
  }, [transport]);

  const signedOut = code === PLAN_SIGNED_OUT;
  const plan = 'Claude';
  const other: BrainKind | undefined = go.kind === 'ready' || go.kind === 'found' ? 'go' : keyReady ? 'deepseek' : undefined;
  const signedIn = signedOut && claude === 'ready';

  const switchTo = async (kind: BrainKind) => {
    if (busy.current) return;
    busy.current = true;
    setError(null);
    // The press is what allows OpenCode's sign-in to be sent: switch only after "Works.".
    if (kind === 'go' && go.kind !== 'ready' && !(await checkGo())) {
      busy.current = false;
      return;
    }
    onSwitch?.(kind);
    try {
      await botSettings.setBrain(botId, kind);
      setSwitched(kind);
      window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: botId }));
      onChanged();
    } catch (cause) {
      onSwitch?.(null);
      setError(plainError(cause, t('Could not change the model.')));
    } finally {
      busy.current = false;
    }
  };

  // One press, one message: it is paid for.
  const tryAgain = async (text: string) => {
    if (busy.current) return;
    busy.current = true;
    try {
      await onRetry(text);
    } finally {
      busy.current = false;
    }
  };

  const retry = (main: boolean) =>
    lastAsked ? (
      <button type="button" className={`ck-btn ck-btn--${main ? 'primary' : 'secondary'} ck-btn--sm`} onClick={() => void tryAgain(lastAsked)}>
        {t('Try again')}
      </button>
    ) : null;

  let head: string;
  let detail: string;
  if (switched) {
    head = t('{name} now thinks with {x}', { name, x: SWITCH_NAME[switched]! });
    detail = t('Only this helper changed. Send your message again?');
  } else if (signedIn) {
    head = t('Signed in.');
    detail = t('Send your message again?');
  } else if (signedOut) {
    head = t('{plan} is signed out on this PC', { plan });
    detail = t('Sign in again to go on. Your message is kept.');
  } else {
    head = t('Your {plan} plan is used up for now', { plan });
    detail = t('{plan} says the limit is reached, or it is too busy. Your message is kept.', { plan });
  }
  const offerSignIn = !switched && signedOut && claude !== 'ready';
  const offerSwitch = !switched && !signedIn && other;

  return (
    <div className="ck-potato-state ck-potato-planstop" role="status">
      <p className="ck-potato-state-text">
        <b>{head}</b> {detail}
      </p>
      {offerSignIn && (
        <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" aria-disabled={waiting} onClick={signIn}>
          {waiting ? t('Waiting for sign-in…') : t('Sign in')}
        </button>
      )}
      {offerSwitch && (
        <button type="button" className={`ck-btn ck-btn--${offerSignIn ? 'secondary' : 'primary'} ck-btn--sm`} onClick={() => void switchTo(offerSwitch)}>
          {t('Switch to {x}', { x: SWITCH_NAME[offerSwitch]! })}
        </button>
      )}
      {retry(!offerSignIn && !offerSwitch)}
      {!switched && !signedIn && onOpenBotSettings && (
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onOpenBotSettings}>
          {other ? t('Use another model') : t('Set up another one')}
        </button>
      )}
      {offerSignIn && signInProblem && <p className="ck-sub ck-potato-state-problem">{signInProblem}</p>}
      {go.kind === 'failed' && !switched && (
        <p className="ck-sub ck-potato-state-problem" role="alert">
          {go.error}
        </p>
      )}
      {error && (
        <p className="ck-sub ck-potato-state-problem" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
