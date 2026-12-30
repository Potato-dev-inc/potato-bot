// @vitest-environment jsdom
// What a person clicking through the first run ran into: each case here is one of those findings, on the screen.
import { readFileSync } from 'node:fs';
import { act, useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeCompanionTransport, type CompanionTransport, type CompanionView } from '../../../lib/companion';
import { plainError, fakePotatoTransport, type FakePotatoTransport, type PotatoState } from '../../../lib/potato';
import { fakeBotSettingsTransport, type BotSettingsTransport } from '../../../lib/potato-botsettings';
import type { ClaudePlanApi } from '../../../lib/potato-claude';
import { askAgentStart } from '../../../lib/potato-agent-choice';
import { setLocalePref } from '../../../lib/i18n';
import { noteText } from '../../../lib/potato-notes';
import type { SecretsApi } from '../../../lib/secrets';
import { usePotatoState } from '../../../hooks/usePotato';
import { PotatoPage } from './PotatoPage';
import { TOO_SLOW_AFTER_MS } from './TypingRow';
import { bot, buttonByText, note, you } from './test-helpers';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  window.localStorage.clear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.useRealTimers();
  setLocalePref('en');
});

const companion = (over: Partial<CompanionView> = {}): CompanionView => ({
  id: 'fish', name: 'Fish', avatar: 'bit', persona: 'cheerful', agentType: 'claude', agentLabel: 'Claude Code', folderName: 'fish', state: 'idle',
  stateLine: 'Here.', paneId: null, needs: null, pendingMemory: 0, nextCheckin: null, restarts: 0, autoStart: false, ...over,
});

const claudeReady: ClaudePlanApi = { state: async () => 'ready', signIn: async () => {} };
const claudeMissing: ClaudePlanApi = { state: async () => 'missing', signIn: async () => {} };

interface Extra {
  claudePlanApi?: ClaudePlanApi;
  botSettings?: BotSettingsTransport;
  companionTransport?: CompanionTransport;
  companions?: CompanionView[];
  secrets?: SecretsApi;
}

function Harness({ transport, companions = [companion()], companionTransport, claudePlanApi = claudeMissing, botSettings, secrets }: Extra & { transport: FakePotatoTransport }) {
  const potato = usePotatoState(transport);
  const [openId, setOpenId] = useState<string | null>(null);
  if (!potato.state) return null;
  return (
    <PotatoPage
      state={potato.state as PotatoState}
      version={potato.version}
      transport={transport}
      companionTransport={companionTransport ?? fakeCompanionTransport({ companions })}
      companions={companions}
      openBotId={openId}
      onOpenBot={setOpenId}
      onChanged={potato.refresh}
      onCompanionsChanged={() => {}}
      onNotify={() => {}}
      onOpenSettings={() => {}}
      claudePlanApi={claudePlanApi}
      botSettings={botSettings ?? fakeBotSettingsTransport()}
      secrets={secrets}
    />
  );
}

const settle = () => act(async () => {});
async function mount(transport: FakePotatoTransport, extra: Extra = {}) {
  await act(async () => root.render(<Harness transport={transport} {...extra} />));
  await settle();
  await settle();
}
const press = async (label: string, where: HTMLElement = host) => {
  await act(async () => buttonByText(where, label)!.click());
  await settle();
};
const card = () => host.querySelector('.ck-potato-state');

describe('a model that is not answering', () => {
  const down = () => fakePotatoTransport({ bots: [bot({ lastError: 'PROVIDER_DOWN' })], messages: { fish: [you('hello'), note('The model is not answering right now.')] } });

  it('gives a card with Try again, and another model when one is really ready', async () => {
    await mount(down(), { claudePlanApi: claudeReady });
    expect(buttonByText(host, 'Try again')).toBeDefined();
    expect(buttonByText(card() as HTMLElement, 'Use another model')).toBeDefined();
  });

  it('offers no other model when none is ready, and draws no bar with nothing in it', async () => {
    await mount(down());
    expect(buttonByText(host, 'Use another model')).toBeUndefined();
    // A half answer came: there is nothing to ask again, and the note already says why.
    const transport = fakePotatoTransport({ bots: [bot({ lastError: 'PROVIDER_DOWN' })], messages: { fish: [you('hello'), { ...note('x'), kind: 'text', from: { kind: 'bot', name: 'Fish' } }, note('The model is not answering right now.')] } });
    act(() => root.unmount());
    root = createRoot(host);
    await mount(transport);
    expect(card()).toBeNull();
  });

  it('after a minute says it is slow and offers Stop', async () => {
    vi.useFakeTimers();
    const transport = fakePotatoTransport({ bots: [bot({ typing: true })], messages: { fish: [you('hello')] } });
    await mount(transport);
    await act(async () => vi.advanceTimersByTimeAsync(TOO_SLOW_AFTER_MS + 10));
    const row = host.querySelector<HTMLElement>('.ck-potato-typing')!;
    expect(row.textContent).toContain('This is slow.');
    expect(row.textContent).not.toContain('up to a minute');
    await press('Stop', row);
    expect(transport.calls.some((c) => c.method === 'stopBot')).toBe(true);
  });
});

describe('a helper with nothing to think with', () => {
  const nobrain = () => fakePotatoTransport({ bots: [bot({ brainState: 'needs_key' })], messages: { fish: [you('plan my day')] }, state: { key: { set: false, last4: null } }, goPlan: { installed: true, source: 'opencode' } });

  it('offers Claude first, then OpenCode, then a key, and the box says to choose', async () => {
    const transport = nobrain();
    await mount(transport, { claudePlanApi: claudeReady });
    expect([...card()!.querySelectorAll('button')].map((b) => b.textContent).slice(0, 3)).toEqual(['Use Claude', 'Use OpenCode', 'Add key']);
    expect(host.querySelector('textarea')!.placeholder).toBe('Choose how Fish thinks, then say hello');
    await press('Use Claude');
    expect(transport.calls.find((c) => c.method === 'settingsSet')!.args[0]).toMatchObject({ brain: 'anthropic_plan' });
    expect(card()!.textContent).toContain('Your helpers now think with Claude.');
    await press('Try again');
    expect(transport.calls.filter((c) => c.method === 'retry')).toHaveLength(1);
  });
});

describe('picking "My TUI agent"', () => {
  const through = () => fakePotatoTransport({ bots: [bot({ brainState: 'agents', talkBrain: 'agents' })] });

  it('says which program will start and waits for Start', async () => {
    const companionTransport = fakeCompanionTransport({ companions: [companion()] });
    const update = vi.spyOn(companionTransport, 'update');
    askAgentStart('fish', 'go');
    await mount(through(), { companionTransport });
    expect(document.body.textContent).toContain('Start Claude Code in a terminal on your PC?');
    expect(update).not.toHaveBeenCalled();
    await press('Start', document.body);
    expect(update).not.toHaveBeenCalled(); // Start wakes it once; it does not start by itself after a restart
  });

  it('a bot on an agent chat that moves to its terminal is asked too, and Cancel keeps the chat', async () => {
    window.localStorage.setItem('pm.potato.agent.fish', 'acp:claude');
    await mount(through(), {});
    expect(document.body.textContent).not.toContain('Start Claude Code in a terminal on your PC?');
    await act(async () => askAgentStart('fish', 'agents'));
    expect(document.body.textContent).toContain('Start Claude Code in a terminal on your PC?');
    await press('Cancel', document.body);
    expect(window.localStorage.getItem('pm.potato.agent.fish')).toBe('acp:claude');
  });

  it('Cancel starts nothing and puts the old choice back', async () => {
    const companionTransport = fakeCompanionTransport({ companions: [companion()] });
    const update = vi.spyOn(companionTransport, 'update');
    const botSettings = fakeBotSettingsTransport();
    askAgentStart('fish', 'go');
    await mount(through(), { companionTransport, botSettings });
    await press('Cancel', document.body);
    expect(update).not.toHaveBeenCalled();
    expect(botSettings.calls.filter((c) => c.method === 'setBrain').map((c) => c.args)).toEqual([['fish', 'go']]);
  });
});

describe('after a restart', () => {
  it('a line with no saved reason says it was not answered and can be tried again', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ lastError: 'unanswered' })], messages: { fish: [you('hello')] } });
    await mount(transport);
    expect(card()!.textContent).toContain('This was not answered.');
    await press('Try again');
    expect(transport.calls.filter((c) => c.method === 'retry')).toHaveLength(1);
  });
});

describe('words and small things', () => {
  it('Finish setting up puts the label and its value on two lines', () => {
    const css = readFileSync('src/styles/cockpit-potato.css', 'utf8');
    expect(css).toMatch(/\.ck-potato-finish-sheet \.ck-potato-welcome-text \{[^}]*flex-direction: column/);
  });

  it('the plan lines saved in a chat are in Traditional Chinese', () => {
    setLocalePref('zh-TW');
    for (const line of ['Your Claude plan is used up for now.', 'Claude is signed out on this PC. Sign in again to go on.']) expect(noteText(line)).not.toBe(line);
  });

  it('"Change" in Finish setting up opens the choice of how to think', async () => {
    window.localStorage.setItem('pm.potato.finish', 'open');
    await mount(fakePotatoTransport({ bots: [bot()] }), { claudePlanApi: claudeReady });
    await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-finish')!.click());
    for (let i = 0; i < 100 && !buttonByText(document.body, 'Change'); i++) await act(async () => new Promise((r) => setTimeout(r, 20)));
    await press('Change', document.body);
    expect(document.body.textContent).toContain('How should it think?');
    expect(buttonByText(document.body, 'Use Claude')).toBeDefined();
  });

  it('Hide this is written to the app settings at once', async () => {
    window.localStorage.setItem('pm.potato.finish', 'open');
    const transport = fakePotatoTransport({ bots: [bot()] });
    await mount(transport);
    await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-finish')!.click());
    for (let i = 0; i < 100 && !buttonByText(document.body, 'Hide this'); i++) await act(async () => new Promise((r) => setTimeout(r, 20)));
    await press('Hide this', document.body);
    expect(transport.calls.find((c) => c.method === 'settingsSet')!.args[0]).toMatchObject({ finishHidden: true });
  });

  it('the name step shows the picture and that the brain was checked; two clicks make one helper; the box gets the keyboard', async () => {
    const transport = fakePotatoTransport({ bots: [], state: { key: { set: false, last4: null } } });
    const companionTransport = fakeCompanionTransport({ companions: [] });
    const create = vi.spyOn(companionTransport, 'create');
    await mount(transport, { companions: [], companionTransport, claudePlanApi: claudeReady });
    await press('Use Claude');
    await act(async () => host.querySelector<HTMLButtonElement>('article[data-starter="blank"] button')!.click());
    await settle();
    const step = host.querySelector('.ck-potato-name-step')!;
    expect(step.querySelector('.ck-potato-name-face svg')).not.toBeNull();
    expect(step.textContent).toContain('Claude (my plan) · checked');
    const make = buttonByText(host, 'Create helper')!;
    await act(async () => {
      make.click();
      make.click();
    });
    await settle();
    await settle();
    expect(create).toHaveBeenCalledTimes(1);
    expect(document.activeElement?.tagName).toBe('TEXTAREA');
  });

  it('with the saved key refused, the main button saves a new one', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ talkBrain: 'deepseek', lastError: 'PROVIDER_AUTH' })], messages: { fish: [you('hello')] } });
    await mount(transport);
    await press('Fix key');
    expect(host.querySelector('.ck-potato-welcome-field .ck-btn--primary')!.textContent).toBe('Save and check');
    await press('Save and check');
    expect(host.textContent).toContain('Paste your new key first.');
    expect(transport.calls.some((c) => c.method === 'checkKey')).toBe(false);
  });
});

// The page hands the thread its companion: without that, neither button is ever drawn.
describe('a terminal helper after a restart', () => {
  const through = () => fakePotatoTransport({ bots: [bot({ brainState: 'agents', talkBrain: 'agents' })] });
  const open = async (transport: FakePotatoTransport, state: CompanionView['state'], extra: { autoStart?: boolean; botSettings?: BotSettingsTransport } = {}) => {
    const companions = [companion({ state, stateLine: state === 'stopped' ? 'It stopped twice.' : 'Sleeping', autoStart: !!extra.autoStart })];
    const companionTransport = fakeCompanionTransport({ companions });
    const wake = vi.spyOn(companionTransport, 'wake');
    await mount(transport, { companions, companionTransport, botSettings: extra.botSettings });
    return wake;
  };

  const dialog = () => document.querySelector<HTMLElement>('[role="dialog"]');
  const question = 'Start Claude Code in a terminal on your PC?';

  it('sleeping: Start asks first; Cancel changes nothing, Start there starts it', async () => {
    const botSettings = fakeBotSettingsTransport();
    window.localStorage.setItem('pm.potato.accepted.fish', '1'); // accepted before: a sleeping one is still asked
    const wake = await open(through(), 'sleeping', { botSettings });
    await press('Start');
    expect(document.body.textContent).toContain(question);
    await press('Cancel', dialog()!);
    expect(document.body.textContent).not.toContain(question);
    expect(wake).not.toHaveBeenCalled();
    expect(botSettings.calls.filter((c) => c.method === 'setBrain')).toEqual([]);
    await press('Start');
    await press('Start', dialog()!);
    expect(wake).toHaveBeenCalledTimes(1);
  });

  it('stopped and never accepted: Try again asks, and the yes is remembered', async () => {
    const wake = await open(through(), 'stopped');
    await press('Try again');
    expect(wake).not.toHaveBeenCalled();
    await press('Start', dialog()!);
    expect(wake).toHaveBeenCalledTimes(1);
    expect(window.localStorage.getItem('pm.potato.accepted.fish')).toBe('1');
  });

  for (const [how, extra, key] of [['accepted here', {}, true], ['a terminal bot from before (autoStart)', { autoStart: true }, false]] as const) {
    it(`stopped, ${how}: Try again starts directly`, async () => {
      if (key) window.localStorage.setItem('pm.potato.accepted.fish', '1');
      const wake = await open(through(), 'stopped', extra);
      await press('Try again');
      expect(document.body.textContent).not.toContain(question);
      expect(wake).toHaveBeenCalledTimes(1);
    });
  }

  for (const [state, label] of [['sleeping', 'Start'], ['stopped', 'Try again']] as const) {
    it(`${state}: one ${label} button, and nothing starts by itself`, async () => {
      const wake = await open(through(), state);
      expect([...host.querySelectorAll('button')].filter((b) => b.textContent === label)).toHaveLength(1);
      expect(host.textContent).not.toContain('no agent chat yet');
      expect(wake).not.toHaveBeenCalled();
    });

    it(`${state}: neither for a helper with a chat agent or a normal brain`, async () => {
      window.localStorage.setItem('pm.potato.agent.fish', 'acp:claude');
      await open(through(), state);
      expect(buttonByText(host, label)).toBeFalsy();
      act(() => root.unmount());
      window.localStorage.clear();
      root = createRoot(host);
      await open(fakePotatoTransport({ bots: [bot()] }), state);
      expect(buttonByText(host, label)).toBeFalsy();
    });
  }
});

it('never prints an error code, even two of them', () => {
  expect(plainError('POTATO_BAD_AGENT: POTATO_CHAT_ONLY: Change its model first.', 'x')).toBe('Change its model first.');
});
