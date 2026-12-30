// @vitest-environment jsdom
// A helper that chats with an agent on this PC cannot run routines or join a team: said where one would be made.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { NewGroupSheet } from './NewGroupSheet';
import { fakeRoutinesTransport } from '../../../lib/potato-routines';
import { RoutinesTab } from './RoutinesTab';
import { buttonByText } from './test-helpers';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => []) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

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
});

describe('a helper that only chats on this PC', () => {
  it('has no New routine button, says why and offers to change the model', async () => {
    const onChangeModel = vi.fn();
    await act(async () => root.render(<RoutinesTab bot={{ id: 'fish', name: 'Fish', brainState: 'agents' }} onChangeModel={onChangeModel} />));
    expect(host.textContent).toContain('cannot run routines or join teams');
    expect(buttonByText(host, 'New routine')).toBeFalsy();
    act(() => buttonByText(host, 'Change model')!.click());
    expect(onChangeModel).toHaveBeenCalled();
  });

  it('says the same for a bot whose brain is an agent on this PC', async () => {
    await act(async () => root.render(<RoutinesTab bot={{ id: 'fish', name: 'Fish', brainState: 'ready', pcAgent: 'Antigravity' }} onChangeModel={() => {}} />));
    expect(host.textContent).toContain('cannot run routines or join teams');
    expect(buttonByText(host, 'New routine')).toBeFalsy();
  });

  it('offers no Run now on a saved routine: the reason is said once, above', async () => {
    const transport = { ...fakeRoutinesTransport(), list: async () => [{ id: 'r1', bot: 'fish', title: 'Sweep', prompt: 'Sweep.', schedule: { kind: 'everyMinutes', minutes: 60 }, summary: 'Every hour', status: 'active' } as never] };
    await act(async () => root.render(<RoutinesTab bot={{ id: 'fish', name: 'Fish', brainState: 'agents' }} transport={transport} onChangeModel={() => {}} />));
    expect(host.textContent).toContain('Sweep');
    expect(buttonByText(host, 'Run now')).toBeFalsy();
  });

  it('cannot be ticked for a team', async () => {
    const onChangeModel = vi.fn();
    const bots = [{ id: 'fish', name: 'Fish', chatOnly: true }, { id: 'owl', name: 'Owl' }];
    await act(async () => root.render(<NewGroupSheet bots={bots} transport={{} as never} onDone={() => {}} onCancel={() => {}} onChangeModel={onChangeModel} />));
    const ticks = document.querySelectorAll<HTMLInputElement>('input[type="checkbox"]');
    expect([ticks[0].disabled, ticks[1].disabled]).toEqual([true, false]);
    act(() => buttonByText(document.body, 'Change model')!.click());
    expect(onChangeModel).toHaveBeenCalledWith('fish');
  });
});
