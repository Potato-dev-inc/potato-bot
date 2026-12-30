// @vitest-environment jsdom
// "Agents on this PC" on the screen: the agents by name, the ask before any start, Install and sign-in where they are what
// stands in the way, Agy's four states, and a terminal bot left as it was. The app's commands are faked at `invoke`.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeBotSettingsTransport, type AcpAgentChoice, type BotSettingsTransport } from '../../../lib/potato-botsettings';
import { readAgentChoice, takeAgentStart, writeAgentChoice } from '../../../lib/potato-agent-choice';
import { AgentChatHost } from './AgentChatHost';
import { ComposerModelMenu } from './ComposerModelMenu';
import { StartAgentSheet } from './StartAgentSheet';
import { buttonByText } from './test-helpers';

const app = vi.hoisted(() => ({
  calls: [] as [string, unknown][],
  addons: [] as unknown[],
  startError: '' as string,
  noCodex: false,
  hold: null as Promise<void> | null,
}));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args: unknown) => {
    app.calls.push([cmd, args]);
    // an old backend's `labs_enabled: false` hides nothing
    if (cmd === 'agent_lane_get')
      return {
        labs_enabled: false,
        agents: [
          { id: 'claude', label: 'Claude', lane: 'terminal', effective_lane: 'terminal', disabled: false, disabled_note: null },
          { id: 'codex', label: 'Codex', lane: 'terminal', effective_lane: 'terminal', disabled: false, disabled_note: null, program_missing: app.noCodex, get_url: 'https://example.test/codex' },
          { id: 'opencode', label: 'OpenCode', lane: 'terminal', effective_lane: 'terminal', disabled: false, disabled_note: null, edits_without_asking: true },
        ],
      };
    if (cmd === 'acp_addon_status') return { addons: app.addons };
    if (cmd === 'acp_addon_install') return { agent: 'codex', label: 'Codex', state: 'installed' };
    if (cmd === 'acp_chat_start') {
      if (app.startError) throw app.startError;
      await app.hold;
      return { pane_id: 'p1' };
    }
    if (cmd === 'acp_chat_state') return null;
    return [];
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  window.localStorage.clear();
  app.calls.length = 0;
  app.addons = [];
  app.startError = '';
  app.noCodex = false;
  app.hold = null;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));
const click = async (el: Element | null | undefined) => {
  await act(async () => (el as HTMLElement).click());
  await settle();
};
const agy = (over: Partial<AcpAgentChoice> = {}): AcpAgentChoice => ({ id: 'agy', label: 'Agy', setupDone: true, onPc: true, state: 'ready', ...over });
const rows = () => [...document.querySelectorAll<HTMLElement>('[role="menuitemradio"]')];
const row = (name: string) => rows().find((r) => r.querySelector('.ck-potato-model-rowname')!.textContent === name)!;
const button = (name: string) => buttonByText(document.body, name);

async function menu(transport: BotSettingsTransport, newAgent?: () => Promise<string | null>) {
  await act(async () =>
    root.render(
      <>
        <ComposerModelMenu botId="fish" defaultBrain="deepseek" defaultGoModel="" transport={transport} onChanged={() => {}} onNotify={() => {}} />
        <AgentChatHost settings={transport} newAgent={newAgent} folderOf={() => '/bots/fish'} onChanged={() => {}} onNotify={() => {}} />
      </>,
    ),
  );
  await settle();
  await click(host.querySelector('.ck-potato-model-btn'));
}
const starts = () => app.calls.filter(([cmd]) => cmd === 'acp_chat_start');
const brains = (t: ReturnType<typeof fakeBotSettingsTransport>) => t.calls.filter((c) => c.method === 'setBrain').map((c) => c.args);

describe('Agents on this PC', () => {
  it('lists the agents by name, Agy once, the terminal last', async () => {
    await menu(fakeBotSettingsTransport({ options: { acpAgents: [agy()] } }));
    const names = rows().map((r) => r.querySelector('.ck-potato-model-rowname')!.textContent);
    const from = names.indexOf('Claude', names.indexOf('ChatGPT'));
    expect(names.slice(from, from + 5)).toEqual(['Claude', 'Codex', 'OpenCode', 'Agy', 'Open in a terminal']);
    expect(document.body.textContent).toContain('The programs themselves, on this PC');
    expect(starts()).toEqual([]);
  });

  it('Claude asks, Cancel keeps the earlier model, Start opens a chat and not a terminal', async () => {
    const transport = fakeBotSettingsTransport();
    await menu(transport);
    await click(row('Claude'));
    expect(document.body.textContent).toContain('Start Claude on your PC?');
    expect(document.body.textContent).toContain('can change your files');
    expect(document.body.textContent).not.toContain('without asking you');
    await click(button('Cancel'));
    expect(starts()).toEqual([]);
    expect(brains(transport)).toEqual([]);
    expect(readAgentChoice('fish')).toBe('tui');

    await click(host.querySelector('.ck-potato-model-btn'));
    await click(row('Claude'));
    await click(button('Start'));
    expect(starts()).toEqual([['acp_chat_start', { agentId: 'claude', folder: '/bots/fish', explicit: true, botId: 'fish' }]]);
    expect(brains(transport)).toEqual([['fish', 'agents']]);
    expect(readAgentChoice('fish')).toBe('acp:claude');
    expect(takeAgentStart('fish')).toBe(false);
  });

  it('warns that OpenCode edits without asking', async () => {
    await menu(fakeBotSettingsTransport());
    await click(row('OpenCode'));
    expect(document.body.textContent).toContain('It makes most edits without asking you.');
  });

  it('says the program is not installed before any add-on is offered', async () => {
    app.noCodex = true;
    app.addons = [{ agent: 'codex', label: 'Codex', state: 'not_installed' }];
    await menu(fakeBotSettingsTransport());
    await click(row('Codex'));
    expect(document.body.textContent).toContain('Codex is not installed on this PC');
    expect(button('How to get Codex')).toBeTruthy();
    expect(button('Install')).toBeFalsy();
    expect(starts()).toEqual([]);
  });

  it('offers Install when the add-on is missing', async () => {
    app.addons = [{ agent: 'codex', label: 'Codex', state: 'not_installed' }];
    await menu(fakeBotSettingsTransport());
    await click(row('Codex'));
    await click(button('Install'));
    expect(app.calls.filter(([cmd]) => cmd === 'acp_addon_install')).toEqual([['acp_addon_install', { agentId: 'codex' }]]);
    expect(starts()).toEqual([]);
    expect(button('Start')).toBeTruthy();
  });

  it('shows the sign-in card when the agent wants a sign-in, and tries again from it', async () => {
    app.startError = 'ACP_SIGN_IN_NEEDED: sign in first';
    const transport = fakeBotSettingsTransport();
    const newAgent = vi.fn(async () => 't1');
    await menu(transport, newAgent);
    await click(row('Claude'));
    await click(button('Start'));
    expect(document.body.textContent).toContain('Sign in to Claude');
    await click(button('Open sign-in'));
    expect(newAgent).toHaveBeenCalledWith('claude', undefined, false, '/bots/fish');
    expect(brains(transport)).toEqual([]);
    app.startError = '';
    await click([...document.querySelectorAll('button')].find((b) => b.textContent!.includes('try again')));
    expect(starts()).toHaveLength(2);
    expect(brains(transport)).toEqual([['fish', 'agents']]);
  });

  it.each([
    [agy(), 'On this PC', false],
    [agy({ setupDone: false, state: 'not_found' }), 'Not found on this PC', true],
    [agy({ setupDone: false, state: 'untested' }), 'This version has not been checked yet', true],
    [agy({ setupDone: false, state: 'stopped' }), 'Stopped until the app restarts', true],
  ])('says how Agy stands, and only ready can be picked', async (agent, words, off) => {
    const transport = fakeBotSettingsTransport({ options: { acpAgents: [agent] } });
    await menu(transport);
    expect(row('Agy').textContent).toContain(words);
    expect(row('Agy').getAttribute('aria-disabled') === 'true').toBe(off);
    await click(row('Agy'));
    expect(transport.calls.some((c) => c.method === 'setAcpBrain')).toBe(!off);
    expect(starts()).toEqual([]);
  });

  it('Cancel during a sign-in retry closes the pane that retry opened', async () => {
    app.startError = 'ACP_SIGN_IN_NEEDED: sign in first';
    await menu(fakeBotSettingsTransport());
    await click(row('Claude'));
    await click(button('Start'));
    app.startError = '';
    let release = () => {};
    app.hold = new Promise<void>((done) => (release = done));
    await click([...document.querySelectorAll('button')].find((b) => b.textContent!.includes('try again')));
    await click(button('Cancel'));
    await act(async () => release());
    await settle();
    expect(app.calls.filter(([cmd]) => cmd === 'kill_pane_cmd')).toEqual([['kill_pane_cmd', { paneId: 'p1' }]]);
    expect(readAgentChoice('fish')).toBe('tui');
  });

  it('Cancel works while the first start is on its way, and closes what it opened', async () => {
    let release = () => {};
    app.hold = new Promise<void>((done) => (release = done));
    const transport = fakeBotSettingsTransport();
    await menu(transport);
    await click(row('Claude'));
    await click(button('Start'));
    await click(button('Cancel'));
    await act(async () => release());
    await settle();
    expect(app.calls.filter(([cmd]) => cmd === 'kill_pane_cmd')).toEqual([['kill_pane_cmd', { paneId: 'p1' }]]);
    expect(brains(transport)).toEqual([]);
  });

  it('a terminal pick that does not save leaves the chat the bot was on', async () => {
    writeAgentChoice('fish', 'acp:claude');
    await menu(fakeBotSettingsTransport({ options: { brain: 'agents' }, fail: { setBrain: 'no' } }));
    await click(row('Open in a terminal'));
    expect(readAgentChoice('fish')).toBe('acp:claude');
  });

  it('the terminal question for OpenCode warns too', async () => {
    await act(async () => root.render(<StartAgentSheet program="OpenCode" agentId="opencode" onStart={() => {}} onCancel={() => {}} />));
    await settle();
    expect(document.body.textContent).toContain('It makes most edits without asking you.');
  });

  it('leaves a terminal bot as it is', async () => {
    writeAgentChoice('fish', 'tui');
    const transport = fakeBotSettingsTransport({ options: { brain: 'agents' } });
    await menu(transport);
    expect(row('Open in a terminal').getAttribute('aria-checked')).toBe('true');
    expect(starts()).toEqual([]);
    expect(brains(transport)).toEqual([]);
  });
});
