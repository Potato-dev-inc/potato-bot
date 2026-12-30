// @vitest-environment jsdom
// A chat brought back after a restart is shown stopped; only the person's press starts it.
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it, vi } from 'vitest';
import type { CockpitApi } from '../../hooks/useCockpit';
import type { AcpChatApi, AcpChatState } from '../../lib/acpChat';
import { AcpChatDock } from './AcpChatDock';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

it('shows Continue and starts only from it', async () => {
  const state = { phase: 'dormant', notStarted: true, closed: false, turnInFlight: false, waits: [], agent: 'claude', label: 'Claude' } as unknown as AcpChatState;
  const restart = vi.fn(async () => {});
  const api = { state: async () => state, watch: async () => () => {}, restart } as unknown as AcpChatApi;
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  await act(async () => root.render(<AcpChatDock c={{ asked: { questions: [] } } as unknown as CockpitApi} paneId="p1" paneName="Claude" api={api} />));
  await act(async () => void (await new Promise((done) => setTimeout(done, 0))));
  expect(restart).not.toHaveBeenCalled();
  const button = [...host.querySelectorAll('button')].find((b) => b.textContent === 'Continue')!;
  await act(async () => button.click());
  expect(restart).toHaveBeenCalledWith('p1');
  act(() => root.unmount());
  host.remove();
});
