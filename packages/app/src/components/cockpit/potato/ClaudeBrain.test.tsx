// @vitest-environment jsdom
// The two Claude brains in the Model row: the tier picker, the key field for the API brain, and the plan brain's one plain line with Set up.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import type { ClaudePlanApi, PlanState } from '../../../lib/potato-claude';
import { AdvancedTab } from './AdvancedTab';
import { ClaudeBrain } from './ClaudeBrain';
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

const planApi = (states: PlanState[]): ClaudePlanApi & { signedIn: number } => {
  const api = {
    signedIn: 0,
    state: async () => states.shift() ?? 'ready',
    signIn: async () => {
      api.signedIn += 1;
    },
  };
  return api;
};

describe('Claude brains', () => {
  it('are two choices of the Model row, and picking one saves it', async () => {
    const transport = fakeBotSettingsTransport();
    await act(async () => root.render(<AdvancedTab bot={{ id: 'fish', name: 'Fish' }} transport={transport} defaultBrain="deepseek" />));
    await act(async () => {});
    const select = host.querySelector<HTMLSelectElement>('select[aria-labelledby="ck-adv-model"]')!;
    const labels = [...select.options].map((o) => o.textContent);
    expect(labels).toContain('Claude (API key)');
    expect(labels).toContain('Claude (my plan)');
    const set = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!;
    await act(async () => {
      set.call(select, 'anthropic');
      select.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect((await transport.options('fish')).brain).toBe('anthropic');
    // the panel offers the three tiers and the key field
    const tiers = host.querySelector<HTMLSelectElement>('select[aria-label="Claude model"]')!;
    expect([...tiers.options].map((o) => o.value)).toEqual(['', 'sonnet', 'haiku', 'opus']);
    await act(async () => {
      set.call(tiers, 'opus');
      tiers.dispatchEvent(new Event('change', { bubbles: true }));
    });
    expect((await transport.options('fish')).anthropicModel).toBe('opus');
    expect(host.textContent).toContain('pays Anthropic per message');
  });

  it('the plan brain shows one plain line, offers Set up only when signed out, and never shows a command', async () => {
    const api = planApi(['signed_out', 'ready']);
    await act(async () => root.render(<ClaudeBrain kind="anthropic_plan" model={null} defaultModel="" onModelChange={() => {}} api={api} />));
    await act(async () => {});
    expect(host.textContent).toContain('The Claude program is not signed in.');
    expect(host.textContent).not.toContain('Anthropic key');
    expect(host.textContent).not.toMatch(/claude (auth|login)|npm|npx/i);
    vi.useFakeTimers();
    await act(async () => {
      buttonByText(host, 'Set up')?.click();
    });
    expect(api.signedIn).toBe(1);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3100);
    });
    vi.useRealTimers();
    expect(host.textContent).toContain('Signed in. This helper uses your Claude plan.');
  });

  it('says plainly when the program is missing, and offers only Check again', async () => {
    await act(async () => root.render(<ClaudeBrain kind="anthropic_plan" model="haiku" onModelChange={() => {}} api={planApi(['missing'])} />));
    await act(async () => {});
    expect(host.textContent).toContain('The Claude program is not installed on this PC.');
    expect(host.textContent).not.toContain('Set up');
    expect(host.textContent).toContain('Check again');
  });
});
