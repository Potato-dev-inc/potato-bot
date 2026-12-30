// @vitest-environment jsdom
// The page's own wiring: a first-run style helper (nothing running, its start off) picks an agent in the thread's model
// menu, presses Start, and the thread follows that chat, started in the helper's own folder.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { fakeCompanionTransport, type CompanionView } from '../../../lib/companion';
import { fakePotatoTransport, type PotatoState } from '../../../lib/potato';
import { fakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import { usePotatoState } from '../../../hooks/usePotato';
import { PotatoPage } from './PotatoPage';
import { bot, buttonByText } from './test-helpers';

const app = vi.hoisted(() => ({ calls: [] as [string, unknown][], failStart: false }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(async (cmd: string, args: unknown) => {
    app.calls.push([cmd, args]);
    if (cmd === 'agent_lane_get') return { agents: [{ id: 'claude', label: 'Claude', disabled: false }] };
    if (cmd === 'acp_addon_status') return { addons: [] };
    if (cmd === 'acp_chat_start') {
      if (app.failStart) throw 'it would not start';
      return { pane_id: 'p1' };
    }
    if (cmd === 'potato_computer_mode_get') return { on: false };
    return null;
  }),
}));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = { metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } }, transformCallback: () => 0, invoke: async () => null };
  (window as unknown as Record<string, unknown>).__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
  window.localStorage.clear();
  app.calls.length = 0;
  app.failStart = false;
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

const fish: CompanionView = {
  id: 'fish', name: 'Fish', avatar: 'bit', persona: 'cheerful', agentType: 'claude', agentLabel: 'Claude Code', folder: '/bots/fish', folderName: 'fish',
  state: 'idle', stateLine: 'Here.', paneId: null, needs: null, pendingMemory: 0, nextCheckin: null, restarts: 0, autoStart: false,
} as CompanionView;
const transport = fakePotatoTransport({ bots: [bot()] });
const botSettings = fakeBotSettingsTransport();

function Harness() {
  const potato = usePotatoState(transport);
  if (!potato.state) return null;
  return (
    <PotatoPage state={potato.state as PotatoState} version={potato.version} transport={transport} companionTransport={fakeCompanionTransport({ companions: [fish] })}
      companions={[fish]} openBotId="fish" onOpenBot={() => {}} onChanged={potato.refresh} onCompanionsChanged={() => {}} onNotify={() => {}} onOpenSettings={() => {}}
      claudePlanApi={{ state: async () => 'missing', signIn: async () => {} }} botSettings={botSettings} />
  );
}

const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));
const click = async (el: Element | null | undefined) => {
  await act(async () => (el as HTMLElement).click());
  await settle();
};

it('Claude from the message box menu: asked, started in the helper folder, shown in the thread', async () => {
  await act(async () => root.render(<Harness />));
  await settle();
  await click(host.querySelector('.ck-potato-model-btn'));
  await click([...document.querySelectorAll('[role="menuitemradio"]')].find((r) => r.querySelector('.ck-potato-model-rowname')!.textContent === 'Claude'));
  expect(app.calls.some(([cmd]) => cmd === 'acp_chat_start')).toBe(false);
  await click(buttonByText(document.body, 'Start'));
  expect(app.calls.filter(([cmd]) => cmd === 'acp_chat_start')).toEqual([['acp_chat_start', { agentId: 'claude', folder: '/bots/fish', explicit: true, botId: 'fish' }]]);
  expect(botSettings.calls.filter((c) => c.method === 'setBrain').map((c) => c.args)).toEqual([['fish', 'agents']]);
  // the thread follows that pane
  expect(app.calls).toContainEqual(['acp_chat_state', { paneId: 'p1' }]);
});

// The bot talked to another agent before: its chat's program stops only once the new one is really there.
for (const fails of [false, true]) {
  it(`switching agents ${fails ? 'that fails keeps' : 'stops'} the old chat's program`, async () => {
    app.failStart = fails;
    window.localStorage.setItem('pm.potato.acp.fish.codex', 'old');
    await act(async () => root.render(<Harness />));
    await settle();
    await click(host.querySelector('.ck-potato-model-btn'));
    await click([...document.querySelectorAll('[role="menuitemradio"]')].find((r) => r.querySelector('.ck-potato-model-rowname')!.textContent === 'Claude'));
    expect(app.calls.some(([cmd]) => cmd === 'acp_chat_sleep')).toBe(false);
    await click(buttonByText(document.body, 'Start'));
    expect(app.calls.filter(([cmd]) => cmd === 'acp_chat_sleep')).toEqual(fails ? [] : [['acp_chat_sleep', { paneId: 'old' }]]);
  });
}
