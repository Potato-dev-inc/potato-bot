// The settings under "Claude (API key)" and "Claude (my plan)": the tier, and either the key field or the plan's one-line state with
// a one-click Set up. The same panel is used on a bot's Advanced tab and on Settings > Models.
import { useCallback, useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { CLAUDE_TIERS, PLAN_LINE, claudeTierLabel, tauriClaudePlanApi, type ClaudePlanApi, type PlanState } from '../../../lib/potato-claude';
import { ApiKeyField } from '../../settings/ApiKeyField';

export interface ClaudeBrainProps {
  kind: 'anthropic' | 'anthropic_plan';
  /** The saved tier. `null` or empty: the default (a bot follows Settings). */
  model: string | null;
  /** What "Use the default" means here (the Settings tier); omit on the Settings page itself. */
  defaultModel?: string;
  onModelChange: (model: string | null) => void;
  /** Called after the key is saved or removed. */
  onKeySaved?: () => void;
  api?: ClaudePlanApi;
}

export function ClaudeBrain({ kind, model, defaultModel, onModelChange, onKeySaved, api = tauriClaudePlanApi }: ClaudeBrainProps) {
  const settingsPage = defaultModel === undefined;
  return (
    <div className="ck-potato-adv-provider">
      <label className="ck-potato-adv-field">
        <span className="ck-potato-adv-line">{t('Claude model')}</span>
        <select className="ck-potato-adv-input" aria-label={t('Claude model')} value={model ?? ''} onChange={(event) => onModelChange(event.target.value || null)}>
          {!settingsPage && <option value="">{t('Use the default ({brain})', { brain: claudeTierLabel(defaultModel) })}</option>}
          {CLAUDE_TIERS.map((tier) => (
            <option key={tier.id} value={tier.id}>
              {t(tier.label)}
            </option>
          ))}
        </select>
      </label>
      {kind === 'anthropic' ? (
        <>
          <p className="ck-sub">{t('Uses your Anthropic API key and pays Anthropic per message. The key is kept in your system keychain, one for all bots.')}</p>
          <ApiKeyField label={t('Anthropic key')} name="potato_anthropic_key" placeholder={t('Your Anthropic API key')} onSaved={onKeySaved} />
        </>
      ) : (
        <PlanStatus api={api} onReady={onKeySaved} />
      )}
    </div>
  );
}

/** Whether the person's own Claude program is here and signed in, with Check again and Set up. */
export function PlanStatus({ api, onReady }: { api: ClaudePlanApi; onReady?: () => void }) {
  const [state, setState] = useState<PlanState | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const check = useCallback(async (): Promise<PlanState | null> => {
    try {
      const next = await api.state();
      if (alive.current) setState(next);
      return next;
    } catch {
      if (alive.current) setState('signed_out');
      return null;
    }
  }, [api]);
  useEffect(() => {
    void check();
  }, [check]);

  const setUp = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.signIn();
      // The sign-in happens in the browser: look again every few seconds for a couple of minutes.
      for (let i = 0; i < 40 && alive.current; i++) {
        await new Promise((resolve) => setTimeout(resolve, 3000));
        if ((await check()) === 'ready') {
          onReady?.();
          break;
        }
      }
    } catch {
      if (alive.current) setError(t('Could not open the sign-in. Try again.'));
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  return (
    <div>
      <p className="ck-sub" role="status">
        {state === null ? t('Checking…') : t(PLAN_LINE[state])}
      </p>
      {state !== null && state !== 'ready' && (
        <div className="ck-potato-adv-field">
          {state === 'signed_out' && (
            <button type="button" className="ck-btn ck-btn--secondary" disabled={busy} onClick={() => void setUp()}>
              {busy ? t('Waiting for sign-in…') : t('Set up')}
            </button>
          )}
          <button type="button" className="ck-btn ck-btn--secondary" disabled={busy} onClick={() => void check()}>
            {t('Check again')}
          </button>
        </div>
      )}
      {error && (
        <p className="ck-sub" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
