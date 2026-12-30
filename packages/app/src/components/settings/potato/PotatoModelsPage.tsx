// Settings > Potato Bot > Models and fallbacks (a sub-page). The talk brain choice (moved here from the Potato Bot page,
// the same control) and the ordered fallback list: when the talk brain is out of balance or not answering, the next
// brain in the list is tried for that message. Keys are not here: each brain keeps its own (the keychain, or its sign-in).
import { useEffect, useState } from 'react';
import { brainWords, type BrainWords } from '../../../lib/potato-brains';
import { tauriClaudePlanApi, type ClaudePlanApi } from '../../../lib/potato-claude';
import { brainLabel, plainError, type BrainKind, type PotatoSettings, type PotatoTransport } from '../../../lib/potato';
import { GO_DEFAULT_MODEL, GO_MODELS, GO_REGION_HINT } from '../../../lib/potato-go-models';
import { localized, t } from '../../../lib/i18n';
import { ApiKeyField } from '../ApiKeyField';
import { GoKeyField } from './GoKeyField';
import { ClaudeBrain } from '../../cockpit/potato/ClaudeBrain';
import { ProvidersSection } from './ProvidersSection';
import type { ProvidersTransport } from '../../../lib/potato-providers';
import type { SecretsApi } from '../../../lib/secrets';
import { Btn, FieldInput, FieldSelect, Note, SettingBlock, SettingRow } from '../settings-ui';
import { usePotatoSettings } from './usePotatoSettings';

/** What the talk brain does and costs, under its name. */
export const BRAIN_NOTE: Record<BrainKind, string> = localized({
  deepseek: 'Pays DeepSeek per message. Usually cents a day.',
  go: 'Uses your OpenCode Go key, or the sign-in OpenCode already has on this computer.',
  agents: 'An agent on this PC with its own tools, in a chat or a terminal: Claude, Codex, OpenCode and so on. Pick it on the helper.',
  custom: 'Any OpenAI-compatible API endpoint: OpenAI, OpenRouter, a local server, or another provider. You pay that provider.',
  acp: "An agent that runs inside the helper's computer and uses only the helper's tools. Pick it on the helper.",
  anthropic: 'Claude with your own Anthropic API key. You pay Anthropic per message.',
  anthropic_plan: 'Claude on your own plan, through the Claude program already signed in on this PC. No key.',
});
const BRAINS: BrainKind[] = ['deepseek', 'go', 'anthropic', 'anthropic_plan', 'custom', 'agents'];
/** The brains that can be a fallback: the ones that run a model. "Through my agents" runs no brain of its own. */
const FALLBACK_BRAINS: BrainKind[] = ['deepseek', 'go'];

/** The list with the brain at `from` moved to `to` (the other brains keep their order). Out of range: the same list. */
export function moveBrain(list: BrainKind[], from: number, to: number): BrainKind[] {
  if (from < 0 || to < 0 || from >= list.length || to >= list.length || from === to) return [...list];
  const next = [...list];
  const [kind] = next.splice(from, 1);
  next.splice(to, 0, kind);
  return next;
}

type Message = { ok: boolean; text: string } | null;

export function ModelsPage({ transport, providers, secrets, claudeApi = tauriClaudePlanApi }: { transport: PotatoTransport; providers?: ProvidersTransport; secrets?: SecretsApi; claudeApi?: ClaudePlanApi }) {
  const { settings, failed, save } = usePotatoSettings(transport);
  const [message, setMessage] = useState<Message>(null);
  const [pick, setPick] = useState<BrainKind | ''>('');
  const [words, setWords] = useState<BrainWords>({});
  useEffect(() => {
    let live = true;
    void brainWords(transport, claudeApi).then((w) => live && setWords(w));
    return () => {
      live = false;
    };
  }, [transport, claudeApi]);

  if (!settings) {
    return failed ? <Note role="alert">{failed}</Note> : <span className="pot-sub-loading" aria-busy="true">{t('Loading…')}</span>;
  }

  const brain = settings.brain;
  const fallbacks = settings.fallbacks ?? [];
  const off = brain === 'agents';
  const addable = FALLBACK_BRAINS.filter((kind) => kind !== brain && !fallbacks.includes(kind));

  const write = async (change: Partial<PotatoSettings>, done: string) => {
    setMessage(null);
    try {
      await save(change);
      setMessage({ ok: true, text: done });
    } catch (error) {
      setMessage({ ok: false, text: plainError(error, t('Could not save that.')) });
    }
  };

  const move = (index: number, to: number) => void write({ fallbacks: moveBrain(fallbacks, index, to) }, t('Order saved.'));

  return (
    <div className="pot-models">
      <SettingRow label={t('Talk brain')} description={BRAIN_NOTE[brain]}>
        <FieldSelect
          aria-label={t('Talk brain')}
          value={brain}
          onChange={(e) => void write({ brain: e.target.value as BrainKind }, t('Saved.'))}
        >
          {BRAINS.map((kind) => (
            <option key={kind} value={kind}>
              {words[kind] ? `${brainLabel(kind)} · ${words[kind]}` : brainLabel(kind)}
            </option>
          ))}
          <option disabled>{`Agy · ${t('Pick it on the helper')}`}</option>
          <option disabled>{`ChatGPT · ${t('Not yet')}`}</option>
        </FieldSelect>
      </SettingRow>

      {brain === 'custom' && (
        <SettingBlock
          label={t('My provider')}
          description={t("An OpenAI-compatible endpoint (ending in /v1 is usual). The key is kept in your system keychain and only the helper's brain sees it.")}
        >
          <SettingRow label={t('Base URL')}>
            <FieldInput
              aria-label={t('Provider base URL')}
              defaultValue={settings.custom?.baseUrl ?? ''}
              placeholder="https://api.openai.com/v1"
              onBlur={(e) => void write({ custom: { baseUrl: e.target.value.trim(), model: settings.custom?.model ?? '' } }, t('Saved.'))}
            />
          </SettingRow>
          <SettingRow label={t('Model')}>
            <FieldInput
              aria-label={t('Provider model')}
              defaultValue={settings.custom?.model ?? ''}
              placeholder="gpt-4.1"
              onBlur={(e) => void write({ custom: { baseUrl: settings.custom?.baseUrl ?? '', model: e.target.value.trim() } }, t('Saved.'))}
            />
          </SettingRow>
          <ApiKeyField label={t('Provider key')} name="potato_provider_key" placeholder={t('The key for that provider')} onSaved={() => void write({}, t('Saved.'))} />
        </SettingBlock>
      )}

      {(brain === 'anthropic' || brain === 'anthropic_plan') && (
        <SettingBlock label={brainLabel(brain)} description={t('A helper can pick its own Claude model on its Advanced tab.')}>
          <ClaudeBrain kind={brain} model={settings.anthropicModel || 'sonnet'} onModelChange={(model) => void write({ anthropicModel: model ?? '' }, t('Saved.'))} onKeySaved={() => void write({}, t('Saved.'))} />
        </SettingBlock>
      )}

      {brain === 'go' && (
        <SettingBlock label="OpenCode Go" description={t("Your Go plan key is kept in your system keychain and only the helper's brain sees it. A helper can pick its own model on its Settings tab.")}>
          <SettingRow label={t('Model')}>
            <FieldSelect aria-label={t('Go model')} value={settings.goModel ?? ''} onChange={(e) => void write({ goModel: e.target.value }, t('Saved.'))}>
              <option value="">{t('Default ({model})', { model: GO_DEFAULT_MODEL })}</option>
              {settings.goModel && !GO_MODELS.some((m) => m.id === settings.goModel) && <option value={settings.goModel}>{settings.goModel}</option>}
              {GO_MODELS.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                </option>
              ))}
            </FieldSelect>
          </SettingRow>
          <p className="ck-sub">{GO_REGION_HINT()}</p>
          <GoKeyField transport={transport} />
        </SettingBlock>
      )}

      <ProvidersSection transport={providers} secrets={secrets} />

      <SettingBlock
        label={t('Fallbacks')}
        description={t('If the talk brain is busy, out of balance or not answering, the next brain in this list is tried for that message, in order. Each new run starts on the talk brain again. Each brain keeps its own key or sign-in.')}
      >
        {off && <Note>{t('Fallbacks do not apply to Through my agents.')}</Note>}
        {fallbacks.length === 0 ? (
          <span className="pot-sub-empty">{t('None yet. If the talk brain fails, you will see the error.')}</span>
        ) : (
          <ol className="pot-fb-list" aria-label={t('Fallback brains, in order')}>
            {fallbacks.map((kind, index) => (
              <li key={kind} className="pot-fb-item">
                <span className="pot-fb-name">
                  <span className="pot-fb-index">{index + 1}.</span> {brainLabel(kind)}
                </span>
                <span className="pot-fb-actions">
                  <Btn small disabled={off || index === 0} aria-label={t('Move {brain} up', { brain: brainLabel(kind) })} onClick={() => move(index, index - 1)}>
                    {t('Up')}
                  </Btn>
                  <Btn small disabled={off || index === fallbacks.length - 1} aria-label={t('Move {brain} down', { brain: brainLabel(kind) })} onClick={() => move(index, index + 1)}>
                    {t('Down')}
                  </Btn>
                  <Btn
                    small
                    disabled={off}
                    aria-label={t('Remove {brain}', { brain: brainLabel(kind) })}
                    onClick={() => void write({ fallbacks: fallbacks.filter((k) => k !== kind) }, t('Removed.'))}
                  >
                    {t('Remove')}
                  </Btn>
                </span>
              </li>
            ))}
          </ol>
        )}
        {addable.length > 0 && !off && (
          <div className="pot-fb-add">
            <FieldSelect aria-label={t('Add a fallback')} value={pick} onChange={(e) => setPick(e.target.value as BrainKind | '')}>
              <option value="">{t('Choose a brain')}</option>
              {addable.map((kind) => (
                <option key={kind} value={kind}>
                  {brainLabel(kind)}
                </option>
              ))}
            </FieldSelect>
            <Btn
              disabled={pick === ''}
              onClick={() => {
                if (pick === '') return;
                setPick('');
                void write({ fallbacks: [...fallbacks, pick] }, t('Added.'));
              }}
            >
              {t('Add')}
            </Btn>
          </div>
        )}
        {!off && addable.length === 0 && fallbacks.length > 0 && <span className="pot-sub-empty">{t('Every other brain is in the list.')}</span>}
        {message && <Note role={message.ok ? 'status' : 'alert'}>{message.text}</Note>}
      </SettingBlock>
    </div>
  );
}
