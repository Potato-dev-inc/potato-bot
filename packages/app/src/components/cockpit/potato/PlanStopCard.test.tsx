// @vitest-environment jsdom
// The plan card: names the plan, offers only a choice that is really ready, and changes this one helper.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { PLAN_LIMIT, PLAN_SIGNED_OUT, fakePotatoTransport, type FakePotatoSeed, type FakePotatoTransport } from '../../../lib/potato';
import { fakeBotSettingsTransport, type FakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import type { ClaudePlanApi, PlanState } from '../../../lib/potato-claude';
import { PlanStopCard } from './PlanStopCard';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
let transport: FakePotatoTransport;
let settings: FakeBotSettingsTransport;
const onRetry = vi.fn();
const onOpen = vi.fn();
const signIn = vi.fn(async () => {});
let claudeState: PlanState;
const claudeApi: ClaudePlanApi = { state: async () => claudeState, signIn };

beforeEach(() => {
  vi.clearAllMocks();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.useRealTimers();
});

async function show(code: string, seed: FakePotatoSeed = {}) {
  transport = fakePotatoTransport({ state: { key: { set: true, last4: 'abcd' } }, ...seed });
  settings = fakeBotSettingsTransport();
  await act(async () => root.render(<PlanStopCard botId="fish" name="Fish" code={code} transport={transport} botSettings={settings} claudeApi={claudeApi} lastAsked="plan my day" onRetry={onRetry} onOpenBotSettings={onOpen} onChanged={() => {}} />));
  await act(async () => {});
}
const labels = () => [...host.querySelectorAll('button')].map((b) => b.textContent);
const press = (label: string) => act(async () => [...host.querySelectorAll('button')].find((b) => b.textContent === label)!.click());

describe('PlanStopCard', () => {
  it('Claude used up, OpenCode ready: names the plan, switches this helper only', async () => {
    claudeState = 'ready';
    await show(PLAN_LIMIT, { goPlan: { installed: true, source: 'opencode' } });
    expect(host.textContent).toContain('Your Claude plan is used up for now');
    expect(labels()).toEqual(['Switch to OpenCode Go', 'Try again', 'Use another model']);
    await press('Switch to OpenCode Go');
    expect(settings.calls).toEqual([{ method: 'setBrain', args: ['fish', 'go'] }]);
    expect(transport.calls.some((c) => c.method === 'settingsSet')).toBe(false);
    expect(host.textContent).toContain('Fish now thinks with OpenCode Go');
    await press('Try again');
    expect(onRetry).toHaveBeenCalledWith('plan my day');
  });

  it('the card sends nothing by itself; a failing OpenCode check switches nothing', async () => {
    claudeState = 'ready';
    await show(PLAN_LIMIT, { goPlan: { installed: true, source: 'opencode' }, goKeyCheck: () => {
      throw 'POTATO_KEY_CHECK: no';
    } });
    expect(transport.calls.some((c) => c.method === 'checkGoKey')).toBe(false);
    await press('Switch to OpenCode Go');
    expect(settings.calls).toEqual([]);
    expect(labels()).toEqual(['Try again', 'Set up another one']);
    await press('Set up another one');
    expect(onOpen).toHaveBeenCalledOnce();
  });

  it('a checked DeepSeek key is offered, and two fast Try again send once', async () => {
    claudeState = 'ready';
    await show(PLAN_LIMIT, { state: { key: { set: true, last4: 'abcd', checkedOk: true } } });
    expect(labels()).toContain('Switch to DeepSeek');
    onRetry.mockReturnValue(new Promise(() => {}));
    await press('Try again');
    await press('Try again');
    expect(onRetry).toHaveBeenCalledTimes(1);
  });

  it('Claude signed out: Sign in, then Try again once it is ready', async () => {
    vi.useFakeTimers();
    claudeState = 'signed_out';
    await show(PLAN_SIGNED_OUT);
    expect(host.textContent).toContain('Claude is signed out on this PC');
    expect(labels()).toEqual(['Sign in', 'Try again', 'Set up another one']);
    await press('Sign in');
    await press('Waiting for sign-in…');
    expect(signIn).toHaveBeenCalledOnce();
    claudeState = 'ready';
    await act(async () => vi.advanceTimersByTimeAsync(3100));
    expect(host.textContent).toContain('Signed in.');
    expect(labels()).toEqual(['Try again']);
  });
});
