// Settings > Potato Bot > Models: the AI providers an agent in the sandbox can use. A provider is a name, a type (OpenAI style or
// Anthropic style), an https address and a model; its key is set in the field on its row and stays on this PC (the agent gets a
// one-turn code, never the key). Nothing here reads a key back: the field shows it masked.
import { useCallback, useEffect, useState } from 'react';
import { t } from '../../../lib/i18n';
import { agentErrorText } from '../../../lib/potato-agents';
import { PROVIDERS_COPY, providerKeyName, tauriProvidersTransport, type Provider, type ProviderKind, type ProvidersTransport } from '../../../lib/potato-providers';
import type { SecretsApi } from '../../../lib/secrets';
import { ApiKeyField } from '../ApiKeyField';
import { Btn, FieldInput, FieldSelect, Note, SettingBlock } from '../settings-ui';

const EMPTY = { name: '', kind: 'openai' as ProviderKind, baseUrl: '', model: '' };

export function ProvidersSection({ transport = tauriProvidersTransport, secrets }: { transport?: ProvidersTransport; secrets?: SecretsApi }) {
  const [list, setList] = useState<Provider[] | null>(null);
  const [form, setForm] = useState(EMPTY);
  const [error, setError] = useState<string | null>(null);
  const [results, setResults] = useState<Record<string, string>>({});
  const [confirming, setConfirming] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setList(await transport.list());
    } catch {
      setList([]);
    }
  }, [transport]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const ready = form.name.trim() !== '' && form.baseUrl.trim() !== '' && form.model.trim() !== '';

  const add = async () => {
    setBusy(true);
    setError(null);
    try {
      await transport.add({ ...form, name: form.name.trim(), baseUrl: form.baseUrl.trim(), model: form.model.trim() });
      setForm(EMPTY);
      await refresh();
    } catch (cause) {
      setError(agentErrorText(cause, t('Could not add that provider.')));
    } finally {
      setBusy(false);
    }
  };

  const test = async (id: string) => {
    setResults((r) => ({ ...r, [id]: t('Testing…') }));
    try {
      const result = await transport.test(id);
      setResults((r) => ({ ...r, [id]: result.message }));
    } catch {
      setResults((r) => ({ ...r, [id]: t('Could not reach it') }));
    }
  };

  const remove = async (id: string) => {
    setConfirming(null);
    setError(null);
    try {
      await transport.remove(id);
      await refresh();
    } catch (cause) {
      setError(agentErrorText(cause, t('Could not remove that provider.')));
    }
  };

  return (
    <SettingBlock label={PROVIDERS_COPY.title} description={PROVIDERS_COPY.line}>
      {list && list.length === 0 && <span className="pot-sub-empty">{PROVIDERS_COPY.none}</span>}
      {list && list.length > 0 && (
        <ul className="pot-provider-list" aria-label={PROVIDERS_COPY.title}>
          {list.map((p) => (
            <li key={p.id} className="pot-provider-item">
              <strong>{p.name}</strong>{' '}
              <span className="pot-sub-empty">
                {PROVIDERS_COPY[p.kind]} · {p.baseUrl} · {p.model}
              </span>
              <ApiKeyField label={t('{name} key', { name: p.name })} name={providerKeyName(p.id)} placeholder={t('The key for that provider')} api={secrets} />
              <span className="pot-fb-actions">
                <Btn small aria-label={t('Test {name}', { name: p.name })} onClick={() => void test(p.id)}>
                  {PROVIDERS_COPY.test}
                </Btn>
                {confirming === p.id ? (
                  <>
                    <Btn small aria-label={t('Confirm removing {name}', { name: p.name })} onClick={() => void remove(p.id)}>
                      {PROVIDERS_COPY.confirm}
                    </Btn>
                    <Btn small onClick={() => setConfirming(null)}>
                      {PROVIDERS_COPY.keep}
                    </Btn>
                  </>
                ) : (
                  <Btn small aria-label={t('Remove {name}', { name: p.name })} onClick={() => setConfirming(p.id)}>
                    {PROVIDERS_COPY.remove}
                  </Btn>
                )}
              </span>
              {results[p.id] && <Note role="status">{results[p.id]}</Note>}
            </li>
          ))}
        </ul>
      )}
      <div className="pot-provider-add">
        <FieldInput aria-label={t('New provider name')} placeholder={t('Name, for example My OpenRouter')} value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
        <FieldSelect aria-label={t('New provider type')} value={form.kind} onChange={(e) => setForm({ ...form, kind: e.target.value as ProviderKind })}>
          <option value="openai">{PROVIDERS_COPY.openai}</option>
          <option value="anthropic">{PROVIDERS_COPY.anthropic}</option>
        </FieldSelect>
        <FieldInput aria-label={t('New provider address')} placeholder="https://openrouter.ai/api/v1" value={form.baseUrl} onChange={(e) => setForm({ ...form, baseUrl: e.target.value })} />
        <FieldInput aria-label={t('New provider model')} placeholder={t('Model, for example vendor/model')} value={form.model} onChange={(e) => setForm({ ...form, model: e.target.value })} />
        <Btn disabled={busy || !ready} onClick={() => void add()}>
          {PROVIDERS_COPY.add}
        </Btn>
      </div>
      <Note>{PROVIDERS_COPY.local}</Note>
      {error && <Note role="alert">{error}</Note>}
    </SettingBlock>
  );
}
