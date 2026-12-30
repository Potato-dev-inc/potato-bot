// @vitest-environment jsdom
// The first run: each state of each subscription, no tick before a real answer, the key path, and only the brain changing.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakePotatoTransport, type FakePotatoSeed, type FakePotatoTransport } from '../../../lib/potato';
import { CHECK_TIMEOUT_MS } from '../../../lib/potato-brains';
import type { ClaudePlanApi, PlanState } from '../../../lib/potato-claude';
import type { SecretsApi } from '../../../lib/secrets';
import { Welcome } from './Welcome';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
const onNewBot = vi.fn();
const onChanged = vi.fn();
let transport: FakePotatoTransport;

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

const claude = (state: PlanState | (() => Promise<PlanState>), signIn = vi.fn(async () => {})): ClaudePlanApi => ({
  state: typeof state === 'function' ? state : async () => state,
  signIn,
});
const secrets = (secure = true) => ({ storageInfo: vi.fn(async () => ({ secure, label: 'Keychain' })), getMasked: vi.fn(), set: vi.fn(async () => {}), remove: vi.fn() }) satisfies SecretsApi;

async function show(seed: FakePotatoSeed = {}, api: ClaudePlanApi = claude('missing'), keys: SecretsApi = secrets(), tune?: (t: FakePotatoTransport) => void) {
  transport = fakePotatoTransport({ bots: [], ...seed, state: { key: { set: false, last4: null }, ...seed.state } });
  tune?.(transport);
  await act(async () => root.render(<Welcome transport={transport} keyState={(await transport.state()).key} onNewBot={onNewBot} onChanged={onChanged} claudeApi={api} secrets={keys} />));
  await act(async () => {});
}

const button = (label: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === label);
const press = (label: string) => act(async () => button(label)!.click());
const row = (id: string) => host.querySelector<HTMLElement>(`li[data-brain="${id}"]`)!;
const ticked = (id: string) => !!row(id).querySelector('.ck-potato-welcome-tick');
const primary = () => [...host.querySelectorAll('.ck-btn--primary')].map((b) => b.textContent);
const calls = (method: string) => transport.calls.filter((c) => c.method === method);

describe('first screen', () => {
  it('says what a helper is, shows the rows, and takes the keyboard to the title', async () => {
    await show();
    expect(host.querySelector('h2')!.textContent).toBe('Make a helper that works for you');
    expect(document.activeElement).toBe(host.querySelector('h2'));
    expect(host.textContent).toContain('“Plan my day”');
    expect(row('agy').textContent).toContain('Choose it later in a helper');
    expect(row('agy').querySelector('button')).toBeNull();
    expect(row('chatgpt').textContent).toContain('Not yet');
    expect(row('chatgpt').querySelector('button')).toBeNull();
    expect(primary()).toEqual(['Get a key']);
    expect(row('claude').querySelector('[role="status"]')).not.toBeNull();
  });

  it('opening the screen, and coming back to it, sends no sign-in anywhere', async () => {
    await show({ goPlan: { installed: true, source: 'opencode' } });
    await act(async () => void window.dispatchEvent(new Event('focus')));
    expect(calls('checkGoKey')).toHaveLength(0);
    expect(calls('checkKey')).toHaveLength(0);
    expect(row('go').textContent).toContain('Found on this PC');
    expect(ticked('go')).toBe(false);
  });

  it('no tick and no Use button before an answer', async () => {
    const never = () => new Promise<never>(() => {});
    await show({}, claude(never), secrets(), (t) => {
      t.goPlanState = never;
    });
    expect(row('claude').textContent).toContain('Checking this PC…');
    expect(row('go').textContent).toContain('Checking this PC…');
    expect(ticked('claude') || ticked('go')).toBe(false);
    expect(button('Use Claude')).toBeUndefined();
    expect(button('Use OpenCode')).toBeUndefined();
    expect(primary()).toEqual([]);
  });

  it('a check that never answers ends in a sentence and Check again', async () => {
    vi.useFakeTimers();
    const never = () => new Promise<never>(() => {});
    await show({ goPlan: { installed: true, source: 'opencode' } }, claude(never), secrets(), (t) => {
      t.checkGoKey = never;
    });
    await press('Use OpenCode');
    await act(async () => vi.advanceTimersByTimeAsync(CHECK_TIMEOUT_MS + 10));
    expect(row('claude').textContent).toContain('Could not check Claude. Try again.');
    expect(row('go').textContent).toContain('The check took too long. Try again.');
    expect(row('go').textContent).toContain('Check again');
    expect(host.querySelector('.ck-potato-welcome-spin')).toBeNull();
    expect(ticked('claude') || ticked('go')).toBe(false);
  });

  it('Claude ready: tick, the white button, and only the brain changes', async () => {
    await show({ state: { settings: { v: 1, brain: 'deepseek', defaultPersona: 'pro', dailyLimitCents: 90, goModel: 'kimi-k3', fallbacks: ['go'] } } }, claude('ready'));
    expect(ticked('claude')).toBe(true);
    expect(primary()).toEqual(['Use Claude']);
    await press('Use Claude');
    expect(calls('settingsSet').map((c) => c.args[0])).toEqual([{ v: 1, brain: 'anthropic_plan', defaultPersona: 'pro', dailyLimitCents: 90, goModel: 'kimi-k3', fallbacks: ['go'] }]);
    expect(onChanged).toHaveBeenCalledOnce();
    expect(onNewBot).toHaveBeenCalledOnce();
  });

  it('a double press saves and opens once', async () => {
    await show({}, claude('ready'));
    await act(async () => {
      button('Use Claude')!.click();
      button('Use Claude')!.click();
    });
    expect(calls('settingsSet')).toHaveLength(1);
    expect(onNewBot).toHaveBeenCalledOnce();
  });

  it('Claude missing: words and Check again, no install button', async () => {
    await show({}, claude('missing'));
    expect(row('claude').textContent).toContain('Install the Claude program from Anthropic');
    expect([...row('claude').querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Check again']);
  });

  it('Claude signed out: Sign in waits, then ticks once the program says ready', async () => {
    vi.useFakeTimers();
    let state: PlanState = 'signed_out';
    const signIn = vi.fn(async () => {});
    await show({}, claude(async () => state, signIn));
    expect(primary()).toEqual(['Sign in']);
    await press('Sign in');
    expect(signIn).toHaveBeenCalledOnce();
    expect(row('claude').textContent).toContain('Waiting for sign-in');
    expect(ticked('claude')).toBe(false);
    state = 'ready';
    await act(async () => vi.advanceTimersByTimeAsync(3100));
    expect(ticked('claude')).toBe(true);
    expect(primary()).toEqual(['Use Claude']);
  });

  it('a sign-in that never finishes says so', async () => {
    vi.useFakeTimers();
    await show({}, claude('signed_out'));
    await press('Sign in');
    await act(async () => vi.advanceTimersByTimeAsync(125_000));
    expect(row('claude').textContent).toContain('Still not signed in.');
    expect(button('Sign in')).toBeDefined();
  });

  it('reads the states again when the person comes back to the window', async () => {
    let state: PlanState = 'signed_out';
    const goPlan = { installed: true, source: null as 'opencode' | null, checkedOk: false };
    await show({}, claude(async () => state), secrets(), (t) => {
      t.goPlanState = async () => ({ ...goPlan });
    });
    expect(row('go').textContent).toContain('no Go plan sign-in');
    state = 'ready';
    goPlan.source = 'opencode';
    await act(async () => void window.dispatchEvent(new Event('focus')));
    await act(async () => {});
    expect(ticked('claude')).toBe(true);
    expect(row('go').textContent).toContain('Found on this PC');
  });

  it('Check again after signing in finds it and sends nothing', async () => {
    const goPlan = { installed: true, source: null as 'opencode' | null, checkedOk: false };
    await show({}, claude('ready'), secrets(), (t) => {
      t.goPlanState = async () => ({ ...goPlan });
    });
    goPlan.source = 'opencode';
    await act(async () => row('go').querySelector('button')!.click());
    expect(row('go').textContent).toContain('Found on this PC');
    expect(calls('checkGoKey')).toHaveLength(0);
  });

  it('OpenCode: ready ones come first; Use OpenCode checks before it saves', async () => {
    await show({ goPlan: { installed: true, source: 'opencode' } }, claude('missing'));
    expect(host.querySelector('li[data-brain]')!.getAttribute('data-brain')).toBe('go');
    await press('Use OpenCode');
    expect(calls('checkGoKey')).toHaveLength(1);
    expect(calls('settingsSet')[0]!.args[0]).toMatchObject({ brain: 'go' });
  });

  it('OpenCode: a check that fails at the press saves nothing', async () => {
    let works = true;
    await show({ goPlan: { installed: true, source: 'opencode' }, goKeyCheck: () => {
      if (!works) throw 'POTATO_KEY_CHECK: OpenCode Go did not accept that key.';
      return 'Works.';
    } });
    works = false;
    await press('Use OpenCode');
    expect(calls('settingsSet')).toHaveLength(0);
    expect(onNewBot).not.toHaveBeenCalled();
    expect(row('go').textContent).toContain('OpenCode Go did not accept that key.');
    expect(ticked('go')).toBe(false);
  });

  it('OpenCode: a key checked before is ready; without OpenCode it is not on this PC', async () => {
    await show({ goPlan: { installed: false, source: 'pasted', checkedOk: true } });
    expect(ticked('go')).toBe(true);
    expect(calls('checkGoKey')).toHaveLength(0);
    act(() => root.render(<></>));
    await show();
    expect(row('go').textContent).toContain('Not on this PC.');
  });

  it('Claude ready and OpenCode only found: Claude gets the white button', async () => {
    await show({ goPlan: { installed: true, source: 'opencode' } }, claude('ready'));
    expect(button('Use Claude')).toBeDefined();
    expect(button('Use OpenCode')).toBeDefined();
    expect(primary()).toEqual(['Use Claude']);
  });

  it('Look around first opens the picker and saves nothing', async () => {
    await show({}, claude('ready'));
    await press('Look around first');
    expect(onNewBot).toHaveBeenCalledOnce();
    expect(calls('settingsSet')).toHaveLength(0);
  });

  it('a checked DeepSeek key is offered without asking for it again', async () => {
    await show({ state: { key: { set: true, last4: 'abcd', checkedOk: true } } });
    expect(button('Get a key')).toBeUndefined();
    expect(ticked('key')).toBe(true);
    await press('Use DeepSeek');
    expect(calls('settingsSet')[0]!.args[0]).toMatchObject({ brain: 'deepseek' });
  });
});

describe('the key path', () => {
  const input = () => host.querySelector<HTMLInputElement>('#ck-potato-welcome-key')!;
  const type = (value: string) =>
    act(() => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input(), value);
      input().dispatchEvent(new Event('input', { bubbles: true }));
    });
  const fakeKey = ['sk', 'test', 'not-a-real-one'].join('-');
  const open = async (seed: FakePotatoSeed = {}, keys = secrets()) => {
    await show(seed, claude('missing'), keys);
    await press('Get a key');
    return keys;
  };

  it('saves, checks, ticks only after Works., then picks DeepSeek', async () => {
    const keys = await open();
    expect(document.activeElement).toBe(input());
    expect(host.querySelector('.ck-potato-welcome-tick')).toBeNull();
    await type(fakeKey);
    let answer!: (v: string) => void;
    transport.checkKey = () => new Promise<string>((resolve) => (answer = resolve));
    await press('Save and check');
    await press('Save and check');
    expect(keys.set).toHaveBeenCalledTimes(1);
    expect(keys.set).toHaveBeenCalledWith('deepseek_api_key', fakeKey);
    expect(host.textContent).toContain('Checking with DeepSeek…');
    expect(host.querySelector('.ck-potato-welcome-tick')).toBeNull();
    await act(async () => answer('Works.'));
    expect(host.textContent).toContain('The key works.');
    expect(document.activeElement).toBe(button('Next: pick a helper'));
    await press('Next: pick a helper');
    expect(calls('settingsSet')[0]!.args[0]).toMatchObject({ brain: 'deepseek' });
    expect(onNewBot).toHaveBeenCalledOnce();
  });

  it.each([
    ['DeepSeek did not accept that key.', 'Copy the whole key again and paste it.'],
    ['The key works, but the DeepSeek account has no balance.', 'Add money on DeepSeek, then check again.'],
    ['Could not reach DeepSeek. Check your internet.', 'Your key is saved, but not checked yet.'],
    ['DeepSeek is busy right now. Try again in a minute.', 'Check again in a minute.'],
    ['DeepSeek could not answer right now. Try again in a minute.', 'Check again, or paste another key.'],
  ])('%s shows a next step and no tick', async (sentence, next) => {
    await open({ keyCheck: () => {
      throw `POTATO_KEY_CHECK: ${sentence}`;
    } });
    await type(fakeKey);
    await press('Save and check');
    const alert = host.querySelector('[role="alert"]')!.textContent!;
    expect(alert).toContain(sentence);
    expect(alert).toContain(next);
    expect(host.querySelector('.ck-potato-welcome-tick')).toBeNull();
  });

  it('an empty field, a PC with no keychain, and a save that fails each say so', async () => {
    const keys = await open({}, secrets(false));
    await press('Save and check');
    expect(host.textContent).toContain('Add your DeepSeek key first.');
    await type(fakeKey);
    await press('Save and check');
    expect(host.textContent).toContain('this computer has none');
    expect(keys.set).not.toHaveBeenCalled();
    keys.storageInfo.mockResolvedValue({ secure: true, label: 'Keychain' });
    keys.set.mockRejectedValueOnce('The keychain is locked.');
    await press('Save and check');
    expect(host.querySelector('[role="alert"]')!.textContent).toContain('The keychain is locked.');
    expect(calls('checkKey')).toHaveLength(0);
  });

  it('a check that never answers ends in a sentence', async () => {
    vi.useFakeTimers();
    await open();
    await type(fakeKey);
    transport.checkKey = () => new Promise<string>(() => {});
    await press('Save and check');
    await act(async () => vi.advanceTimersByTimeAsync(CHECK_TIMEOUT_MS + 10));
    expect(host.querySelector('[role="alert"]')!.textContent).toContain('took too long');
  });

  it('saving and checking the key tells the app, so coming back does not ask for it', async () => {
    await open();
    await type(fakeKey);
    await press('Save and check');
    expect(onChanged).toHaveBeenCalledTimes(2);
  });

  it('a saved key is checked again without typing it; Back returns to the title', async () => {
    const keys = await open({ state: { key: { set: true, last4: 'abcd' } } });
    await press('Check again');
    expect(keys.set).not.toHaveBeenCalled();
    expect(host.textContent).toContain('The key works.');
    await press('‹ Back');
    expect(document.activeElement).toBe(host.querySelector('h2'));
  });
});
