// @vitest-environment jsdom
// "Open in a terminal" always leads somewhere: the terminal is one press away, and a missing program is said.
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import { type CompanionView } from '../../../lib/companion';
import { fakePotatoTransport } from '../../../lib/potato';
import { ThreadView } from './ThreadView';
import { bot } from './test-helpers';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => null) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
vi.mock('../../chat/SessionChatPanel', () => ({ SessionChatPanel: () => <div data-testid="chat" /> }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

async function draw(extra: Partial<Parameters<typeof ThreadView>[0]>) {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  const transport = fakePotatoTransport();
  await act(async () =>
    root.render(
      <ThreadView bot={bot({ brainState: 'agents' })} messages={[]} settings={(await transport.state()).settings} avatar="bit" agentLabel="Claude Code"
        transport={transport} onOpenSettings={() => {}} onNotify={() => {}} onChanged={() => {}} {...extra} />,
    ),
  );
  return { host, done: () => (act(() => root.unmount()), host.remove()) };
}
const named = (host: HTMLElement, name: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === name);

it('a terminal helper offers its terminal even before anything says it asks', async () => {
  const open = vi.fn();
  const { host, done } = await draw({ companionPaneId: 'p1', panes: [{ id: 'p1', agentType: 'claude', status: 'idle' }], onOpenPane: open });
  await act(async () => named(host, 'Open terminal')!.click());
  expect(open).toHaveBeenCalledWith('p1');
  expect(host.textContent).not.toContain('about the computer'); // no computer is set up
  done();
});

it('a program that is not there is said, with a way to try again', async () => {
  const companion = { id: bot().id, state: 'stopped', stateLine: 'This agent is not installed on this computer.' } as CompanionView;
  const start = vi.fn();
  const { host, done } = await draw({ companion, onStartAgent: start });
  expect(host.textContent).toContain('not installed on this computer');
  await act(async () => named(host, 'Try again')!.click());
  expect(start).toHaveBeenCalledTimes(1);
  done();
});

it('a sleeping terminal helper says so and starts on one press', async () => {
  const companion = { id: bot().id, state: 'sleeping', stateLine: 'Sleeping' } as CompanionView;
  const start = vi.fn();
  const { host, done } = await draw({ companion, onStartAgent: start });
  expect(host.textContent).not.toContain('no agent chat yet');
  expect(start).not.toHaveBeenCalled();
  await act(async () => named(host, 'Start')!.click());
  expect(start).toHaveBeenCalledTimes(1);
  done();
});
