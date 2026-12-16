// @vitest-environment jsdom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { describe, it, expect, vi } from 'vitest';
import { AcpConfigChips } from './AcpConfigChips';
import type { AcpChatState, ModelChipData } from '../../lib/acpChat';

const data: ModelChipData = {
  agent: 'claude',
  models: [
    { value: 'haiku', name: 'Haiku', size: 'small' },
    { value: 'sonnet', name: 'Sonnet', size: 'medium' },
    { value: 'opus', name: 'Opus', size: 'large' },
  ],
  current: 'sonnet',
  saved: null,
  size: 'medium',
  sizes: { small: { value: 'haiku', name: 'Haiku' }, medium: { value: 'sonnet', name: 'Sonnet' }, large: { value: 'opus', name: 'Opus' } },
  notice: null,
};
const state = {
  agent: 'claude',
  turnInFlight: false,
  closed: false,
  choiceWarnings: ['This bot\'s saved model \'old\' isn\'t available in Claude any more. Claude is using its own model.'],
  configOptions: [{ id: 'model', name: 'Model', category: 'model', type: 'select', currentValue: 'sonnet', options: data.models!.map((m) => ({ value: m.value, name: m.name })) }],
} as unknown as AcpChatState;

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const flush = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });
const choose = (el: HTMLSelectElement, value: string) => {
  Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(el, value);
  el.dispatchEvent(new Event('change', { bubbles: true }));
};

describe('the model pill in the chat header', () => {
  it('shows sizes, saves a picked size for the bot, reaches exact names under Advanced and shows a notice', async () => {
    const api = {
      models: vi.fn().mockResolvedValue(data),
      setConfig: vi.fn().mockResolvedValue(state),
      saveBotModel: vi.fn().mockResolvedValue(undefined),
    };
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    await act(async () => root.render(<AcpConfigChips paneId="p1" state={state} botId="b1" api={api} />));
    await flush();
    const size = host.querySelector('select[aria-label="Model size"]') as HTMLSelectElement;
    expect(size.value).toBe('medium');
    expect(host.querySelector('[role="alert"]')!.textContent).toContain('saved model');
    expect(host.querySelector('select[aria-label="Exact model"]')).toBeNull();
    await act(async () => choose(size, 'large'));
    await flush();
    expect(api.setConfig).toHaveBeenCalledWith('p1', 'model', 'opus');
    expect(api.saveBotModel).toHaveBeenCalledWith('b1', 'claude', 'opus');
    const advanced = Array.from(host.querySelectorAll('button')).find((b) => b.textContent === 'Advanced')!;
    await act(async () => advanced.click());
    const exact = host.querySelector('select[aria-label="Exact model"]') as HTMLSelectElement;
    expect(Array.from(exact.options).map((o) => o.textContent)).toEqual(['Haiku', 'Sonnet', 'Opus']);
    await act(async () => root.unmount());
  });
});
