// @vitest-environment jsdom
// Computer mode's screen: the live screen and the slim bar (the computer's name, Send files, Exit computer mode), Exit
// turns the switch off, and files dropped on the window or picked with Send files go to the computer's Uploads folder.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeScreenTransport } from '../../../lib/potatoScreen';
import { fakeSandboxTransport } from '../../../lib/potato-sandbox';
import { KEEP_EVERY_MS } from './useScreenLink';
import { ComputerMode } from './ComputerMode';

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
  open: vi.fn(),
  dropHandler: null as null | ((event: { payload: { type: string; paths?: string[]; position?: { x: number; y: number } } }) => void),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: mocks.open }));
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (cb: typeof mocks.dropHandler) => {
      mocks.dropHandler = cb;
      return () => undefined;
    },
  }),
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const BOT = { id: 'fish', name: 'Fish' };
let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  (window as unknown as { __TAURI_INTERNALS__: object }).__TAURI_INTERNALS__ = {};
  mocks.invoke.mockReset();
  mocks.open.mockReset();
  mocks.listen.mockReset().mockResolvedValue(() => undefined);
  mocks.dropHandler = null;
  // jsdom has no layout: give every box a visible size.
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, right: 1000, bottom: 800, width: 1000, height: 800 } as DOMRect);
  mocks.invoke.mockImplementation(async (command: string) => {
    if (command === 'potato_sandbox_status') return { state: 'running', reason: null };
    if (command === 'potato_computer_mode_get') return { on: true };
    if (command === 'potato_computer_mode_set') return { on: false };
    if (command === 'potato_no_sleep_get') return { on: false, inComputerMode: true, awake: true };
    if (command === 'potato_no_sleep_set') return { on: false, inComputerMode: false, awake: false };
    if (command === 'potato_computer_send_files') {
      return { sent: [{ name: 'a.txt', sandboxPath: '/home/pm/Uploads/a.txt', bytes: 3 }], failed: [] };
    }
    throw new Error(`unexpected ${command}`);
  });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  vi.restoreAllMocks();
  act(() => root.unmount());
  host.remove();
  delete (window as unknown as { __TAURI_INTERNALS__?: object }).__TAURI_INTERNALS__;
});

async function show() {
  const transport = fakeScreenTransport({ phase: 'you' });
  await act(async () => {
    root.render(<ComputerMode bot={BOT} transport={transport} />);
  });
  // Let the link and the saved switch settle.
  await act(async () => {
    await Promise.resolve();
  });
  return transport;
}

function button(text: string): HTMLButtonElement {
  const found = [...host.querySelectorAll('button')].find((b) => b.textContent?.trim() === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
}

describe('ComputerMode', () => {
  it('renders the live screen filling the window, with the bar', async () => {
    await show();
    expect(host.querySelector('section.ck-computer-mode')).not.toBeNull();
    expect(host.querySelector('h2')?.textContent).toBe("Fish's computer");
    expect(host.querySelector('iframe.ck-computer-mode-frame')).not.toBeNull();
    expect(button('Send files')).toBeTruthy();
    expect(button('Exit computer mode')).toBeTruthy();
  });

  it('shows a No sleep toggle that is on by default and turns it off for computer mode', async () => {
    await show();
    expect(button('No sleep').getAttribute('aria-pressed')).toBe('true');
    await act(async () => {
      button('No sleep').click();
    });
    expect(mocks.invoke).toHaveBeenCalledWith('potato_no_sleep_set', { inComputerMode: false });
    expect(button('No sleep').getAttribute('aria-pressed')).toBe('false');
  });

  it('has a Settings button that calls onOpenSettings', async () => {
    const onOpenSettings = vi.fn();
    await act(async () => {
      root.render(<ComputerMode bot={BOT} transport={fakeScreenTransport({ phase: 'you' })} onOpenSettings={onOpenSettings} />);
    });
    await act(async () => {
      button('Settings').click();
    });
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });

  it('Exit computer mode turns the switch off', async () => {
    await show();
    await act(async () => {
      button('Exit computer mode').click();
    });
    expect(mocks.invoke).toHaveBeenCalledWith('potato_computer_mode_set', { on: false });
  });

  it('a file dropped on the window goes to the computer', async () => {
    await show();
    expect(mocks.dropHandler).not.toBeNull();
    await act(async () => {
      mocks.dropHandler?.({ payload: { type: 'drop', paths: ['C:/work/a.txt'], position: { x: 50, y: 50 } } });
      await Promise.resolve();
    });
    expect(mocks.invoke).toHaveBeenCalledWith('potato_computer_send_files', { paths: ['C:/work/a.txt'] });
    expect(host.querySelector('.ck-computer-mode-status')?.textContent).toBe('Sent 1 file to Uploads');
  });

  it('ignores a drop while computer mode is hidden or the drop is off the screen', async () => {
    await show();
    const drop = (x: number) => act(async () => {
      mocks.dropHandler?.({ payload: { type: 'drop', paths: ['C:/work/a.txt'], position: { x, y: 50 } } });
      await Promise.resolve();
    });
    await drop(5000); // off the screen
    vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue({ left: 0, top: 0, right: 0, bottom: 0, width: 0, height: 0 } as DOMRect);
    await drop(0); // hidden: zero-size box
    expect(mocks.invoke).not.toHaveBeenCalledWith('potato_computer_send_files', expect.anything());
  });

  it('Send files picks files and sends them', async () => {
    mocks.open.mockResolvedValue(['C:/work/b.txt']);
    await show();
    await act(async () => {
      button('Send files').click();
      await Promise.resolve();
    });
    expect(mocks.invoke).toHaveBeenCalledWith('potato_computer_send_files', { paths: ['C:/work/b.txt'] });
  });

  it('shows a plain error when the send command is missing', async () => {
    await show();
    mocks.invoke.mockImplementation(async () => {
      throw 'command potato_computer_send_files not found';
    });
    await act(async () => {
      mocks.dropHandler?.({ payload: { type: 'drop', paths: ['C:/work/c.txt'], position: { x: 50, y: 50 } } });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(host.querySelector('.ck-computer-mode-status')?.textContent).toContain('not found');
  });

  it('gives the keyboard to the screen once it has loaded', async () => {
    const focus = vi.spyOn(HTMLIFrameElement.prototype, 'focus');
    await show();
    focus.mockClear();
    const frame = host.querySelector('iframe.ck-computer-mode-frame') as HTMLIFrameElement;
    await act(async () => {
      frame.dispatchEvent(new Event('load'));
    });
    expect(focus).toHaveBeenCalled();
    expect(focus.mock.instances).toContain(frame);
    focus.mockRestore();
  });
});

describe('ComputerMode when the computer is not running', () => {
  async function showWith(sandbox: ReturnType<typeof fakeSandboxTransport>, transport = fakeScreenTransport({ phase: 'you' })) {
    await act(async () => {
      root.render(<ComputerMode bot={BOT} transport={transport} sandbox={sandbox} />);
    });
    await act(async () => {
      await Promise.resolve();
    });
  }
  const text = () => host.querySelector('.ck-computer-mode-note')?.textContent ?? '';

  it('says Starting while it starts and shows the screen by itself when it is ready', async () => {
    const sandbox = fakeSandboxTransport({ status: { state: 'starting' } });
    await showWith(sandbox);
    expect(text()).toContain('Starting your computer…');
    expect(host.querySelector('iframe')).toBeNull();
    expect(host.textContent).not.toContain('Try again');
    await act(async () => {
      sandbox.patch({ state: 'running' });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(host.querySelector('iframe.ck-computer-mode-frame')).not.toBeNull();
  });

  it('stopped: a Start computer button starts it', async () => {
    const sandbox = fakeSandboxTransport({ status: { state: 'stopped' } });
    await showWith(sandbox);
    expect(host.querySelector('iframe')).toBeNull();
    await act(async () => {
      button('Start computer').click();
      await Promise.resolve();
    });
    expect(sandbox.calls.some((c) => c.method === 'start')).toBe(true);
  });

  it('failed: shows the reason and Try again starts it again', async () => {
    const sandbox = fakeSandboxTransport({ status: { state: 'failed', reason: 'The sandbox screen did not start.' } });
    await showWith(sandbox);
    expect(text()).toContain('The sandbox screen did not start.');
    await act(async () => {
      button('Try again').click();
      await Promise.resolve();
    });
    expect(sandbox.calls.some((c) => c.method === 'start')).toBe(true);
  });

  it('running but the screen link is not ready: keeps saying Starting and retries quietly', async () => {
    vi.useFakeTimers();
    try {
      const sandbox = fakeSandboxTransport({ status: { state: 'running' } });
      const transport = fakeScreenTransport({ phase: 'you' });
      transport.failNext('link', 'SCREEN_NOT_RUNNING: The sandbox is not running yet.');
      await showWith(sandbox, transport);
      expect(text()).toContain('Starting your computer…');
      expect(host.textContent).not.toContain('Try again');
      await act(async () => {
        await vi.advanceTimersByTimeAsync(3500);
      });
      expect(host.querySelector('iframe.ck-computer-mode-frame')).not.toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  async function showSeed(seed: Parameters<typeof fakeScreenTransport>[0]) {
    const transport = fakeScreenTransport(seed);
    await act(async () => {
      root.render(<ComputerMode bot={BOT} transport={transport} />);
    });
    await act(async () => {
      await Promise.resolve();
    });
    return transport;
  }

  it('the bot holds the screen: asks first, Take over takes it and reconnects', async () => {
    const transport = await showSeed({ phase: 'bot', bot: 'fish' });
    expect(host.textContent).toContain("You're not in control.");
    expect(host.querySelector('.ck-computer-mode-bar')?.textContent).toContain('is using it');
    // The person watches the bot work through a view-only link, with Take over floating over it.
    expect(host.querySelector('iframe')?.getAttribute('src')).not.toContain('control=1');
    expect(transport.calls.filter((c) => c.method === 'link').map((c) => c.args[1])).toEqual(['view']);
    expect(host.querySelector('.ck-computer-mode-note.is-bar')).not.toBeNull();
    expect(transport.calls.some((c) => c.method === 'takeOver')).toBe(false);
    await act(async () => {
      button('Take over').click();
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(transport.calls.filter((c) => c.method === 'takeOver')).toHaveLength(1);
    expect(host.querySelector('iframe')).not.toBeNull();
    expect(host.textContent).not.toContain("You're not in control.");
    expect(host.querySelector('.ck-computer-mode-bar')?.textContent).toContain('You have control');
  });

  it('the link says take over first: Take over then a new link', async () => {
    const transport = fakeScreenTransport({ phase: 'you' });
    transport.failNext('link', 'SCREEN_NEED_TAKE_OVER: Take over first, then open control.');
    await act(async () => {
      root.render(<ComputerMode bot={BOT} transport={transport} />);
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(host.textContent).toContain("You're not in control.");
    expect(host.textContent).not.toContain('Try again');
    await act(async () => {
      button('Take over').click();
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(transport.calls.filter((c) => c.method === 'takeOver')).toHaveLength(1);
    expect(host.querySelector('iframe')).not.toBeNull();
  });

  it('says how to type when the screen lost the keyboard, and hides it again when it is back', async () => {
    await showSeed({ phase: 'you' });
    // Settle the link and the viewer status the way the viewer posts it.
    const frame = host.querySelector('iframe')!;
    await act(async () => {
      window.dispatchEvent(
        new MessageEvent('message', { data: { type: 'pm-sbx-screen-status', status: 'connected' }, origin: 'http://127.0.0.1:41999', source: frame.contentWindow }),
      );
    });
    expect(host.textContent).not.toContain('Click the screen to type');
    vi.useFakeTimers();
    try {
      await act(async () => {
        button('Send files').focus();
        document.dispatchEvent(new FocusEvent('focusin'));
        await vi.advanceTimersByTimeAsync(5);
      });
      expect(host.textContent).toContain('Click the screen to type');
      await act(async () => {
        frame.focus();
        document.dispatchEvent(new FocusEvent('focusin'));
        await vi.advanceTimersByTimeAsync(5);
      });
      expect(host.textContent).not.toContain('Click the screen to type');
    } finally {
      vi.useRealTimers();
    }
  });

  it('nobody holds the screen: computer mode takes it by itself', async () => {
    const transport = await showSeed({ phase: 'free' });
    expect(transport.calls.filter((c) => c.method === 'takeOver')).toHaveLength(1);
    expect(host.querySelector('iframe')).not.toBeNull();
  });

  it('the status call fails: says so with Try again, not Starting for ever', async () => {
    const sandbox = { ...fakeSandboxTransport({ status: { state: 'stopped' } }), status: () => Promise.reject(new Error('boom')) };
    await showWith(sandbox as ReturnType<typeof fakeSandboxTransport>);
    expect(text()).not.toContain('Starting your computer…');
    expect(host.textContent).toContain('Try again');
  });

  it('the lease ran out after the first take-over: offers Take over, not a blank screen', async () => {
    const transport = await showSeed({ phase: 'free' });
    await act(async () => {
      transport.set({ phase: 'free' });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(host.querySelector('.ck-computer-mode-note')?.textContent).toContain("You're not in control.");
    expect(button('Take over')).toBeTruthy();
  });

  it('renews the lease on a timer while open and in control', async () => {
    vi.useFakeTimers();
    try {
      const transport = await showSeed({ phase: 'you' });
      await act(async () => {
        vi.advanceTimersByTime(KEEP_EVERY_MS * 2 + 10);
      });
      expect(transport.calls.filter((c) => c.method === 'keep').length).toBeGreaterThanOrEqual(2);
    } finally {
      vi.useRealTimers();
    }
  });
});
