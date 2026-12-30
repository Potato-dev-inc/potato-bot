// Why a bot cannot answer, in one card above the message box (spec section 4): needs a key, needs Node, the daily
// limit, stopped, or the last error. A bot that can answer has no card.
import { useState, type ReactNode } from 'react';
import { t } from '../../../lib/i18n';
import { COPY, errorSentence, plainError, STOPPED_BY_PERSON, type BrainKind, type BrainState } from '../../../lib/potato';
import { noteText } from '../../../lib/potato-notes';
import { openSettingsAt, SETUP_CHECK_ROW_ID } from '../../../lib/openSettingsAt';
import '../../../styles/cockpit-potato-cards.css';

export interface BrainStateCardProps {
  name: string;
  state: BrainState;
  lastError: string | null;
  limitCents: number;
  onStart: () => Promise<void>;
  /** No longer used: Node.js comes inside the app. Kept so older callers still compile. */
  onInstallNode?: () => Promise<void>;
  /** Kept for callers; the buttons open Settings through the opener the cockpit registered (see openSettingsAt). */
  onOpenSettings?: () => void;
  /** Sends the person's last message again (or "continue" after a stopped job). Absent: an error card has no button. */
  onRetry?: (text: string) => void;
  /** What the person wrote last, for Try again. */
  lastAsked?: string | null;
  /** How many tries the model was given before the turn gave up. Absent: not counted. */
  tries?: number;
  /** A turn is running now: the last error is old news until it ends (the engine clears it then), so the card keeps quiet. */
  working?: boolean;
  /** The brain this bot talks with. A Claude brain keeps its key (or sign-in) in the bot's own Settings, not in the app's. */
  brain?: BrainKind;
  /** Opens this bot's panel on its Settings tab, where the Claude key and sign-in are. */
  onOpenBotSettings?: () => void;
  /** Why the bot's agent on this PC cannot answer: said instead of the general line. */
  blocked?: string | null;
  /** The thread already ends with a note that tells the error: the card keeps only its button. */
  told?: boolean;
  /** "Use another model", shown beside the button when another one is really ready. */
  another?: ReactNode;
}

function errorTitle(code: string | null): string | null {
  switch (code) {
    case 'PROVIDER_DOWN':
      return t('No answer');
    case 'PROVIDER_LIMIT':
      return t('The model cannot answer now');
    case 'NETWORK':
      return t('No internet connection');
    case 'PROVIDER_AUTH':
      return t('Your AI key did not work');
    case 'JOB_STOPPED':
      return t('The job stopped');
    default:
      return null;
  }
}

export function BrainStateCard({ name, state, lastError, limitCents, onStart, onRetry, lastAsked, working = false, tries, brain, onOpenBotSettings, told = false, blocked, another }: BrainStateCardProps) {
  const claude = (brain === 'anthropic' || brain === 'anthropic_plan') && onOpenBotSettings ? onOpenBotSettings : null;
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const run = async (call: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setProblem(null);
    try {
      await call();
    } catch (error) {
      setProblem(plainError(error, t('That did not work. Try again.')));
    } finally {
      setBusy(false);
    }
  };

  let title: string | null = null;
  let text: string | null = null;
  let quiet = false;
  let action: { label: string; run: () => void } | null = null;
  // A stop the person asked for is said plainly, whatever the program's state, with a quiet way back.
  const stoppedByYou = lastError === STOPPED_BY_PERSON && !working && (state === 'ready' || state === 'idle' || state === 'restarting' || state === 'stopped');
  switch (stoppedByYou ? 'ready' : state) {
    case 'needs_key':
      text = brain === 'anthropic_plan' && claude ? t('{name} needs Claude Code on this PC, signed in. Open the helper’s Settings to set it up.', { name }) : COPY.noKey(name);
      action = claude
        ? { label: brain === 'anthropic_plan' ? t('Set up') : t('Add key'), run: claude }
        : { label: t('Add key'), run: () => openSettingsAt('potato', 'potato-key', { focusField: true }) };
      break;
    case 'needs_node':
      text = COPY.needsNode;
      // Node.js ships inside the app, so this is a damaged install: one instruction, and a button that looks again.
      action = { label: t('Check again'), run: () => void run(onStart) };
      break;
    case 'daily_limit':
      text = COPY.limit(name, limitCents);
      action = { label: t('Raise limit'), run: () => openSettingsAt('potato', 'potato-limit') };
      break;
    case 'stopped':
      text = COPY.stopped(name);
      action = { label: t('Start again'), run: () => void run(onStart) };
      break;
    case 'needs_agent':
      text = blocked ? noteText(blocked) : COPY.needsAgent;
      action = { label: t('Check again'), run: () => void run(onStart) };
      break;
    case 'missing_program':
      text = COPY.missingProgram;
      action = { label: t('Repair install'), run: () => openSettingsAt('agents', SETUP_CHECK_ROW_ID) };
      break;
    case 'ready':
    case 'idle':
    case 'restarting':
      text = working ? null : errorSentence(name, lastError);
      if (stoppedByYou) quiet = true;
      else if (text && lastError === 'PROVIDER_DOWN' && tries) {
        title = t('No answer after {n} retries', { n: tries });
        text = t('The model may be down or too busy. Your message is kept.');
      } else if (text && lastError === 'unanswered') {
        title = text;
        text = t('Your message is kept.');
      } else if (text) title = errorTitle(lastError);
      // A key or persona problem is not fixed by asking again; the rest (model down, network) often is.
      if (text && onRetry && lastError === 'JOB_STOPPED') action = { label: t('Continue'), run: () => onRetry('continue') };
      else if (text && lastError === 'PROVIDER_AUTH') action = { label: t('Check key'), run: claude ?? (() => openSettingsAt('potato', 'potato-key', { focusField: true })) };
      else if (text && onRetry && lastAsked && lastError !== 'PROVIDER_AUTH' && lastError !== 'PERSONA_TOO_BIG') action = { label: t('Try again'), run: () => onRetry(lastAsked) };
      break;
    default:
      break;
  }
  // The note above already says it: with no button there is nothing left to draw.
  // A card with a title says more than the note does, so it stays.
  const hideText = told && (!title || !action || lastError === 'PROVIDER_AUTH') && (stoppedByYou || state === 'ready' || state === 'idle' || state === 'restarting');
  if (!text || (hideText && !action && !problem)) return null;

  return (
    <div className={`ck-potato-state${title ? ' ck-potato-planstop' : ''}`} role="status">
      {!hideText && (
        <p className="ck-potato-state-text">
          {title && <b>{title}</b>} {text}
        </p>
      )}
      {action && (
        <button type="button" className={`ck-btn ck-btn--${quiet ? 'plain' : 'secondary'} ck-btn--sm`} disabled={busy} onClick={action.run}>
          {action.label}
        </button>
      )}
      {action && another}
      {problem && <p className="ck-sub ck-potato-state-problem">{problem}</p>}
    </div>
  );
}
