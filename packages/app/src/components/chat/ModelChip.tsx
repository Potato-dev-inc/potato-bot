// The model of a chat session as one pill: Small / Medium / Large, and the exact model names under "Advanced". Which exact model
// stands for a size comes from the backend (`acp_models_list`), the same table the phone uses. A pick changes the live session and,
// when the chat belongs to a bot, is saved as that bot's model for new chats. A saved model the agent no longer offers is said
// plainly, never swapped.
import { t } from '../../lib/i18n';
import { useEffect, useState } from 'react';
import { errorSentence, type AcpChatApi, type ModelChipData, type ModelSize } from '../../lib/acpChat';

export const SIZE_WORDS: Record<ModelSize, string> = { small: 'Small', medium: 'Medium', large: 'Large' };
const SIZES: ModelSize[] = ['small', 'medium', 'large'];

type Api = Pick<AcpChatApi, 'models' | 'setConfig' | 'saveBotModel'>;

export function ModelChip({ paneId, agent, optionId, current, botId, disabled, api }: { paneId: string; agent: string; optionId: string; current: string; botId?: string | null; disabled: boolean; api: Api }) {
  const [data, setData] = useState<ModelChipData | null>(null);
  const [advanced, setAdvanced] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The agent reports a new model (a pick, a restart): ask again so the sizes follow.
  useEffect(() => {
    let live = true;
    api.models?.(agent, paneId, botId ?? null).then((d) => live && setData(d)).catch(() => undefined);
    return () => {
      live = false;
    };
  }, [api, agent, paneId, botId, current]);

  if (!data || !data.models || data.models.length < 2) return null;
  const models = data.models;
  const size = models.find((m) => m.value === current)?.size ?? 'other';
  const pick = (value: string) => {
    setError(null);
    api
      .setConfig(paneId, optionId, value)
      .then(() => (botId && api.saveBotModel ? api.saveBotModel(botId, agent, value) : undefined))
      .catch((e: unknown) => setError(errorSentence(e)));
  };
  const bySize = (s: string) => data.sizes?.[s as ModelSize]?.value;
  return (
    <div className="ck-acp-model" data-testid="acp-model-chip">
      <select
        className="ck-acp-chip"
        aria-label={t('Model size')}
        title={t('Model size')}
        value={size === 'other' ? current : size}
        disabled={disabled}
        onChange={(e) => {
          const value = bySize(e.target.value);
          if (value) pick(value);
        }}
      >
        {size === 'other' && (
          <option value={current} disabled>
            {t('Other')}
          </option>
        )}
        {SIZES.map((s) => (
          <option key={s} value={s} disabled={!bySize(s)}>
            {t(SIZE_WORDS[s])}
          </option>
        ))}
      </select>
      <button type="button" className="ck-acp-chip" aria-expanded={advanced} onClick={() => setAdvanced((v) => !v)}>
        {t('Advanced')}
      </button>
      {advanced && (
        <select className="ck-acp-chip" aria-label={t('Exact model')} title={t('Exact model')} value={current} disabled={disabled} onChange={(e) => pick(e.target.value)}>
          {models.map((m) => (
            <option key={m.value} value={m.value}>
              {m.name}
              {m.size === 'other' ? ' (other)' : ''}
            </option>
          ))}
        </select>
      )}
      {(data.notice || error) && (
        <p className="ck-acp-chips-note" role="alert">
          {error ?? data.notice}
        </p>
      )}
    </div>
  );
}
