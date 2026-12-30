// @vitest-environment jsdom
// The Model row lists an agent that runs in the bot's computer. Picking it saves the choice, shows the one-time set up, and the set up button asks the engine.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import { AdvancedTab } from './AdvancedTab';
import { buttonByText } from './test-helpers';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => []) }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const seed = { options: { acpAgents: [{ id: 'claude', label: 'Claude', setupDone: false }] } };

async function mount(transport: ReturnType<typeof fakeBotSettingsTransport>) {
  await act(async () => root.render(<AdvancedTab bot={{ id: 'fish', name: 'Fish' }} transport={transport} defaultBrain="deepseek" />));
  await act(async () => {});
}

describe('agent in its computer', () => {
  it('is a choice of the Model row, saves, and offers the set up once', async () => {
    const transport = fakeBotSettingsTransport(seed);
    await mount(transport);
    const select = host.querySelector<HTMLSelectElement>('select[aria-labelledby="ck-adv-model"]')!;
    expect([...select.options].map((o) => o.textContent)).toContain('Claude in its computer');
    expect(host.textContent).not.toContain('Set up in its computer');
    const set = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!;
    await act(async () => {
      set.call(select, 'acp:claude');
      select.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect(transport.calls.some((c) => c.method === 'setAcpBrain' && c.args[1] === 'claude')).toBe(true);
    expect(host.textContent).toContain('only the bot');
    await act(async () => buttonByText(host, 'Set up in its computer')?.click());
    await act(async () => {});
    expect(transport.calls.some((c) => c.method === 'setupAcpBrain' && c.args[0] === 'claude')).toBe(true);
    expect(host.textContent).not.toContain('Set up in its computer');
  });
});
