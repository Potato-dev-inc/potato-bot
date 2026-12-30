// @vitest-environment jsdom
// The page: the list next to the thread, the open bot, sending and the typing row driven by the transport's
// change event, the voice switch, and "New helper" turning a new companion into a bot.
import { act, useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeCompanionTransport, type CompanionTransport, type CompanionView } from '../../../lib/companion';
import { fakePotatoTransport, type FakePotatoTransport, type PotatoState } from '../../../lib/potato';
import { usePotatoState } from '../../../hooks/usePotato';
import { type SandboxTransport } from '../../../lib/potato-sandbox';
import type { ClaudePlanApi } from '../../../lib/potato-claude';
import { fakeBotSettingsTransport, type BotSettingsTransport } from '../../../lib/potato-botsettings';
import type { SecretsApi } from '../../../lib/secrets';
import { PotatoPage } from './PotatoPage';
import { askAgentStart } from '../../../lib/potato-agent-choice';
import { bot, buttonByText, msg, typeInto, you } from './test-helpers';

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
});

const companion = (over: Partial<CompanionView> = {}): CompanionView => ({
  id: 'fish',
  name: 'Fish',
  avatar: 'bit',
  persona: 'cheerful',
  agentType: 'claude',
  agentLabel: 'Claude',
  folderName: 'fish',
  state: 'idle',
  stateLine: 'Here.',
  paneId: 'companion-fish',
  needs: null,
  pendingMemory: 0,
  nextCheckin: null,
  restarts: 0,
  autoStart: true,
  ...over,
});

/** The page the way CockpitApp drives it: the state hook feeds the page. */
function Harness({ transport, companions, onOpenBot, onChanged: onChangedSpy, hidden, sandbox, claudePlanApi, botSettings, secrets, companionTransport }: { companionTransport?: CompanionTransport; secrets?: SecretsApi; claudePlanApi?: ClaudePlanApi; botSettings?: BotSettingsTransport; transport: FakePotatoTransport; companions: CompanionView[]; onOpenBot?: (id: string) => void; onChanged?: () => void; hidden?: boolean; sandbox?: SandboxTransport }) {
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
      onOpenBot={(id) => {
        setOpenId(id);
        onOpenBot?.(id);
      }}
      onChanged={() => {
        onChangedSpy?.();
        potato.refresh();
      }}
      onCompanionsChanged={() => {}}
      onNotify={() => {}}
      onOpenSettings={() => {}}
      hidden={hidden}
      sandboxTransport={sandbox}
      claudePlanApi={claudePlanApi}
      botSettings={botSettings}
      secrets={secrets}
    />
  );
}

async function mount(transport: FakePotatoTransport, companions: CompanionView[] = [companion()], onOpenBot?: (id: string) => void, onChanged?: () => void) {
  await act(async () => root.render(<Harness transport={transport} companions={companions} onOpenBot={onOpenBot} onChanged={onChanged} />));
  await act(async () => {});
}

describe('PotatoPage', () => {
  it('first run: Use Claude saves the brain and opens the picker, without asking for a key', async () => {
    const transport = fakePotatoTransport({ bots: [], state: { key: { set: false, last4: null } } });
    await act(async () => root.render(<Harness transport={transport} companions={[]} claudePlanApi={{ state: async () => 'ready', signIn: async () => {} }} />));
    await act(async () => {});
    expect(host.textContent).toContain('Make a helper that works for you');
    expect(host.querySelector('[data-step="computer"]')).toBeNull();
    await act(async () => buttonByText(host, 'Use Claude')!.click());
    await act(async () => {});
    expect(transport.calls.find((c) => c.method === 'settingsSet')!.args[0]).toMatchObject({ brain: 'anthropic_plan' });
    expect(document.querySelector('[role="dialog"]')).not.toBeNull();
  });

  it('a used up plan shows its card in the chat, and Switch changes only that helper', async () => {
    const transport = fakePotatoTransport({
      bots: [bot({ talkBrain: 'anthropic_plan', lastError: 'plan_limit' })],
      messages: { fish: [you('plan my day')] },
      goPlan: { installed: true, source: 'opencode' },
    });
    const botSettings = fakeBotSettingsTransport();
    await act(async () => root.render(<Harness transport={transport} companions={[companion()]} claudePlanApi={{ state: async () => 'ready', signIn: async () => {} }} botSettings={botSettings} />));
    await act(async () => {});
    await act(async () => {});
    expect(host.textContent).toContain('Your Claude plan is used up for now');
    await act(async () => buttonByText(host, 'Switch to OpenCode Go')!.click());
    expect(botSettings.calls.filter((c) => c.method === 'setBrain').map((c) => c.args)).toEqual([['fish', 'go']]);
    expect(transport.calls.some((c) => c.method === 'settingsSet')).toBe(false);
    // As the app does: saving the switch clears the error. The card still says what changed.
    await act(async () => transport.patchBot('fish', { talkBrain: 'go', lastError: null }));
    expect(host.textContent).toContain('now thinks with OpenCode Go');
    expect(buttonByText(host, 'Try again')).toBeDefined();
    // A turn starts: the card goes, and does not come back.
    await act(async () => transport.patchBot('fish', { typing: true }));
    await act(async () => transport.patchBot('fish', { typing: false }));
    expect(host.textContent).not.toContain('now thinks with');
  });

  it('the plan card goes when another brain is picked elsewhere, and is never shown for another brain', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ talkBrain: 'anthropic_plan', lastError: 'plan_limit' })], messages: { fish: [you('plan my day')] } });
    await act(async () => root.render(<Harness transport={transport} companions={[companion()]} claudePlanApi={{ state: async () => 'ready', signIn: async () => {} }} />));
    await act(async () => {});
    expect(host.textContent).toContain('Your Claude plan is used up for now');
    await act(async () => transport.patchBot('fish', { talkBrain: 'deepseek' }));
    expect(host.textContent).not.toContain('plan is used up');
    expect(host.textContent).toContain('The model is out of balance or too busy.');
  });

  it('first run to chat: Claude ready, pick, name, then the new helper is open and thinks with Claude', async () => {
    const transport = fakePotatoTransport({ bots: [], state: { key: { set: false, last4: null } } });
    const companions = fakeCompanionTransport({ companions: [] });
    const create = vi.spyOn(companions, 'create');
    await act(async () => root.render(<Harness transport={transport} companions={[]} companionTransport={companions} claudePlanApi={{ state: async () => 'ready', signIn: async () => {} }} />));
    await act(async () => {});
    await act(async () => buttonByText(host, 'Use Claude')!.click());
    await act(async () => {});
    expect(document.activeElement?.textContent).toBe('What should your first helper do?');
    expect(create).not.toHaveBeenCalled();
    await act(async () => host.querySelector<HTMLButtonElement>('article[data-starter="blank"] button')!.click());
    expect(host.querySelector('.ck-potato-name-step')!.textContent).toContain('Claude (my plan)');
    await act(async () => buttonByText(host, 'Create helper')!.click());
    await act(async () => {});
    expect(create).toHaveBeenCalledWith(expect.objectContaining({ name: 'Plain helper', autoStart: false }));
    expect(host.querySelector('.ck-potato-name-step')).toBeNull();
    expect(host.querySelector('textarea')).not.toBeNull();
    // "Finish setting up" is in the list; hidden, it stays hidden after the page is drawn anew (a restart).
    const finishEntry = () => host.querySelector<HTMLButtonElement>('.ck-potato-finish');
    expect(finishEntry()!.textContent).toContain('2 of 3 done');
    await act(async () => finishEntry()!.click());
    // The sheet loads on demand.
    for (let i = 0; i < 100 && !document.body.textContent!.includes('Your phone (optional)'); i++) await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
    expect(document.body.textContent).toContain('Your phone (optional)');
    await act(async () => buttonByText(document.body, 'Hide this')!.click());
    expect(finishEntry()).toBeNull();
    act(() => root.unmount());
    root = createRoot(host);
    await mount(transport);
    expect(finishEntry()).toBeNull();
  });

  it('opening a "My TUI agent" helper whose owner turned its start off leaves it off', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ brainState: 'agents' })] });
    const companions = [companion({ autoStart: false, paneId: null })];
    const companionTransport = fakeCompanionTransport({ companions });
    const update = vi.spyOn(companionTransport, 'update');
    await act(async () => root.render(<Harness transport={transport} companions={companions} companionTransport={companionTransport} />));
    await act(async () => {});
    expect(update).not.toHaveBeenCalled();
  });

  it('picking "My TUI agent" for a helper that starts no agent wakes it once, without setting it to start by itself after a restart', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ brainState: 'agents' })] });
    const companions = [companion({ autoStart: false, paneId: null })];
    const companionTransport = fakeCompanionTransport({ companions });
    const update = vi.spyOn(companionTransport, 'update');
    const wake = vi.spyOn(companionTransport, 'wake');
    askAgentStart('fish');
    await act(async () => root.render(<Harness transport={transport} companions={companions} companionTransport={companionTransport} />));
    await act(async () => {});
    expect(update).not.toHaveBeenCalled(); // said first
    await act(async () => buttonByText(document.body, 'Start')!.click());
    await act(async () => {});
    expect(update).not.toHaveBeenCalled(); // "start by itself" was never chosen
    expect(wake).toHaveBeenCalledTimes(1);
  });

  it('a refused key: Fix key, check, then Try again sends the message once', async () => {
    let works = false;
    const transport = fakePotatoTransport({
      bots: [bot({ talkBrain: 'deepseek', lastError: 'PROVIDER_AUTH' })],
      messages: { fish: [you('plan my day')] },
      keyCheck: () => {
        if (!works) throw 'POTATO_KEY_CHECK: DeepSeek did not accept that key.';
        return 'Works.';
      },
    });
    const secrets: SecretsApi = { storageInfo: async () => ({ secure: true, label: 'Keychain' }), getMasked: vi.fn(), set: vi.fn(async () => {}), remove: vi.fn() };
    await act(async () => root.render(<Harness transport={transport} companions={[companion()]} secrets={secrets} />));
    await act(async () => {});
    expect(host.textContent).toContain('Your AI key did not work');
    expect(host.querySelector('#ck-potato-welcome-key')).toBeNull();
    await act(async () => buttonByText(host, 'Fix key')!.click());
    const field = () => host.querySelector<HTMLInputElement>('#ck-potato-welcome-key')!;
    const submit = () => act(async () => void field().closest('form')!.requestSubmit());
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(field(), ['sk', 'test', 'key'].join('-'));
      field().dispatchEvent(new Event('input', { bubbles: true }));
    });
    await submit();
    expect(host.textContent).toContain('DeepSeek did not accept that key.');
    works = true;
    await submit();
    await act(async () => {});
    expect(host.textContent).toContain('The key works.');
    await act(async () => {
      buttonByText(host, 'Try again')!.click();
      buttonByText(host, 'Try again')?.click();
    });
    expect(transport.calls.filter((c) => c.method === 'retry').map((c) => c.args)).toEqual([['fish']]);
    expect(transport.calls.filter((c) => c.method === 'send')).toEqual([]);
  });

  it('opens the first bot, with its thread next to the list', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ lastLine: 'hi' })], messages: { fish: [you('hello'), msg({ text: 'Fish heard: hello' })] } });
    await mount(transport);
    expect(host.querySelector('.ck-potato-list')).not.toBeNull();
    expect(host.querySelector('h1')?.textContent).toBe('Fish');
    expect(host.querySelector('.ck-potato-bubble--bot')?.textContent).toBe('Fish heard: hello');
    expect(host.querySelector('textarea')?.placeholder).toBe('Message Fish');
  });

  it('marks the thread read when it opens with an unread reply', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ unread: 1 })], messages: { fish: [msg({ text: 'hi' })] } });
    await mount(transport);
    expect(transport.calls.some((c) => c.method === 'markRead' && c.args[0] === 'fish')).toBe(true);
  });

  it('kept mounted under Settings, it does not mark a reply read until it shows again', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ unread: 1 })], messages: { fish: [msg({ text: 'hi' })] } });
    const companions = [companion()];
    await act(async () => root.render(<Harness transport={transport} companions={companions} hidden />));
    await act(async () => {});
    expect(transport.calls.some((c) => c.method === 'markRead')).toBe(false);
    await act(async () => root.render(<Harness transport={transport} companions={companions} hidden={false} />));
    await act(async () => {});
    expect(transport.calls.some((c) => c.method === 'markRead' && c.args[0] === 'fish')).toBe(true);
  });

  it('kept mounted under Settings, it skips the work for a streaming reply and catches up when shown', async () => {
    const transport = fakePotatoTransport({ bots: [bot()], messages: { fish: [msg({ text: 'hi' })] } });
    const companions = [companion()];
    await act(async () => root.render(<Harness transport={transport} companions={companions} hidden />));
    await act(async () => {});
    await act(async () => transport.patchBot('fish', { typing: true, partial: 'Streaming along' }));
    await act(async () => {});
    expect(host.textContent).not.toContain('Streaming along');
    await act(async () => root.render(<Harness transport={transport} companions={companions} hidden={false} />));
    await act(async () => {});
    expect(host.textContent).toContain('Streaming along');
  });

  it('sends a message, then shows typing and the reply as the app reports them', async () => {
    const transport = fakePotatoTransport({ bots: [bot()] });
    await mount(transport);
    typeInto(host.querySelector('textarea')!, 'hello');
    await act(async () => {
      host.querySelector('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    await act(async () => {});
    expect(host.querySelector('.ck-potato-bubble--you')?.textContent).toBe('hello');

    await act(async () => transport.patchBot('fish', { typing: true }));
    expect(host.textContent).toContain('Fish is typing…');

    await act(async () => {
      transport.addMessage('fish', msg({ text: 'Fish heard: hello' }));
      transport.patchBot('fish', { typing: false, mood: { mood: 'genki', intensity: 3, energy: 60, hunger: 5 } });
    });
    await act(async () => {});
    expect(host.textContent).not.toContain('is typing');
    expect(host.querySelector('.ck-potato-bubble--bot')?.textContent).toBe('Fish heard: hello');
    expect(host.querySelector('.ck-potato-mood')?.textContent).toBe('Genki · energy 60');
  });

  it('switches the voice and shows the note row', async () => {
    const transport = fakePotatoTransport({ bots: [bot()], messages: { fish: [msg({ text: 'Sure.', from: { kind: 'bot', name: 'Fish' } })] } });
    await mount(transport);
    await act(async () => buttonByText(host, 'Potato')!.click());
    await act(async () => {});
    expect(host.querySelector('.ck-potato-note')?.textContent).toBe('Now talking as Potato.');
    expect(host.querySelector('[role="tab"][aria-selected="true"]')?.textContent).toBe('Potato');
  });

  it('makes a bot of a companion with one click and opens it', async () => {
    const transport = fakePotatoTransport({ bots: [] });
    const onOpenBot = vi.fn();
    await mount(transport, [companion()], onOpenBot);
    expect(host.textContent).toContain('No helpers yet. Make one to start chatting.');
    await act(async () => buttonByText(host, 'Make Fish a helper')!.click());
    await act(async () => {});
    expect(transport.calls.find((c) => c.method === 'addBot')?.args).toEqual(['fish']);
    expect(onOpenBot).toHaveBeenCalledWith('fish');
    expect(host.querySelector('h1')?.textContent).toBe('Fish');
  });

  it('the row menu runs Pause, Resume and Mark read on the transport, and reads the state again after each', async () => {
    // Fish is the open bot (its thread marks itself read); the menu is used on Bee, which is not open.
    const transport = fakePotatoTransport({ bots: [bot(), bot({ id: 'bee', name: 'Bee', unread: 2 })] });
    const onChanged = vi.fn();
    await mount(transport, [companion()], undefined, onChanged);
    const openMenu = async () => {
      const row = [...host.querySelectorAll<HTMLButtonElement>('button.ck-potato-conv')].find((b) => b.textContent?.includes('Bee'));
      expect(row, 'Bee row').toBeDefined();
      await act(async () => {
        row!.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 50 }));
      });
    };
    const pick = async (label: string) => {
      const item = [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent === label);
      expect(item, label).toBeDefined();
      await act(async () => item!.click());
      await act(async () => {});
    };
    const calls = (method: string) => transport.calls.filter((c) => c.method === method).map((c) => c.args);

    await openMenu();
    await pick('Pause');
    expect(calls('stopBot')).toEqual([['bee']]);
    expect(onChanged).toHaveBeenCalledTimes(1);

    await openMenu();
    await pick('Resume');
    expect(calls('startBot')).toEqual([['bee']]);
    expect(onChanged).toHaveBeenCalledTimes(2);

    await openMenu();
    await pick('Mark read');
    expect(calls('markRead')).toEqual([['bee']]);
    expect(onChanged).toHaveBeenCalledTimes(3);
  });

  it('New bot opens the starter picker, and "Set up by hand" opens the companion sheet', async () => {
    const transport = fakePotatoTransport({ bots: [bot()] });
    await mount(transport, [companion()]);
    await act(async () => buttonByText(host, 'New helper')!.click());
    await act(async () => {});
    expect(document.body.textContent).toContain('Pick one. You can change it later.');
    await act(async () => buttonByText(document.body, 'Set up by hand')!.click());
    await act(async () => {});
    expect(document.body.textContent).toContain('Make your companion');
  });
});

describe('New bot opens the starter picker (F-2)', () => {
  it('shows the starter cards, and a card makes its bot and opens it', async () => {
    const transport = fakePotatoTransport({ bots: [] });
    const onOpenBot = vi.fn();
    await mount(transport, [companion()], onOpenBot);
    await act(async () => buttonByText(host, 'New helper')!.click());
    expect(host.querySelectorAll('article.ck-potato-starter')).toHaveLength(3);
    await act(async () => host.querySelector<HTMLButtonElement>('article[data-starter="blank"] button.ck-potato-starter-make')!.click());
    await act(async () => buttonByText(host, 'Create helper')!.click());
    await act(async () => {});
    expect(transport.calls.find((c) => c.method === 'addBot')).toBeDefined();
    expect(onOpenBot).toHaveBeenCalledWith(expect.any(String));
    expect(host.querySelectorAll('article.ck-potato-starter')).toHaveLength(0);
  });
});

describe('PotatoPage with ten bots', () => {
  it('lists all ten bots, so a group of ten can be made', async () => {
    const ids = ['ann', 'bob', 'cat', 'dan', 'eve', 'fay', 'gus', 'hal', 'ivy', 'jon'];
    const transport = fakePotatoTransport({ bots: ids.map((id) => bot({ id, name: id })) });
    await mount(transport, ids.map((id) => companion({ id, name: id, paneId: `companion-${id}` })));
    expect(host.querySelectorAll('.ck-potato-list [role="button"], .ck-potato-list li').length).toBeGreaterThanOrEqual(10);
    for (const id of ids) expect(host.querySelector('.ck-potato-list')?.textContent).toContain(id);
  });

  it('New bot > Move bots opens the sheet that brings a bot in from a file, ChatGPT or Claude, or a backup', async () => {
    const transport = fakePotatoTransport({ bots: [bot()] });
    await mount(transport);
    await act(async () => buttonByText(host, 'New helper')!.click());
    await act(async () => buttonByText(host, 'Move helpers…')!.click());
    expect(host.querySelector('.ck-starters-overlay, .ck-potato-starters-overlay')).toBeNull();
    const sheet = document.body.querySelector('.ck-potato-move');
    expect(sheet?.textContent).toContain('Bot file');
    expect(sheet?.textContent).toContain('ChatGPT or Claude');
    expect(sheet?.textContent).toContain('Backup');
  });
});
