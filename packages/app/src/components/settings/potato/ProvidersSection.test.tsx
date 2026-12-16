// @vitest-environment jsdom
// Screen level: Settings > Potato Bot > Models shows the AI providers an agent in the sandbox can use. Adding one goes through the real
// section inside the Models page: it is listed, its key is set in its own field under its own name and then shows masked only, Test shows
// "Works", an address that is not allowed gets a plain sentence, and Remove asks first. The key is in no page text and no call but the
// credential-store one.
import { act, type ReactNode } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { fakePotatoTransport, type PotatoSettings } from '../../../lib/potato';
import type { Provider, ProvidersTransport } from '../../../lib/potato-providers';
import type { SecretsApi } from '../../../lib/secrets';
import { blur, buttonByText, byLabel, click, hasText, pickOption, settle, typeInto } from '../test-utils';
import { ModelsPage } from './PotatoModelsPage';

const KEY = ['sk', 'fake', 'relay', '1234'].join('-');

let host: HTMLElement | null = null;
let unmount: (() => Promise<void>) | null = null;

async function mountPage(node: ReactNode): Promise<HTMLElement> {
  host = document.createElement('div');
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => root.render(node));
  await settle(6);
  unmount = async () => {
    await act(async () => root.unmount());
    host?.remove();
  };
  return host;
}

afterEach(async () => {
  await unmount?.();
  unmount = null;
  host = null;
});

function rig() {
  const list: Provider[] = [];
  const calls: string[] = [];
  const stored: Record<string, string> = {};
  const providers: ProvidersTransport = {
    list: async () => [...list],
    add: async (input) => {
      calls.push(`add:${input.name}:${input.kind}:${input.baseUrl}:${input.model}`);
      if (input.baseUrl.startsWith('http://')) throw new Error('POTATO_PROVIDER_INVALID: That address is not allowed: it must start with https://');
      const provider: Provider = { id: 'pv_0a1b2c3d', ...input, addedAt: 1 };
      list.push(provider);
      return provider;
    },
    remove: async (id) => {
      calls.push(`remove:${id}`);
      list.splice(0, list.length);
      delete stored[`potato_relay_key_${id}`];
    },
    test: async (id) => {
      calls.push(`test:${id}`);
      return { ok: true, status: 200, message: 'Works' };
    },
  };
  const secrets: SecretsApi = {
    storageInfo: async () => ({ secure: true, label: 'Windows Credential Manager' }),
    getMasked: async (name) => (stored[name] ? { set: true, last4: stored[name].slice(-4) } : { set: false, last4: null }),
    set: async (name, value) => {
      calls.push(`set:${name}`);
      stored[name] = value;
    },
    remove: async (name) => {
      delete stored[name];
    },
  };
  return { providers, secrets, calls, list };
}

const settings = { v: 1, brain: 'deepseek', defaultPersona: 'fish', dailyLimitCents: 50, fallbacks: [] } as PotatoSettings;

describe('Settings > Potato Bot > Models > AI providers for agents', () => {
  it('adds a provider, sets its key under its own name, shows the key masked, tests it and removes it after a confirm', async () => {
    const { providers, secrets, calls } = rig();
    const root = await mountPage(<ModelsPage transport={fakePotatoTransport({ state: { settings } })} providers={providers} secrets={secrets} />);
    expect(hasText(root, 'No providers yet.')).toBe(true);
    expect(hasText(root, 'never sent into the sandbox')).toBe(true);

    await typeInto(byLabel<HTMLInputElement>(root, 'New provider name')!, 'Fake AI');
    await pickOption(byLabel<HTMLSelectElement>(root, 'New provider type')!, 'anthropic');
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider address')!, 'https://fake.example.com/v1');
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider model')!, 'fake-1');
    await click(buttonByText(root, 'Add provider'));
    await settle(6);
    expect(calls).toContain('add:Fake AI:anthropic:https://fake.example.com/v1:fake-1');
    expect(hasText(root, 'Fake AI')).toBe(true);
    expect(hasText(root, 'Anthropic style')).toBe(true);
    expect(byLabel<HTMLInputElement>(root, 'New provider name')!.value).toBe('');

    const field = byLabel<HTMLInputElement>(root, 'Fake AI key')!;
    expect(field.type).toBe('password');
    await typeInto(field, KEY);
    await blur(field);
    await settle(6);
    expect(calls).toContain('set:potato_relay_key_pv_0a1b2c3d');
    expect(root.textContent).toContain('•••• 1234');
    expect(root.innerHTML).not.toContain(KEY);
    expect(byLabel(root, 'Fake AI key')).toBeNull();

    await click(byLabel(root, 'Test Fake AI'));
    await settle(6);
    expect(calls).toContain('test:pv_0a1b2c3d');
    expect(hasText(root, 'Works')).toBe(true);

    await click(byLabel(root, 'Remove Fake AI'));
    expect(calls.some((c) => c.startsWith('remove:'))).toBe(false);
    expect(hasText(root, 'Remove it and its key')).toBe(true);
    await click(byLabel(root, 'Confirm removing Fake AI'));
    await settle(6);
    expect(calls).toContain('remove:pv_0a1b2c3d');
    expect(hasText(root, 'No providers yet.')).toBe(true);
  });

  it('an address that is not allowed gets one plain sentence and adds nothing', async () => {
    const { providers, secrets, list } = rig();
    const root = await mountPage(<ModelsPage transport={fakePotatoTransport({ state: { settings } })} providers={providers} secrets={secrets} />);
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider name')!, 'Local');
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider address')!, 'http://localhost:11434/v1');
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider model')!, 'llama');
    await click(buttonByText(root, 'Add provider'));
    await settle(6);
    expect(root.querySelector('[role="alert"]')?.textContent).toBe('That address is not allowed: it must start with https://');
    expect(list).toHaveLength(0);
  });

  it('the Add button waits for a name, an address and a model', async () => {
    const { providers, secrets } = rig();
    const root = await mountPage(<ModelsPage transport={fakePotatoTransport({ state: { settings } })} providers={providers} secrets={secrets} />);
    expect(buttonByText(root, 'Add provider')!.disabled).toBe(true);
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider name')!, 'x');
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider address')!, 'https://x.example.com');
    expect(buttonByText(root, 'Add provider')!.disabled).toBe(true);
    await typeInto(byLabel<HTMLInputElement>(root, 'New provider model')!, 'm');
    expect(buttonByText(root, 'Add provider')!.disabled).toBe(false);
  });
});
