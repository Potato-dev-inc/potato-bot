// @vitest-environment jsdom
// Screen-level test: the Potato Bot page with the Job handoff switch on shows the waiting job above the chat; off, nothing.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const h = vi.hoisted(() => ({ flags: { potato_bot_enabled: true, potato_handoff_enabled: true } as Record<string, boolean>, fake: null as unknown }));
vi.mock('../../../lib/settings', async (orig) => ({ ...(await orig<typeof import('../../../lib/settings')>()), loadSettings: async () => h.flags }));
vi.mock('../../../lib/potato-handoff', async (orig) => ({ ...(await orig<typeof import('../../../lib/potato-handoff')>()), tauriHandoffTransport: new Proxy({}, { get: (_t, k) => (h.fake as Record<string, unknown>)[k as string] }) }));

import { fakeCompanionTransport } from '../../../lib/companion';
import { fakePotatoTransport, type PotatoState } from '../../../lib/potato';
import { fakeHandoffTransport } from '../../../lib/potato-handoff';
import { usePotatoState } from '../../../hooks/usePotato';
import { PotatoPage } from './PotatoPage';
import { bot } from './test-helpers';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  h.fake = fakeHandoffTransport({
    jobs: [{ id: 'j1', connId: 'c1', connName: 'Claude Code', kind: 'job', title: 'tidy the notes', goal: 'sort them', links: [], roles: [], status: 'waiting', createdAt: 1, updatedAt: 1, talk: [], suggestedBot: 'fish' }],
  });
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function Harness({ potatoTransport }: { potatoTransport: ReturnType<typeof fakePotatoTransport> }) {
  const potato = usePotatoState(potatoTransport);
  if (!potato.state) return null;
  return (
    <PotatoPage
      state={potato.state as PotatoState}
      version={potato.version}
      transport={potatoTransport}
      companionTransport={fakeCompanionTransport({ companions: [] })}
      companions={[]}
      openBotId={null}
      onOpenBot={() => {}}
      onChanged={() => potato.refresh()}
      onCompanionsChanged={() => {}}
      onNotify={() => {}}
      onOpenSettings={() => {}}
    />
  );
}

async function mount() {
  const potatoTransport = fakePotatoTransport({ bots: [bot({ id: 'fish', name: 'Fish' }), bot({ id: 'potato', name: 'Potato' })], messages: { fish: [], potato: [] } });
  await act(async () => root.render(<Harness potatoTransport={potatoTransport} />));
  for (let i = 0; i < 4; i++) await act(async () => new Promise((r) => setTimeout(r, 5)));
}

describe('PotatoPage with job handoff', () => {
  it('shows the waiting job above the chat while the switch is on', async () => {
    h.flags = { potato_bot_enabled: true, potato_handoff_enabled: true };
    await mount();
    const card = host.querySelector('[aria-label="Claude Code wants to hand you a job"]');
    expect(card).not.toBeNull();
    expect(card?.textContent).toContain('tidy the notes');
    expect((card?.querySelector('select') as HTMLSelectElement).value).toBe('fish');
    // above the chat, inside the same main column
    const main = host.querySelector('.ck-potato-main') as HTMLElement;
    expect(main.contains(card)).toBe(true);
    expect(main.firstElementChild?.classList.contains('ck-potato-handoff')).toBe(true);
  });

  it('shows nothing while the switch is off', async () => {
    h.flags = { potato_bot_enabled: true, potato_handoff_enabled: false };
    await mount();
    expect(host.querySelector('.ck-potato-handoff')).toBeNull();
    expect(host.textContent).not.toContain('wants to hand you a job');
    expect(host.textContent).toContain('Fish');
  });
});
