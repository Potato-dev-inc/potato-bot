// A helper that thinks with a key (DeepSeek or OpenCode Go) and has none, or had it refused: one card that fixes it in
// place (the welcome's field and check) and then offers the last message again.
import { useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { COPY, plainError, type BrainKind, type PotatoTransport } from '../../../lib/potato';
import { MODEL_CHANGED_EVENT, tauriBotSettingsTransport, type BotSettingsTransport } from '../../../lib/potato-botsettings';
import { useBrainReadiness } from '../../../lib/potato-brains';
import { tauriClaudePlanApi, type ClaudePlanApi } from '../../../lib/potato-claude';
import type { SecretsApi } from '../../../lib/secrets';
import { KeyCheckForm } from './KeyCheckForm';
import '../../../styles/cockpit-potato-cards.css';

export interface KeyFixCardProps {
  name: string;
  provider: 'deepseek' | 'go';
  /** The provider refused the key (`PROVIDER_AUTH`); false: there is none yet. */
  refused: boolean;
  transport: PotatoTransport;
  secrets?: SecretsApi;
  lastAsked: string | null;
  onRetry: (text: string) => unknown;
  /** The field was opened: the card stays even after the saved key clears the error. */
  onOpen: () => void;
  onOpenBotSettings?: () => void;
  onChanged: () => void;
  botId: string;
  /** The helper has its own brain; false: it follows the default. */
  ownBrain: boolean;
  /** Told before another brain is saved (and `null` if it fails): the card stays to offer the message again. */
  onSwitch?: (kind: BrainKind | null) => void;
  botSettings?: BotSettingsTransport;
  claudeApi?: ClaudePlanApi;
}

const CHOICE_NAME: Partial<Record<BrainKind, string>> = { anthropic_plan: 'Claude', go: 'OpenCode' };

export function KeyFixCard({ name, provider, refused, transport, secrets, lastAsked, onRetry, onOpen, onOpenBotSettings, onChanged, botId, ownBrain, onSwitch, botSettings = tauriBotSettingsTransport, claudeApi = tauriClaudePlanApi }: KeyFixCardProps) {
  const [open, setOpen] = useState(false);
  const [fixed, setFixed] = useState(false);
  const [switched, setSwitched] = useState<BrainKind | null>(null);
  const [error, setError] = useState<string | null>(null);
  const busy = useRef(false);
  const go = provider === 'go';
  const ready = useBrainReadiness(transport, claudeApi);
  // With no key: what already works on this PC comes first, the key last.
  const choices: BrainKind[] = refused || switched ? [] : [...(ready.claude === 'ready' ? (['anthropic_plan'] as const) : []), ...(!go && (ready.go.kind === 'ready' || ready.go.kind === 'found') ? (['go'] as const) : [])];

  const choose = async (kind: BrainKind) => {
    if (busy.current) return;
    busy.current = true;
    setError(null);
    try {
      // The press is what allows OpenCode's sign-in to be sent: switch only after "Works.".
      if (kind === 'go' && ready.go.kind !== 'ready' && !(await ready.checkGo())) return;
      onSwitch?.(kind);
      // A helper with its own brain changes alone; one that follows the default had nothing chosen, so this chooses it.
      if (ownBrain) await botSettings.setBrain(botId, kind);
      else await transport.settingsSet({ ...(await transport.settingsGet()), brain: kind });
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

  // The key works and no message is waiting: there is nothing left to say or press.
  if (fixed && !switched && !lastAsked) return null;

  let head: string;
  let detail = '';
  if (switched) {
    // A helper that follows the default changed it, so every helper that follows it changed too.
    head = ownBrain ? t('{name} now thinks with {x}', { name, x: CHOICE_NAME[switched]! }) : t('Your helpers now think with {x}.', { x: CHOICE_NAME[switched]! });
    detail = lastAsked ? t('Send your message again?') : '';
  } else if (fixed) {
    head = t('The key works.');
    detail = lastAsked ? t('Send your message again?') : '';
  } else if (refused) {
    head = go ? t('OpenCode Go did not accept the key or sign-in') : t('Your AI key did not work');
    detail = t('Your message is kept.');
  } else if (choices.length) {
    head = t('Choose how {name} thinks', { name });
    detail = lastAsked ? t('Your message is kept.') : '';
  } else {
    head = go ? t('{name} needs OpenCode Go. Sign in with OpenCode on this PC, or paste a Go key.', { name }) : COPY.noKey(name);
  }

  return (
    <div className="ck-potato-state ck-potato-planstop" role="status">
      <p className="ck-potato-state-text">
        <b>{head}</b> {detail}
      </p>
      {!open &&
        choices.map((kind, i) => (
          <button key={kind} type="button" className={`ck-btn ck-btn--${i ? 'secondary' : 'primary'} ck-btn--sm`} onClick={() => void choose(kind)}>
            {t('Use {x}', { x: CHOICE_NAME[kind]! })}
          </button>
        ))}
      {!open && !fixed && !switched && (
        <button
          type="button"
          className={`ck-btn ck-btn--${choices.length ? 'secondary' : 'primary'} ck-btn--sm`}
          onClick={() => {
            setOpen(true);
            onOpen();
          }}
        >
          {refused ? t('Fix key') : t('Add key')}
        </button>
      )}
      {(fixed || switched) && lastAsked && (
        <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" onClick={() => void tryAgain(lastAsked)}>
          {t('Try again')}
        </button>
      )}
      {!fixed && !switched && onOpenBotSettings && (
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onOpenBotSettings}>
          {t('Use another model')}
        </button>
      )}
      {(error || ready.go.kind === 'failed') && !switched && (
        <p className="ck-sub ck-potato-state-problem" role="alert">
          {error ?? (ready.go.kind === 'failed' ? ready.go.error : null)}
        </p>
      )}
      {open && !fixed && !switched && (
        <div className="ck-potato-keyfix">
          <KeyCheckForm provider={provider} transport={transport} secrets={secrets} saved={!go && refused} bad={refused} onChanged={onChanged} onWorks={() => setFixed(true)} />
        </div>
      )}
    </div>
  );
}
