// The first run, with no helpers yet: what a helper is, and how it should think. What the person already pays for comes
// first, ready ones on top; a key is the way for someone with none of them. A tick needs a real answer (potato-brains.ts).
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { t } from '../../../lib/i18n';
import { plainError, type BrainKind, type PotatoState, type PotatoTransport } from '../../../lib/potato';
import { useBrainReadiness } from '../../../lib/potato-brains';
import { tauriClaudePlanApi, type ClaudePlanApi } from '../../../lib/potato-claude';
import type { SecretsApi } from '../../../lib/secrets';
import { KeyPath } from './KeyPath';

export interface WelcomeProps {
  transport: PotatoTransport;
  keyState: PotatoState['key'];
  /** Opens the helper picker. */
  onNewBot: () => void;
  /** The default brain was saved. */
  onChanged: () => void;
  claudeApi?: ClaudePlanApi;
  secrets?: SecretsApi;
  /** Only the choice of how to think ("Change" in Finish setting up): no introduction, no "Look around first". */
  choiceOnly?: boolean;
}

type Tone = 'ready' | 'found' | 'waiting' | 'signed_out' | 'missing' | 'checking';
const RANK: Record<Tone, number> = { ready: 0, found: 1, waiting: 2, signed_out: 3, missing: 4, checking: 5 };

interface Row {
  id: 'claude' | 'go';
  name: string;
  what: string;
  tone: Tone;
  line: string;
  button: { label: string; run: () => void; aria?: string } | null;
}

export function Welcome({ transport, keyState, onNewBot, onChanged, claudeApi = tauriClaudePlanApi, secrets, choiceOnly }: WelcomeProps) {
  const [screen, setScreen] = useState<'first' | 'key'>('first');
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const busy = useRef(false);
  const title = useRef<HTMLHeadingElement>(null);
  const { claude, go, waiting, signInProblem, signIn, recheckClaude, recheckGo, checkGo } = useBrainReadiness(transport, claudeApi);
  const cameBack = useRef(false);
  useEffect(() => {
    // The title takes the keyboard when the screen changes, and on the first show only if nothing else has it.
    if (screen === 'first' && (cameBack.current || document.activeElement === document.body)) title.current?.focus();
    if (screen === 'key') cameBack.current = true;
  }, [screen]);

  // Only the brain changes: everything else is read fresh from the saved settings.
  const use = async (brain: BrainKind, check?: () => Promise<boolean>) => {
    if (busy.current) return;
    busy.current = true;
    setSaving(true);
    setError(null);
    try {
      if (check && !(await check())) return;
      const settings = await transport.settingsGet();
      await transport.settingsSet({ ...settings, brain });
      onChanged();
      onNewBot();
    } catch (cause) {
      setError(plainError(cause, t('Could not save that.')));
    } finally {
      busy.current = false;
      setSaving(false);
    }
  };

  if (screen === 'key') {
    return <KeyPath transport={transport} keyState={keyState} secrets={secrets} onChanged={onChanged} onBack={() => setScreen('first')} onNext={() => void use('deepseek')} />;
  }

  const readyLine = t('Ready. Signed in on this PC.');
  const checkingLine = t('Checking this PC…');
  const againButton = (run: () => void, name: string) => ({ label: t('Check again'), run, aria: `${t('Check again')}: ${name}` });

  const claudeRow = (): Row => {
    const base = { id: 'claude' as const, name: 'Claude', what: t('your Claude plan') };
    if (claude === 'ready') return { ...base, tone: 'ready', line: readyLine, button: { label: t('Use {x}', { x: 'Claude' }), run: () => void use('anthropic_plan') } };
    if (waiting) return { ...base, tone: 'waiting', line: t('Waiting for sign-in. Finish in your browser.'), button: againButton(recheckClaude, 'Claude') };
    if (claude === 'signed_out') {
      return { ...base, tone: 'signed_out', line: signInProblem ?? t('Found, but not signed in.'), button: { label: t('Sign in'), run: signIn, aria: `${t('Sign in')}: Claude` } };
    }
    if (claude === 'missing') {
      return { ...base, tone: 'missing', line: t('Not on this PC. Install the Claude program from Anthropic, then press Check again.'), button: againButton(recheckClaude, 'Claude') };
    }
    if (claude === 'failed') return { ...base, tone: 'missing', line: t('Could not check Claude. Try again.'), button: againButton(recheckClaude, 'Claude') };
    return { ...base, tone: 'checking', line: checkingLine, button: null };
  };

  const goRow = (): Row => {
    const base = { id: 'go' as const, name: 'OpenCode', what: t('OpenCode Go plan') };
    switch (go.kind) {
      case 'ready':
        return { ...base, tone: 'ready', line: readyLine, button: { label: t('Use {x}', { x: 'OpenCode' }), run: () => void use('go', checkGo) } };
      case 'found':
        return { ...base, tone: 'found', line: t('Found on this PC'), button: { label: t('Use {x}', { x: 'OpenCode' }), run: () => void use('go', checkGo) } };
      case 'none':
        return { ...base, tone: 'signed_out', line: t('Found, but no Go plan sign-in. Sign in with OpenCode, then check again.'), button: againButton(recheckGo, 'OpenCode') };
      case 'missing':
        return { ...base, tone: 'missing', line: t('Not on this PC.'), button: againButton(recheckGo, 'OpenCode') };
      case 'failed':
        return { ...base, tone: 'signed_out', line: go.error, button: againButton(recheckGo, 'OpenCode') };
      default:
        return { ...base, tone: 'checking', line: checkingLine, button: null };
    }
  };

  const rows = [claudeRow(), goRow()].sort((a, b) => RANK[a.tone] - RANK[b.tone]);
  const ready = rows.filter((row) => row.tone === 'ready');
  const checked = rows.every((row) => row.tone !== 'checking');
  const keyReady = keyState.set && !!keyState.checkedOk;
  // Exactly one ready: it gets the white button. None ready but Claude only needs a sign-in: that one. Nothing: the key.
  const found = rows.some((row) => row.tone === 'found');
  const primary = ready.length === 1 ? ready[0].id : ready.length ? null : found ? 'go' : claude === 'signed_out' && !waiting ? 'claude' : null;
  const keyPrimary = !ready.length && !primary && !waiting && checked;
  const button = (main: boolean) => `ck-btn ck-btn--${main ? 'primary' : 'secondary'} ck-btn--sm`;

  const option = (key: string, name: string, what: string | null, line: ReactNode, action: ReactNode) => (
    <li key={key} data-brain={key} className={action ? undefined : 'is-off'}>
      <span className="ck-potato-welcome-text">
        <b>
          {name} {what && <small>{what}</small>}
        </b>
        <span className="ck-sub" role="status">{line}</span>
      </span>
      {action}
    </li>
  );

  return (
    <div className="ck-potato-blank ck-potato-welcome">
      <div className="ck-potato-welcome-col">
        {!choiceOnly && (
          <>
            <h2 ref={title} tabIndex={-1}>{t('Make a helper that works for you')}</h2>
            <p className="ck-sub">{t('A helper is an AI you chat with. It can plan, sort, remind and do small tasks, also while you are away.')}</p>
            <p className="ck-potato-welcome-eg">
              <span>{t('“Plan my day”')}</span>
              <span>{t('“Sort my notes”')}</span>
              <span>{t('“Tell me every morning”')}</span>
            </p>
          </>
        )}
        <h3 id={choiceOnly ? 'ck-potato-choose-title' : undefined}>{t('How should it think? Use what you already pay for.')}</h3>
        <ul className="ck-potato-welcome-opts">
          {rows.map((row) =>
            option(
              row.id,
              row.name,
              row.what,
              <>
                {row.tone === 'ready' && <span className="ck-potato-welcome-tick" aria-hidden="true">✓</span>}
                {(row.tone === 'checking' || row.tone === 'waiting') && <span className="ck-potato-welcome-spin" aria-hidden="true" />}
                {row.line}
              </>,
              row.button && (
                <button type="button" className={button(primary === row.id)} aria-label={row.button.aria} aria-disabled={saving} onClick={row.button.run}>
                  {row.button.label}
                </button>
              ),
            ),
          )}
          {option('agy', 'Agy', t('your Agy plan'), t('For your private chat only: no routines, groups or Spaces. Choose it later in a helper\'s model menu.'), null)}
          {option('chatgpt', 'ChatGPT', t('through Codex'), <>{t('Cannot think for a helper yet. Coming later.')} <span className="ck-potato-welcome-pill">{t('Not yet')}</span></>, null)}
          {keyReady
            ? option(
                'key',
                'DeepSeek',
                t('your key'),
                <>
                  <span className="ck-potato-welcome-tick" aria-hidden="true">✓</span>
                  {t('Ready. Your key works.')}
                </>,
                <button type="button" className={button(!ready.length && !primary)} aria-disabled={saving} onClick={() => void use('deepseek')}>
                  {t('Use {x}', { x: 'DeepSeek' })}
                </button>,
              )
            : option(
                'key',
                t('I don’t have any of these'),
                null,
                t('Get an AI key instead. You pay per use, usually cents a day. About 5 minutes.'),
                <button type="button" className={button(keyPrimary)} onClick={() => setScreen('key')}>
                  {t('Get a key')}
                </button>,
              )}
        </ul>
        {saving && (
          <p className="ck-sub" role="status">
            <span className="ck-potato-welcome-spin" aria-hidden="true" />
            {t('Setting it up…')}
          </p>
        )}
        {error && (
          <p className="ck-sub" role="alert">
            {error}
          </p>
        )}
        {choiceOnly ? (
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onNewBot}>
            {t('Close')}
          </button>
        ) : (
          <div className="ck-potato-welcome-look">
            <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onNewBot}>
              {t('Look around first')}
            </button>
            <span className="ck-sub">{t('Make a helper now, choose later. It cannot answer until you choose.')}</span>
          </div>
        )}
      </div>
    </div>
  );
}
