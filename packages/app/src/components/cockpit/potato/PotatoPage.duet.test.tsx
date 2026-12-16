// @vitest-environment jsdom
// Screen-level test: with the Labs switch "New look" on the page root gets `ck-potato-duet` and the helpers show the new
// face avatars (with a ring + word status); off, the page is the old look (potato characters, no class).
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const h = vi.hoisted(() => ({ flags: {} as Record<string, boolean> }));
vi.mock('../../../lib/settings', async (orig) => ({ ...(await orig<typeof import('../../../lib/settings')>()), loadSettings: async () => h.flags }));

import { fakeCompanionTransport } from '../../../lib/companion';
import { fakePotatoTransport, type PotatoState } from '../../../lib/potato';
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
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function Harness({ transport }: { transport: ReturnType<typeof fakePotatoTransport> }) {
  const potato = usePotatoState(transport);
  if (!potato.state) return null;
  return (
    <PotatoPage
      state={potato.state as PotatoState}
      version={potato.version}
      transport={transport}
      companionTransport={fakeCompanionTransport({ companions: [] })}
      companions={[]}
      openBotId="fish"
      onOpenBot={() => {}}
      onChanged={() => potato.refresh()}
      onCompanionsChanged={() => {}}
      onNotify={() => {}}
      onOpenSettings={() => {}}
    />
  );
}

async function mount() {
  const transport = fakePotatoTransport({ bots: [bot({ id: 'fish', name: 'Fish', typing: true }), bot({ id: 'potato', name: 'Potato' })], messages: { fish: [], potato: [] } });
  await act(async () => root.render(<Harness transport={transport} />));
  for (let i = 0; i < 4; i++) await act(async () => new Promise((r) => setTimeout(r, 5)));
}

describe('a list row in the New look', () => {
  it('shows a ring + word status and a check on the open row', async () => {
    const { BotListRow } = await import('./BotListRow');
    const { DuetContext } = await import('./HelperAvatar');
    await act(async () =>
      root.render(
        <DuetContext.Provider value>
          <BotListRow bot={bot({ typing: true })} avatar="bit" active mini={false} now={0} menu={false} menuOpen={false} onOpen={() => {}} onMenu={() => {}} routines={{ list: async () => [] } as never} />
        </DuetContext.Provider>,
      ),
    );
    await act(async () => {});
    expect(host.querySelector('.ck-potato-st.is-working .ck-potato-ring')).not.toBeNull();
    expect(host.querySelector('.ck-potato-open-check')).not.toBeNull();
    expect(host.querySelector('svg.ck-potato-ava')?.getAttribute('data-face')).toBe('working');
  });
});

describe('PotatoPage with the New look', () => {
  it('adds the class and draws face avatars and ring + word status while the switch is on', async () => {
    h.flags = { potato_bot_enabled: true, potato_duet_enabled: true };
    await mount();
    expect(host.querySelector('.ck-potato-page')?.classList.contains('ck-potato-duet')).toBe(true);
    expect(host.querySelectorAll('.ck-potato-list svg.ck-potato-ava').length).toBeGreaterThanOrEqual(2);
    expect(host.querySelector('.ck-potato-list svg.pf')).toBeNull();
    // Fish is typing: working face, a ring + word in its row, and the header pill shows the same face.
    expect(host.querySelector('.ck-potato-head-pill svg.ck-potato-ava')?.getAttribute('data-face')).toBe('working');
    expect(host.querySelector('.ck-potato-head-pill .ck-potato-st.is-working .ck-potato-ring')).not.toBeNull();
  });

  it('keeps the old look while the switch is off', async () => {
    h.flags = { potato_bot_enabled: true, potato_duet_enabled: false };
    await mount();
    expect(host.querySelector('.ck-potato-duet')).toBeNull();
    expect(host.querySelector('svg.ck-potato-ava')).toBeNull();
    expect(host.querySelector('.ck-potato-list svg.pf')).not.toBeNull();
  });
});
