// @vitest-environment jsdom
// The way in and the way back: Ctrl+K lists "Search chats"; the page searches every chat; a result opens that bot's thread,
// reads it back far enough to contain the message, and marks the message.
import { act, useState } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { fakeCompanionTransport } from '../../../lib/companion';
import { fakePotatoTransport, type FakePotatoTransport, type PotatoState } from '../../../lib/potato';
import { fakeSearchTransport, type SearchHit } from '../../../lib/potato-search';
import { usePotatoState } from '../../../hooks/usePotato';
import { PotatoPage } from './PotatoPage';
import './SearchChatsPage';
import { bot, msg } from './test-helpers';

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

const settle = () => act(async () => new Promise((r) => setTimeout(r, 5)));

function Harness({ transport, search }: { transport: FakePotatoTransport; search: ReturnType<typeof fakeSearchTransport> }) {
  const potato = usePotatoState(transport);
  const [openId, setOpenId] = useState<string | null>('fish');
  if (!potato.state) return null;
  return (
    <PotatoPage
      state={potato.state as PotatoState}
      version={potato.version}
      transport={transport}
      companionTransport={fakeCompanionTransport({ companions: [] })}
      companions={[]}
      openBotId={openId}
      onOpenBot={setOpenId}
      onChanged={potato.refresh}
      onCompanionsChanged={() => {}}
      onNotify={() => {}}
      onOpenSettings={() => {}}
      searchTransport={search}
    />
  );
}

function press(init: KeyboardEventInit) {
  act(() => {
    window.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
  });
}

describe('Ctrl+K palette and the shortcuts sheet', () => {
  it('hides archived bots, lists the shortcuts action, and Ctrl+/ opens the sheet', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ id: 'fish', name: 'Fish' }), bot({ id: 'old', name: 'Oldie', archived: true })], messages: {} });
    act(() => {
      root.render(<Harness transport={transport} search={fakeSearchTransport([])} />);
    });
    await settle();
    press({ key: 'k', ctrlKey: true });
    const labels = [...document.querySelectorAll('.ck-potato-palette-label')].map((n) => n.textContent);
    expect(labels).toContain('Fish');
    expect(labels).not.toContain('Oldie');
    expect(labels).toContain('Keyboard shortcuts');
    press({ key: 'Escape' });
    expect(document.querySelector('.ck-potato-palette')).toBeNull();
    press({ key: '/', ctrlKey: true });
    expect(document.querySelector('.ck-potato-shortcuts')?.textContent).toContain('Ctrl+N');
  });

  it('lists Open computer for the open bot, and Ctrl+K stays out of another open dialog', async () => {
    const transport = fakePotatoTransport({ bots: [bot({ id: 'fish', name: 'Fish' })], messages: {} });
    act(() => {
      root.render(<Harness transport={transport} search={fakeSearchTransport([])} />);
    });
    await settle();
    press({ key: 'k', ctrlKey: true });
    expect([...document.querySelectorAll('.ck-potato-palette-label')].map((n) => n.textContent)).toContain('Open its computer');
    press({ key: 'Escape' });

    const other = document.createElement('div');
    other.setAttribute('aria-modal', 'true');
    document.body.appendChild(other);
    press({ key: 'k', ctrlKey: true });
    expect(document.querySelector('.ck-potato-palette')).toBeNull();
    other.remove();
    press({ key: 'k', ctrlKey: true });
    expect(document.querySelector('.ck-potato-palette')).not.toBeNull();
    press({ key: 'k', ctrlKey: true });
    expect(document.querySelector('.ck-potato-palette')).toBeNull();
  });
});
