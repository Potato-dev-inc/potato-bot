// @vitest-environment jsdom
// The cockpit's main view with computer mode: on, the window shows ComputerMode for the open bot instead of the Potato
// page; off, the Potato page. Everything around it is stubbed.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({ computerOn: false }));

vi.mock('./hooks/useCockpit', () => ({
  useCockpit: () => ({ registry: { panes: new Map(), paneList: [] }, theme: 'light', toasts: [], notify: () => undefined }),
}));
vi.mock('./hooks/useCompanions', () => ({ useCompanions: () => ({ companions: [], refresh: () => undefined }) }));
vi.mock('./hooks/usePotato', () => ({
  usePotatoState: () => ({ state: { enabled: true, bots: [{ id: 'fish', name: 'Fish', unread: 0 }], settings: {} }, version: 0, refresh: () => undefined }),
  readOpenBot: () => 'fish',
  writeOpenBot: () => undefined,
}));
vi.mock('./hooks/useComputerMode', () => ({
  useComputerMode: () => ({ on: mocks.computerOn, ready: true, busy: false, set: async () => mocks.computerOn }),
}));
vi.mock('./components/cockpit/potato/useGroupsOn', () => ({ useGroupsOn: () => false }));
vi.mock('./components/cockpit/potato/useLendOn', () => ({ useLendOn: () => false }));
vi.mock('./components/cockpit/potato/ComputerMode', () => ({
  ComputerMode: ({ bot, onOpenSettings }: { bot: { name: string }; onOpenSettings?: () => void }) => (
    <div data-testid="computer-mode">
      <span data-testid="cm-name">{bot.name}</span>
      <button type="button" data-testid="cm-settings" onClick={onOpenSettings}>Settings</button>
    </div>
  ),
}));
vi.mock('./components/cockpit/SettingsView', () => ({
  SettingsView: ({ onBack }: { onBack: () => void }) => <button type="button" data-testid="settings-view" onClick={onBack}>back</button>,
}));
vi.mock('./components/cockpit/potato/PotatoPage', () => ({
  PotatoPage: ({ onOpenSettings }: { onOpenSettings?: () => void }) => <button type="button" data-testid="potato-page" onClick={onOpenSettings} />,
}));
vi.mock('./components/cockpit/potato/model', () => ({ totalUnread: () => 0, pickOpenBot: (bots: { id: string }[], id: string | null) => bots.find((b) => b.id === id) ?? bots[0] ?? null }));
vi.mock('./components/cockpit/PotatoPaneView', () => ({ PotatoPaneView: () => null }));
vi.mock('./components/updates/AppUpdateHost', () => ({ AppUpdateHost: () => null }));
vi.mock('./components/cockpit/SpacesRow', () => ({ SpacesRow: () => null }));
vi.mock('./lib/spaces', () => ({ useSpacesEnabled: () => false }));
vi.mock('./lib/cockpit-api', () => ({ cockpitApi: { onView: async () => () => undefined } }));
vi.mock('./lib/companion', () => ({ tauriCompanionTransport: {} }));
vi.mock('./lib/potato', () => ({ tauriPotatoTransport: {} }));
vi.mock('./lib/potatoScreen', () => ({ tauriScreenTransport: {} }));
vi.mock('./lib/potato-sandbox', () => ({ tauriSandboxTransport: {} }));
vi.mock('./lib/openSettingsAt', () => ({ registerSettingsOpener: () => undefined }));
vi.mock('./lib/settings-entry', () => ({ resolveSettingsTab: () => null }));

import CockpitApp from './CockpitApp';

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

async function mount() {
  await act(async () => {
    root.render(<CockpitApp />);
  });
}

describe('CockpitApp with computer mode', () => {
  it('on: the screen for the open bot replaces the Potato page', async () => {
    mocks.computerOn = true;
    await mount();
    expect(host.querySelector('[data-testid="cm-name"]')?.textContent).toBe('Fish');
    expect(host.querySelector('[data-testid="potato-page"]')).toBeNull();
  });

  it('on: no app sidebar, the screen takes the whole window', async () => {
    mocks.computerOn = true;
    await mount();
    expect(host.querySelector('aside.ck-sidebar')).toBeNull();
    expect(host.querySelector('.cockpit')?.classList.contains('ck-cockpit--computer')).toBe(true);
  });

  it('off: the Potato page has no app sidebar, its bot list is the sidebar', async () => {
    mocks.computerOn = false;
    await mount();
    expect(host.querySelector('aside.ck-sidebar')).toBeNull();
    expect(host.querySelector('.cockpit')?.classList.contains('ck-cockpit--potato')).toBe(true);
  });

  it('off: the Potato page is shown', async () => {
    mocks.computerOn = false;
    await mount();
    expect(host.querySelector('[data-testid="computer-mode"]')).toBeNull();
    expect(host.querySelector('[data-testid="potato-page"]')).not.toBeNull();
  });
  it('Settings from computer mode opens over it, keeps the screen mounted, and Back returns to it', async () => {
    mocks.computerOn = true;
    await mount();
    const screen = host.querySelector('[data-testid="computer-mode"]');
    expect(screen).not.toBeNull();
    await act(async () => (host.querySelector('[data-testid="cm-settings"]') as HTMLElement).click());
    await act(async () => undefined);
    expect(host.querySelector('[data-testid="settings-view"]')).not.toBeNull();
    // Same DOM node, only hidden: no reconnect.
    expect(host.querySelector('[data-testid="computer-mode"]')).toBe(screen);
    expect(host.querySelector('.ck-computer-host')?.hasAttribute('hidden')).toBe(true);
    await act(async () => (host.querySelector('[data-testid="settings-view"]') as HTMLElement).click());
    expect(host.querySelector('[data-testid="settings-view"]')).toBeNull();
    expect(host.querySelector('[data-testid="computer-mode"]')).toBe(screen);
    expect(host.querySelector('.ck-computer-host')?.hasAttribute('hidden')).toBe(false);
    expect(host.querySelector('.cockpit')?.classList.contains('ck-cockpit--computer')).toBe(true);
  });

  it('Settings from the Potato page keeps the page mounted (hidden): the bot screen is not reconnected on Back', async () => {
    mocks.computerOn = false;
    await mount();
    const page = host.querySelector('[data-testid="potato-page"]');
    await act(async () => (page as HTMLElement).click());
    expect(host.querySelector('[data-testid="settings-view"]')).not.toBeNull();
    expect(host.querySelector('[data-testid="potato-page"]')).toBe(page);
    expect(host.querySelector('.ck-potato-keep')?.hasAttribute('hidden')).toBe(true);
    await act(async () => (host.querySelector('[data-testid="settings-view"]') as HTMLElement).click());
    expect(host.querySelector('[data-testid="potato-page"]')).toBe(page);
    expect(host.querySelector('.ck-potato-keep')?.hasAttribute('hidden')).toBe(false);
  });

  it('Ctrl+, opens Settings from the Potato page, and pressed again goes back', async () => {
    mocks.computerOn = false;
    await mount();
    const press = () => act(async () => void window.dispatchEvent(new KeyboardEvent('keydown', { key: ',', ctrlKey: true, bubbles: true, cancelable: true })));
    await press();
    expect(host.querySelector('[data-testid="settings-view"]')).not.toBeNull();
    await press();
    expect(host.querySelector('[data-testid="settings-view"]')).toBeNull();
    expect(host.querySelector('.ck-potato-keep')?.hasAttribute('hidden')).toBe(false);
  });
});
