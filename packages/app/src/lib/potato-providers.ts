// The AI providers an agent in the sandbox can use (Settings > Potato Bot > Models). The names mirror
// src-tauri/src/commands/potato_providers.rs and potato/providers.rs. Only the owner, on this computer, reaches these; the bot has no
// tool for them. The key is set through the credential-store field under `providerKeyName(id)` and is never returned.
import { invoke } from '@tauri-apps/api/core';
import type { RelayKeyName } from './secrets';
import { localized } from './i18n';

export type ProviderKind = 'openai' | 'anthropic';

export interface Provider {
  id: string;
  name: string;
  kind: ProviderKind;
  baseUrl: string;
  model: string;
  addedAt: number;
}

export type ProviderInput = Pick<Provider, 'name' | 'kind' | 'baseUrl' | 'model'>;

/** What the Test button shows: a few fixed words, never the provider's own text. */
export interface ProbeResult {
  ok: boolean;
  status: number;
  message: string;
}

export interface ProvidersTransport {
  list(): Promise<Provider[]>;
  /** Rejects with `POTATO_PROVIDER_INVALID: <plain sentence>` for an address that is not allowed. */
  add(input: ProviderInput): Promise<Provider>;
  /** Removes the provider and its key. */
  remove(id: string): Promise<void>;
  test(id: string): Promise<ProbeResult>;
}

export const tauriProvidersTransport: ProvidersTransport = {
  list: () => invoke<Provider[]>('potato_providers_list'),
  add: (input) => invoke<Provider>('potato_providers_add', { input }),
  remove: (id) => invoke<void>('potato_providers_remove', { id }),
  test: (id) => invoke<ProbeResult>('potato_providers_test', { id }),
};

export const providerKeyName = (id: string): RelayKeyName => `potato_relay_key_${id}`;

export const PROVIDERS_COPY = localized({
  title: 'AI providers for agents',
  line: 'Add a provider so an agent in the sandbox can use its models. The key stays on this PC and is never sent into the sandbox: the agent only gets a code that works for one turn.',
  none: 'No providers yet.',
  openai: 'OpenAI style',
  anthropic: 'Anthropic style',
  add: 'Add provider',
  test: 'Test',
  remove: 'Remove',
  confirm: 'Remove it and its key',
  keep: 'Keep',
  local: 'Models on this PC (Ollama, LM Studio) are not supported here yet. The address must be a public https address.',
});
