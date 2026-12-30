// @vitest-environment jsdom
// The screens' half of "a message is never silently lost": the right card for the brain that failed, an honest word
// when the default changes, and an ask before anything starts on this PC.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { COPY, errorSentence, fakePotatoTransport, type PotatoBotView, type PotatoMessage, type PotatoSettings } from '../../../lib/potato';
import type { CompanionView } from '../../../lib/companion';
import { listStatus } from '../../../lib/potato-list';
import { ZH_TW } from '../../../locales/zh-TW';
import { ZH_TW_POTATO_NOTES } from '../../../locales/zh-TW.potato-notes';
import { AdvancedModel } from './AdvancedModel';
import { AgentChatHost } from './AgentChatHost';
import { KeyFixCard } from './KeyFixCard';
import { ThreadView, unansweredAsk } from './ThreadView';
import { bot, buttonByText, you } from './test-helpers';

const app = vi.hoisted(() => ({ tauri: false }));
vi.mock('../../../lib/cockpit-api', async (real) => ({ ...(await real<object>()), isTauri: () => app.tauri }));
const started = vi.fn(async () => ({ pane_id: 'p1' }));
vi.mock('../../../lib/acpChat', async (real) => ({
  ...(await real<object>()),
  chatCapable: () => [{ id: 'gemini', label: 'Gemini' }],
  tauriAcpChatApi: { laneGet: async () => ({}), state: async () => null, start: (...args: unknown[]) => started(...(args as [])) },
}));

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
  app.tauri = false;
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const settle = () => act(async () => void (await new Promise((resolve) => setImmediate(resolve))));
const SETTINGS: PotatoSettings = { v: 1, brain: 'deepseek', defaultPersona: 'fish', dailyLimitCents: 50 };

async function thread(over: Partial<PotatoBotView>, messages: PotatoMessage[]) {
  const transport = fakePotatoTransport({ bots: [bot(over)] });
  await act(async () => root.render(<ThreadView bot={bot(over)} messages={messages} settings={SETTINGS} avatar="mochi" agentLabel="Claude" transport={transport} onOpenSettings={() => {}} onNotify={() => {}} onChanged={() => {}} now={new Date(2026, 10, 1).getTime()} />));
  await settle();
}

describe('a lost line', () => {
  it('asks for the key of the brain that failed, not of the one the helper is set to', async () => {
    await thread({ lastError: 'PROVIDER_AUTH', errorBrain: 'go' }, [you('hi')]);
    expect(host.textContent).toContain('OpenCode Go did not accept the key or sign-in');
    expect(host.textContent).not.toContain('Your AI key did not work');
  });

  it('a note sent in the middle of a turn is not an answer', () => {
    const note: PotatoMessage = { id: 'n', at: 2, from: { kind: 'bot' }, kind: 'text', text: 'Opening the bank.', mid: true };
    expect(unansweredAsk([you('pay the bill'), note])).toBe('pay the bill');
  });

  it('says every helper changed when the default did', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ brainState: 'needs_key' })] });
    await act(async () => root.render(<KeyFixCard name="Fish" botId="fish" provider="deepseek" refused={false} ownBrain={false} transport={transport} claudeApi={{ state: async () => 'ready', signIn: async () => {} }} lastAsked={null} onRetry={() => {}} onOpen={() => {}} onChanged={() => {}} />));
    await settle();
    await act(async () => buttonByText(host, 'Use Claude')!.click());
    expect(host.textContent).toContain('Your helpers now think with Claude.');
  });

  it('asks before a chat agent picked under "Agents on this PC" is started', async () => {
    app.tauri = true;
    const companion = { id: 'fish', agentType: 'claude', agentLabel: 'Claude Code', folder: 'f', autoStart: true, paneId: 't1' } as CompanionView;
    window.localStorage.setItem('pm.potato.acp.fish.gemini', 'closed-long-ago');
    const companionTransport = { agents: async () => [] } as never;
    await act(async () =>
      root.render(
        <>
          <AdvancedModel brain="agents" defaultBrain="agents" onChange={() => {}} botId="fish" companion={companion} companionTransport={companionTransport} />
          <AgentChatHost settings={{ setBrain: async () => ({}) as never }} folderOf={() => 'f'} onChanged={() => {}} onNotify={() => {}} />
        </>,
      ),
    );
    await settle();
    const select = host.querySelector<HTMLOptionElement>('option[value="chat:gemini"]')!.closest('select')!;
    await act(async () => {
      select.value = 'chat:gemini';
      select.dispatchEvent(new Event('change', { bubbles: true }));
    });
    await settle();
    expect(document.body.textContent).toContain('Start Gemini on your PC?');
    expect(started).not.toHaveBeenCalled();
    await act(async () => buttonByText(document.body, 'Start')!.click());
    expect(started).toHaveBeenCalledTimes(1);
  });

  it('has zh-TW words for why Try again was refused', () => {
    for (const key of ['There is no message waiting for an answer.', 'That message is already being answered.', 'A file of that message is no longer kept. Attach it again.', 'Your helpers now think with {x}.']) {
      expect(ZH_TW[key], key).toBeTruthy();
    }
  });

  it('a stop you asked for is said plainly, with a quiet Try again and no place in "needs you"', async () => {
    await thread({ lastError: 'stopped', brainState: 'stopped' }, [you('hi')]);
    expect(host.textContent).toContain('You stopped this.');
    expect(buttonByText(host, 'Try again')!.className).toContain('ck-btn--plain');
    expect(listStatus({ name: 'Fish', brainState: 'ready', lastError: 'stopped', typing: false, openCards: 0 })).toBeNull();
  });

  it('the end card has a title and its reason under it, even below the note', async () => {
    const note: PotatoMessage = { id: 'n', at: 2, from: { kind: 'note' }, kind: 'note', text: 'The model is not answering.' };
    await thread({ lastError: 'PROVIDER_DOWN' }, [you('hi'), note]);
    expect(host.querySelector('.ck-potato-state b')!.textContent).toBe('No answer');
    expect(host.querySelector('.ck-potato-state-text')!.textContent).toContain('The model is not answering right now.');
  });

  it('does not name a brain nobody chose when there is none to think with', async () => {
    await thread({ brainState: 'needs_key' }, []);
    const head = host.querySelector('.ck-potato-brain')!.textContent;
    expect(head).toBe('Nothing to think with yet');
  });

  it('translates the retry line and the plan name, and says no "brain"', () => {
    for (const key of ['The model stopped answering. Retrying by itself.', 'The model stopped answering. Retrying by itself. Step {n} so far.', 'Checking what was already done, then going on.', 'You stopped this.', '{name} stopped before it answered.']) {
      expect(ZH_TW_POTATO_NOTES[key], key).toBeTruthy();
    }
    expect(ZH_TW['{model} on your Claude plan']).toBeTruthy();
    expect(COPY.stopped('Fish')).not.toContain('brain');
    expect(errorSentence('Fish', 'INTERNAL')).not.toContain('brain');
  });
});
