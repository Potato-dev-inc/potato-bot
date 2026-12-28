// @vitest-environment jsdom
// The first-run welcome: the key step is a button until a key is saved, then it reads done. The computer step shows the
// sandbox's status.
// A bot that needs a key says so in its message box.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { GET_KEY_URL } from '../../../lib/potato';
import { emptyInstall, type SandboxTransport, type SandboxView } from '../../../lib/potato-sandbox';
import { tauri } from '../../../lib/tauri';
import { Welcome } from './Welcome';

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

const button = (label: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === label);

describe('Welcome', () => {
  it('has three steps without a sandbox: key, helper, hello', () => {
    const onNewBot = vi.fn();
    act(() => root.render(<Welcome keySet={false} onNewBot={onNewBot} />));
    expect(host.querySelectorAll('li')).toHaveLength(3);
    act(() => button('New helper')!.click());
    expect(onNewBot).toHaveBeenCalledOnce();
    expect(button('Add key')).toBeDefined();
  });
  it('explains what a key is and opens the key page from Get a key, until a key is saved', () => {
    const open = vi.spyOn(tauri, 'openExternalUrl').mockResolvedValue(undefined as never);
    act(() => root.render(<Welcome keySet={false} onNewBot={() => {}} />));
    expect(host.textContent).toContain('A key is a secret code');
    act(() => button('Get a key')!.click());
    expect(open).toHaveBeenCalledWith(GET_KEY_URL);
    act(() => root.render(<Welcome keySet onNewBot={() => {}} />));
    expect(button('Get a key')).toBeUndefined();
  });
  it('shows the key step as done once a key is saved', () => {
    act(() => root.render(<Welcome keySet onNewBot={() => {}} />));
    expect(button('Add key')).toBeUndefined();
    expect(host.textContent).toContain('AI key saved');
  });
});

const VIEW: SandboxView = {
  state: 'not_installed', reason: null, name: 'pm-sbx-main', desktops: [], activeDesktop: null, idleMinutes: 30, linuxFeature: true,
  restartPending: false, diskBytes: null, hasResetPoint: false, resetPointBytes: null, canContinue: false, install: emptyInstall(),
};
const failedInstall = { ...emptyInstall(), state: 'failed' as const, error: { code: 'X', message: 'NETWORK: no' } };

describe('Welcome, the computer step', () => {
  const onSetUp = vi.fn();
  const onNewBot = vi.fn();
  const continueInstall = vi.fn(async () => {});
  let status: () => Promise<SandboxView>;
  const start = vi.fn(async () => {});
  const transport = { status: () => status(), continueInstall, start } as unknown as SandboxTransport;
  const show = async (view: Partial<SandboxView>, keySet = true) => {
    status = async () => ({ ...VIEW, ...view });
    await act(async () => root.render(<Welcome keySet={keySet} onNewBot={onNewBot} sandbox={transport} onSetUpComputer={onSetUp} />));
  };
  const step = () => host.querySelector('[data-step="computer"]')!;
  const primary = () => [...host.querySelectorAll('.ck-btn--primary')].map((b) => b.textContent);
  beforeEach(() => {
    sessionStorage.clear();
    vi.clearAllMocks();
  });

  it('is step 2 of four, after the key', async () => {
    await show({}, false);
    const steps = [...host.querySelectorAll('li')].map((li) => li.textContent);
    expect(steps).toHaveLength(4);
    expect(steps[0]).toContain('Add your AI key');
    expect(steps[1]).toContain('Set up its computer');
    expect(steps[2]).toContain('Make your helper');
    expect(steps[3]).toContain('Say hello');
    expect(host.textContent).toContain('The second one is optional');
    expect(primary()).toEqual(['Add key']);
  });
  it('not set up: Set up opens the wizard; Later moves the primary button on and keeps the step', async () => {
    await show({});
    expect(step().textContent).toContain('Optional');
    expect(primary()).toEqual(['Set up']);
    act(() => button('Set up')!.click());
    expect(onSetUp).toHaveBeenCalledOnce();
    act(() => button('Later')!.click());
    expect(document.activeElement).toBe(button('New helper'));
    expect(primary()).toEqual(['New helper']);
    expect(button('Set up')).toBeDefined();
    expect(button('Later')).toBeUndefined();
    act(() => root.render(<></>));
    await show({});
    expect(primary()).toEqual(['New helper']);
  });
  it('setting up: shows the progress, Show opens the wizard, the helper is next', async () => {
    await show({ state: 'installing', install: { ...emptyInstall(), state: 'running', percent: 42 } });
    expect(step().textContent).toContain('42%');
    expect(step().textContent).toContain('keeps going');
    act(() => button('Show')!.click());
    expect(onSetUp).toHaveBeenCalledOnce();
    expect(primary()).toEqual(['New helper']);
  });
  it('needs a restart, or virtualization is off: the reason, no button, the other steps work', async () => {
    await show({ restartPending: true, linuxFeature: false, reason: 'Restart your PC to finish, then come back.' });
    expect(step().textContent).toContain('Restart your PC');
    expect(step().querySelector('button')).toBeNull();
    expect(primary()).toEqual(['New helper']);
  });
  it('Linux feature not on yet: still offers Set up, and says so', async () => {
    await show({ linuxFeature: false, reason: "Needs Windows' Linux feature (admin + restart)." });
    expect(step().textContent).toContain('Linux feature');
    expect(button('Set up')).toBeDefined();
  });
  it('cut off: Continue setup carries on', async () => {
    await show({ state: 'incomplete', canContinue: true, install: failedInstall });
    expect(step().textContent).toContain('press Continue setup');
    const go = button('Continue setup')!;
    go.focus();
    await act(async () => go.click());
    expect(continueInstall).toHaveBeenCalledOnce();
    await show({ state: 'installing', install: { ...emptyInstall(), state: 'running' } });
    await act(async () => root.render(<Welcome keySet onNewBot={onNewBot} sandbox={transport} onSetUpComputer={onSetUp} wizardOpen />));
  });
  it('failed with nothing to carry on: the words, and Show opens the wizard', async () => {
    await show({ install: failedInstall });
    expect(step().textContent).toContain('did not get through');
    act(() => button('Show')!.click());
    expect(onSetUp).toHaveBeenCalledOnce();
  });
  it('virtualization off: the reason and no button', async () => {
    await show({ reason: 'Virtualization is turned off on this PC. Turn it on in the BIOS/UEFI settings, then come back.' });
    expect(step().textContent).toContain('Virtualization is turned off');
    expect(step().querySelector('button')).toBeNull();
  });
  it('cut off and cannot be carried on: Show goes to Settings, where Start over is', async () => {
    const opened = vi.fn();
    window.addEventListener('pm:open-settings', opened);
    await show({ state: 'incomplete', canContinue: false });
    expect(step().textContent).toContain('Start over');
    act(() => button('Show')!.click());
    window.removeEventListener('pm:open-settings', opened);
    expect((opened.mock.calls[0]![0] as CustomEvent).detail).toEqual({ tab: 'potato-sandbox' });
    expect(onSetUp).not.toHaveBeenCalled();
  });
  it('stopped by the person: says what is kept', async () => {
    await show({ state: 'incomplete', canContinue: true, install: { ...emptyInstall(), state: 'cancelled' } });
    expect(step().textContent).toContain('Set up was stopped');
    expect(button('Continue setup')).toBeDefined();
  });
  it('set up but it did not start: the words, no check, and Start as the Computer tab has', async () => {
    await show({ state: 'failed', reason: 'The screen did not answer.' });
    expect(step().textContent).toContain('Could not start. The screen did not answer.');
    expect(step().textContent).not.toContain('✓');
    expect(primary()).toEqual(['Start']);
    const go = button('Start')!;
    go.focus();
    status = async () => ({ ...VIEW, state: 'running' });
    await act(async () => go.click());
    expect(start).toHaveBeenCalledOnce();
    expect(step().textContent).toContain('Its computer is ready');
    expect(document.activeElement).toBe(button('New helper'));
  });
  it('a Start that fails says why', async () => {
    start.mockRejectedValueOnce('SANDBOX_START_FAILED: The screen did not answer.');
    await show({ state: 'failed' });
    await act(async () => button('Start')!.click());
    expect(step().querySelector('[role="alert"]')!.textContent).toBe('The screen did not answer.');
  });
  it('done: a check and words', async () => {
    await show({ state: 'stopped' });
    expect(step().textContent).toBe('✓Its computer is ready');
    expect(primary()).toEqual(['New helper']);
  });
  it('the status cannot be read (switch off): no computer step', async () => {
    status = async () => Promise.reject('POTATO_SANDBOX_OFF: The sandbox is switched off.');
    await act(async () => root.render(<Welcome keySet onNewBot={onNewBot} sandbox={transport} />));
    expect(host.querySelectorAll('li')).toHaveLength(3);
  });
});
