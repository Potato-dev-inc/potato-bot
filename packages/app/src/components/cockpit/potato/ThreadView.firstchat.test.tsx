// @vitest-environment jsdom
// The first chat of a helper (what it thinks with, no tone buttons, "Still thinking") and the lines for a model that
// does not answer.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakePotatoTransport, type PotatoBotView, type PotatoMessage, type PotatoSettings } from '../../../lib/potato';
import { fakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import { stepText, type WorkStepView } from '../../../lib/potato-work';
import { bot, msg, you } from './test-helpers';
import { ThreadView } from './ThreadView';
import { SLOW_AFTER_MS } from './TypingRow';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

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
  vi.useRealTimers();
});

const show = (over: Partial<PotatoBotView>, messages: PotatoMessage[], transport = fakePotatoTransport()) =>
  act(async () =>
    root.render(<ThreadView bot={bot(over)} messages={messages} settings={SETTINGS} avatar="bit" agentLabel="Claude" transport={transport} onOpenSettings={() => {}} onNotify={() => {}} onChanged={() => {}} />),
  );

const SETTINGS: PotatoSettings = { v: 1, brain: 'deepseek', defaultPersona: 'fish', dailyLimitCents: 50 };
const answer = msg({ text: 'Sure.', from: { kind: 'bot', name: 'Fish' } });
const retry: WorkStepView = { id: 'r', tool: 'retry', status: 'retry', startedMs: 1, endedMs: null, log: [] };

describe('the first chat', () => {
  it('says what it thinks with and hides the tone buttons until the first answer', async () => {
    await show({}, [you('hi')]);
    expect(host.querySelector('.ck-potato-brain')!.textContent).toContain('Thinks with DeepSeek');
    expect(host.querySelector('.ck-potato-head [role="tab"]')).toBeNull();
    await show({}, [you('hi'), answer]);
    expect(host.querySelector('.ck-potato-brain')!.textContent).not.toContain('Thinks with');
    expect(host.querySelector('.ck-potato-head [role="tab"]')).not.toBeNull();
  });

  it('says "Still thinking" after 15 seconds', async () => {
    vi.useFakeTimers();
    await show({ typing: true }, [you('hi')]);
    expect(host.textContent).not.toContain('Still thinking');
    await act(async () => vi.advanceTimersByTimeAsync(SLOW_AFTER_MS + 10));
    expect(host.textContent).toContain('Still thinking');
  });
});

describe('a model that does not answer', () => {
  it('Try again asks with the same line; Continue after a stopped job asks the same way', async () => {
    const press = (label: string) => act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === label)!.click());
    const transport = fakePotatoTransport({ bots: [bot()], messages: { fish: [you('hi')] } });
    const used = () => transport.calls.filter((c) => c.method === 'send' || c.method === 'retry').map((c) => [c.method, ...c.args]);
    await show({ lastError: 'PROVIDER_DOWN' }, [you('hi')], transport);
    await press('Try again');
    expect(used()).toEqual([['retry', 'fish']]);
    await show({ lastError: 'JOB_STOPPED' }, [you('hi')], transport);
    await press('Continue');
    expect(used()).toEqual([['retry', 'fish'], ['retry', 'fish']]);
  });

  it('counts the try when the app sends the numbers, and says the plain line when it does not', () => {
    expect(stepText({ ...retry, attempt: 2, attempts: 4 })).toBe('Model not answering. Retry 2 of 4.');
    expect(stepText(retry)).toBe('Model stopped answering, retrying');
  });

  it('ends with the count and Try again', async () => {
    const work = { startedMs: 1, failed: true, steps: [{ ...retry, status: 'error' as const, attempt: 4, attempts: 4 }] };
    await show({ lastError: 'PROVIDER_DOWN', work }, [you('hi')]);
    expect(host.textContent).toContain('No answer after 4 retries The model may be down or too busy. Your message is kept.');
    expect([...host.querySelectorAll('button')].map((b) => b.textContent)).toContain('Try again');
  });
});

describe('the model menu', () => {
  it('says the same states as the welcome, and what is not there yet', async () => {
    const transport = fakePotatoTransport({ goPlan: { installed: true, source: 'opencode' } });
    await act(async () =>
      root.render(
        <ThreadView bot={bot()} messages={[]} settings={SETTINGS} avatar="bit" agentLabel="Claude" transport={transport} botSettingsTransport={fakeBotSettingsTransport()} claudePlanApi={{ state: async () => 'ready', signIn: async () => {} }} onOpenSettings={() => {}} onNotify={() => {}} onChanged={() => {}} />,
      ),
    );
    await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-model-btn')!.click());
    await act(async () => {});
    const row = (name: string) => [...host.querySelectorAll('.ck-potato-model-row')].find((r) => r.querySelector('.ck-potato-model-rowname')!.textContent === name)!;
    expect(row('Claude (my plan)').textContent).toContain('Ready');
    expect(row('ChatGPT').textContent).toContain('Not yet');
    // no invented row: Agy is listed only as the engine says it stands
    expect(host.textContent).not.toContain('Labs');
    expect(row('ChatGPT').getAttribute('aria-disabled')).toBe('true');
    expect(transport.calls.some((c) => c.method === 'checkGoKey')).toBe(false);
  });
});
