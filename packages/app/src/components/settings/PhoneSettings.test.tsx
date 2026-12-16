// @vitest-environment jsdom
// Settings > Phone: devices, revoke, the pairing QR, the tunnel switch and its plain sentence, the new-QR notice,
// the firewall button, the port and address messages, the "Can't connect?" flow, and that no token text shows.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PairingStart, PhoneStatus } from '../../lib/phone-api';
import { buttonByText, byLabel, click, settle, typeInto } from './test-utils';

const { invoke, listenMock } = vi.hoisted(() => ({ invoke: vi.fn(), listenMock: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: listenMock }));

import { PhoneSettings, TUNNEL_SENTENCE } from './PhoneSettings';

const NOW_SECS = Math.floor(Date.now() / 1000);

function baseStatus(over: Partial<PhoneStatus> = {}): PhoneStatus {
  return {
    enabled: true,
    port: 1420,
    portError: null,
    pcName: 'DESK',
    lanUrls: ['http://192.168.1.5:1420'],
    customAddress: null,
    customWarning: null,
    tunnel: { on: false, phase: 'off', url: null, error: null },
    firewall: { state: 'ok', message: '' },
    devices: [
      { id: 'd1', name: 'Mia phone', pairedAtSecs: NOW_SECS - 86400 * 3, lastSeenSecs: NOW_SECS - 300, expired: false, caps: [] },
      { id: 'd2', name: 'Old tablet', pairedAtSecs: NOW_SECS - 86400 * 30, lastSeenSecs: null, expired: false, caps: [] },
    ],
    ...over,
  };
}

const PAIR: PairingStart = {
  code: 'ABCD1234EFGH',
  expiresAtSecs: NOW_SECS + 600,
  qrUrl: 'http://192.168.1.5:1420/pair?c=ONETIMECODE',
  candidates: ['http://192.168.1.5:1420'],
  via: 'lan',
};

let status: PhoneStatus;
let pairVia = 'lan';
let calls: Array<[string, unknown]>;
let failures: Record<string, string>;
let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  status = baseStatus();
  pairVia = 'lan';
  calls = [];
  failures = {};
  listenMock.mockReset();
  listenMock.mockResolvedValue(() => undefined);
  invoke.mockReset();
  invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    calls.push([command, args]);
    if (failures[command]) throw failures[command];
    if (command === 'phone_status') return status;
    if (command === 'phone_pairing_start') return { ...PAIR, via: (args?.via as string) ?? pairVia };
    if (command === 'phone_device_control_set') {
      status = { ...status, devices: status.devices.map((d) => (d.id === args?.deviceId ? { ...d, controlComputer: Boolean(args?.on) } : d)) };
      return status;
    }
    if (command === 'phone_enable') {
      if (failures.enable_port) status = { ...status, portError: 'Port 1420 is taken.' };
      else status = { ...status, enabled: true };
      return status;
    }
    if (command === 'phone_tunnel_set') {
      status = { ...status, tunnel: args?.on ? { on: true, phase: 'running', url: 'https://one.trycloudflare.com', error: null } : { on: false, phase: 'off', url: null, error: null } };
      return status;
    }
    return status;
  });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

const mount = async () => {
  await act(async () => root.render(<PhoneSettings />));
  await settle(3);
};
const commands = (name: string) => calls.filter(([c]) => c === name);
const text = () => host.textContent ?? '';
const modal = () => document.querySelector('[role="dialog"]');
const sheetButton = (label: string) => [...document.querySelectorAll('.st-sheet button')].find((b) => b.textContent?.trim() === label);

describe('Settings > Phone', () => {
  it('lists the paired phones with when they were paired and last used', async () => {
    await mount();
    expect(text()).toContain('Mia phone');
    expect(text()).toContain('Old tablet');
    expect(text()).toContain('Last used 5 minutes ago');
    expect(text()).toContain('Not used yet');
    expect(text()).toContain('Paired');
    expect(text()).toContain('http://192.168.1.5:1420');
  });

  it("has a switch on each phone, \"Can control the bot's computer\", off by default, and the PC saves it through the command", async () => {
    await mount();
    const row = (id: string) => host.querySelector<HTMLElement>(`[data-device="${id}"]`)!;
    const sw = (id: string) => row(id).querySelector<HTMLButtonElement>('[role="switch"]')!;
    expect(text()).toContain("Lets this phone use the mouse and keyboard on your bots' computer.");
    expect(sw('d1').getAttribute('aria-label')).toBe("Can control the bot's computer");
    expect(sw('d1').getAttribute('aria-checked')).toBe('false');
    expect(sw('d2').getAttribute('aria-checked')).toBe('false');
    expect(commands('phone_device_control_set')).toHaveLength(0);
    await click(sw('d1'));
    await settle(2);
    expect(commands('phone_device_control_set')[0][1]).toEqual({ deviceId: 'd1', on: true });
    expect(sw('d1').getAttribute('aria-checked')).toBe('true');
    expect(sw('d2').getAttribute('aria-checked')).toBe('false');
    await click(sw('d1'));
    await settle(2);
    expect(commands('phone_device_control_set')[1][1]).toEqual({ deviceId: 'd1', on: false });
    expect(sw('d1').getAttribute('aria-checked')).toBe('false');
  });

  it('shows a saved yes as on, and a failed save as a plain message with the switch unchanged', async () => {
    status = baseStatus({ devices: baseStatus().devices.map((d) => (d.id === 'd2' ? { ...d, controlComputer: true } : d)) });
    await mount();
    const sw = (id: string) => host.querySelector<HTMLElement>(`[data-device="${id}"] [role="switch"]`)!;
    expect(sw('d2').getAttribute('aria-checked')).toBe('true');
    failures.phone_device_control_set = 'PHONE_NOT_FOUND: That phone is not paired any more.';
    await click(sw('d1'));
    await settle(2);
    expect(text()).toContain('That phone is not paired any more.');
    expect(sw('d1').getAttribute('aria-checked')).toBe('false');
  });

  it('asks before it revokes, and only then calls the command', async () => {
    await mount();
    await click(byLabel(host, 'Revoke Mia phone'));
    expect(modal()?.textContent).toContain('This phone will be signed out at once');
    expect(commands('phone_device_revoke')).toHaveLength(0);
    await click(sheetButton('Cancel'));
    expect(commands('phone_device_revoke')).toHaveLength(0);
    await click(byLabel(host, 'Revoke Mia phone'));
    await click(sheetButton('Revoke'));
    await settle(2);
    expect(commands('phone_device_revoke')[0][1]).toEqual({ deviceId: 'd1' });
  });

  it('shows the QR and the code in groups of four, and starts pairing over the Wi-Fi', async () => {
    await mount();
    await click(buttonByText(host, 'Show my QR'));
    await settle(2);
    const img = host.querySelector<HTMLImageElement>('img[alt="QR code to pair your phone"]');
    expect(img?.src.startsWith('data:image/svg+xml')).toBe(true);
    expect(text()).toContain('ABCD 1234 EFGH');
    expect(text()).toContain('Works once, for 10 minutes');
    expect(text()).toContain('Scan this with your phone camera.');
    expect(commands('phone_pairing_start')[0][1]).toEqual({ via: 'lan', relinkDeviceId: undefined });
    expect(buttonByText(host, 'Get a new code')).toBeTruthy();
  });

  it('pairs through the tunnel when it runs and there is no Wi-Fi address, and shows the way picker only with several ways', async () => {
    status = baseStatus({ lanUrls: [], tunnel: { on: true, phase: 'running', url: 'https://one.trycloudflare.com', error: null } });
    await mount();
    expect(byLabel(host, 'How the phone will reach this PC')).toBeNull();
    await click(buttonByText(host, 'Show my QR'));
    await settle(2);
    expect(commands('phone_pairing_start')[0][1]).toMatchObject({ via: 'tunnel' });
  });

  it('shows a way picker when more than one way is available', async () => {
    status = baseStatus({ tunnel: { on: true, phase: 'running', url: 'https://one.trycloudflare.com', error: null } });
    await mount();
    const select = byLabel<HTMLSelectElement>(host, 'How the phone will reach this PC');
    expect([...select!.options].map((o) => o.textContent)).toEqual(['At home (same Wi-Fi)', 'Away from home']);
  });

  it('Re-link starts pairing for that phone', async () => {
    await mount();
    await click(byLabel(host, 'Re-link Old tablet'));
    await settle(2);
    expect(commands('phone_pairing_start')[0][1]).toMatchObject({ relinkDeviceId: 'd2' });
  });

  it('the tunnel switch asks the plain sentence first; Cancel calls nothing; Turn on calls the command', async () => {
    await mount();
    await click(byLabel(host, 'Use my bot away from home'));
    expect(modal()?.textContent).toContain(TUNNEL_SENTENCE);
    expect(modal()?.textContent).toContain('Cloudflare says this free tunnel is for testing and may stop at any time.');
    await click(sheetButton('Cancel'));
    expect(commands('phone_tunnel_set')).toHaveLength(0);
    await click(byLabel(host, 'Use my bot away from home'));
    await click(sheetButton('Turn on'));
    await settle(2);
    expect(commands('phone_tunnel_set')[0][1]).toEqual({ on: true });
    expect(text()).toContain('https://one.trycloudflare.com');
  });

  it('with the phone server off, the away-from-home switch enables it after the confirm and before the tunnel', async () => {
    status = baseStatus({ enabled: false });
    await mount();
    await click(byLabel(host, 'Use my bot away from home'));
    expect(commands('phone_enable')).toHaveLength(0);
    await click(sheetButton('Turn on'));
    await settle(3);
    const order = calls.map(([c]) => c);
    expect(order).toContain('phone_enable');
    expect(order.indexOf('phone_enable')).toBeLessThan(order.indexOf('phone_tunnel_set'));
    expect(text()).toContain('https://one.trycloudflare.com');
  });

  it('when enabling the phone server fails, the tunnel is not started and the reason is shown', async () => {
    status = baseStatus({ enabled: false });
    failures.phone_enable = 'PORT_TAKEN: Port 1420 is taken.';
    await mount();
    await click(byLabel(host, 'Use my bot away from home'));
    await click(sheetButton('Turn on'));
    await settle(3);
    expect(commands('phone_enable')).toHaveLength(1);
    expect(commands('phone_tunnel_set')).toHaveLength(0);
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('Port 1420 is taken.');
  });

  it('turning the tunnel off needs no question', async () => {
    status = baseStatus({ tunnel: { on: true, phase: 'running', url: 'https://one.trycloudflare.com', error: null } });
    await mount();
    await click(byLabel(host, 'Use my bot away from home'));
    await settle(2);
    expect(modal()).toBeNull();
    expect(commands('phone_tunnel_set')[0][1]).toEqual({ on: false });
  });

  it('shows the tunnel error sentence', async () => {
    status = baseStatus({ tunnel: { on: true, phase: 'error', url: null, error: 'TUNNEL_FAILED: The tunnel program could not start.' } });
    await mount();
    expect(text()).toContain('The tunnel program could not start.');
    expect(text()).not.toContain('TUNNEL_FAILED');
  });

  it('says the address changed and makes a new QR when the tunnel address changes', async () => {
    status = baseStatus({ lanUrls: [], tunnel: { on: true, phase: 'running', url: 'https://one.trycloudflare.com', error: null } });
    listenMock.mockReset();
    let changed: () => void = () => undefined;
    listenMock.mockImplementation(async (_event: string, cb: () => void) => {
      changed = cb;
      return () => undefined;
    });
    await mount();
    await click(buttonByText(host, 'Show my QR'));
    await settle(3);
    expect(commands('phone_pairing_start')).toHaveLength(1);
    status = { ...status, tunnel: { on: true, phase: 'running', url: 'https://two.trycloudflare.com', error: null } };
    await act(async () => changed());
    await settle(4);
    expect(text()).toContain('The address changed. Scan the new QR');
    expect(commands('phone_pairing_start')).toHaveLength(2);
  });

  it('firewall missing: shows the message and the Allow button, which calls the command', async () => {
    status = baseStatus({ firewall: { state: 'missing', message: 'Windows Firewall may block phones on port 1420.' } });
    await mount();
    expect(text()).toContain('port 1420 only');
    expect(text().split('Windows will ask you to confirm')).toHaveLength(2); // said once, not twice
    await click(buttonByText(host, 'Allow in Windows Firewall'));
    await settle(2);
    expect(commands('phone_firewall_allow')).toHaveLength(1);
  });

  it('no Allow button when the firewall is fine', async () => {
    await mount();
    expect(buttonByText(host, 'Allow in Windows Firewall')).toBeUndefined();
  });

  it('shows the plain sentence when the port is taken', async () => {
    failures.phone_set_port = 'PHONE_PORT_IN_USE: Another program is using port 1420. Pick another port.';
    await mount();
    await typeInto(byLabel<HTMLInputElement>(host, 'Port')!, '1421');
    await click(buttonByText(host, 'Save port'));
    await settle(2);
    expect(text()).toContain('Another program is using port 1420. Pick another port.');
    expect(text()).not.toContain('PHONE_PORT_IN_USE');
    expect(commands('phone_set_port')[0][1]).toEqual({ port: 1421 });
  });

  it('says Saving… while the port saves, then Saved, and a failed save shows no Saved', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => (release = resolve));
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      if (command === 'phone_set_port') await gate;
      return original(command, args);
    });
    await mount();
    await typeInto(byLabel<HTMLInputElement>(host, 'Port')!, '1421');
    await click(buttonByText(host, 'Save port'));
    expect(buttonByText(host, 'Saving…')?.disabled).toBe(true);
    release();
    await settle(3);
    expect(buttonByText(host, 'Save port')?.disabled).toBe(false);
    expect(text()).toContain('Saved');
    failures.phone_set_port = 'PHONE_PORT_IN_USE: Another program is using port 1421.';
    await click(buttonByText(host, 'Save port'));
    await settle(2);
    expect(text()).not.toContain('Saved');
    expect(text()).toContain('Another program is using port 1421.');
  });

  it('refuses a port outside 1024 to 65535 without calling the command', async () => {
    await mount();
    await typeInto(byLabel<HTMLInputElement>(host, 'Port')!, '80');
    await click(buttonByText(host, 'Save port'));
    expect(text()).toContain('Pick a number from 1024 to 65535.');
    expect(commands('phone_set_port')).toHaveLength(0);
  });

  it('saves and clears my own address, and shows the warning when it is plain http', async () => {
    status = baseStatus({ customAddress: 'http://myhost:8123', customWarning: 'This address is plain http outside your home network, so the phone token is sent unencrypted.' });
    await mount();
    expect(text()).toContain('sent unencrypted');
    expect(text()).toContain('in front of port 1420');
    await typeInto(byLabel<HTMLInputElement>(host, 'My own address')!, 'https://bot.example.com');
    await click(buttonByText(host, 'Save address'));
    await settle(2);
    expect(commands('phone_set_custom_address')[0][1]).toEqual({ address: 'https://bot.example.com' });
    await click(buttonByText(host, 'Clear'));
    await settle(2);
    expect(commands('phone_set_custom_address')[1][1]).toEqual({ address: null });
  });

  it("the away-from-home switch asks, turns the tunnel on, waits until it runs, then pairs through the tunnel", async () => {
    let polls = 0;
    invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
      calls.push([command, args]);
      if (command === 'phone_tunnel_set') {
        status = { ...status, tunnel: { on: true, phase: 'starting', url: null, error: null } };
        return status;
      }
      if (command === 'phone_status') {
        if (status.tunnel.phase === 'starting') polls += 1;
        if (polls >= 2) status = { ...status, tunnel: { on: true, phase: 'running', url: 'https://one.trycloudflare.com', error: null } };
        return status;
      }
      if (command === 'phone_pairing_start') return { ...PAIR, via: 'tunnel' };
      return status;
    });
    await mount();
    await click(byLabel(host, 'Use my bot away from home'));
    expect(modal()?.textContent).toContain(TUNNEL_SENTENCE);
    expect(commands('phone_tunnel_set')).toHaveLength(0);
    await click(sheetButton('Turn on'));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 2400));
    });
    await settle(3);
    expect(commands('phone_tunnel_set')[0][1]).toEqual({ on: true });
    expect(commands('phone_pairing_start')[0][1]).toMatchObject({ via: 'tunnel' });
    expect(host.querySelector('img[alt="QR code to pair your phone"]')).toBeTruthy();
  }, 15000);

  it('shows the three steps, and when a new phone appears puts the QR away and says it is paired', async () => {
    let changed: () => void = () => undefined;
    listenMock.mockReset();
    listenMock.mockImplementation(async (_e: string, cb: () => void) => {
      changed = cb;
      return () => undefined;
    });
    await mount();
    const states = () => [...host.querySelectorAll('ol[aria-label="Steps"] li')].map((li) => li.getAttribute('data-state'));
    expect(states()).toEqual(['done', 'todo', 'todo']);
    await click(buttonByText(host, 'Show my QR'));
    await settle(2);
    expect(states()).toEqual(['done', 'current', 'todo']);
    status = { ...status, devices: [...status.devices, { id: 'd3', name: 'New phone', pairedAtSecs: NOW_SECS, lastSeenSecs: NOW_SECS, expired: false, caps: [] }] };
    await act(async () => changed());
    await settle(4);
    expect(states()).toEqual(['done', 'done', 'done']);
    expect(text()).toContain('New phone is paired.');
    expect(host.querySelector('img[alt="QR code to pair your phone"]')).toBeNull();
  });

  it('when the phone server is off, Show my QR turns it on first and then shows the QR', async () => {
    status = baseStatus({ enabled: false });
    await mount();
    expect(text()).toContain('Phone access is off');
    await click(buttonByText(host, 'Turn on phone access and show my QR'));
    await settle(3);
    expect(commands('phone_enable')).toHaveLength(1);
    expect(commands('phone_pairing_start')).toHaveLength(1);
    expect(host.querySelector('img[alt="QR code to pair your phone"]')).not.toBeNull();
    expect(text()).not.toContain('Phone access is off');
  });

  it('when turning the server on fails (port taken) it stays on the card with the reason and makes no QR', async () => {
    status = baseStatus({ enabled: false });
    failures.enable_port = '1';
    await mount();
    await click(buttonByText(host, 'Turn on phone access and show my QR'));
    await settle(3);
    expect(commands('phone_pairing_start')).toHaveLength(0);
    expect(text()).toContain('Port 1420 is taken.');
  });

  it('when a re-linked phone comes back (its last-seen moves) it says "is connected again" and puts the QR away', async () => {
    let changed: () => void = () => undefined;
    listenMock.mockReset();
    listenMock.mockImplementation(async (_e: string, cb: () => void) => {
      changed = cb;
      return () => undefined;
    });
    await mount();
    await click(byLabel(host, 'Re-link Mia phone'));
    await settle(2);
    expect(host.querySelector('img[alt="QR code to pair your phone"]')).not.toBeNull();
    await act(async () => changed());
    await settle(3);
    expect(host.querySelector('img[alt="QR code to pair your phone"]')).not.toBeNull(); // not seen yet
    status = { ...status, devices: status.devices.map((d) => (d.id === 'd1' ? { ...d, lastSeenSecs: NOW_SECS } : d)) };
    await act(async () => changed());
    await settle(4);
    expect(text()).toContain('Mia phone is connected again.');
    expect(host.querySelector('img[alt="QR code to pair your phone"]')).toBeNull();
  });

  it('says the PC needs a fix first when the port is taken', async () => {
    status = baseStatus({ portError: 'Port 1420 is taken.', devices: [] });
    await mount();
    expect([...host.querySelectorAll('ol[aria-label="Steps"] li')].map((li) => li.getAttribute('data-state'))).toEqual(['current', 'todo', 'todo']);
  });

  it('marks the last step done when a phone is paired even though the PC still needs a fix', async () => {
    status = baseStatus({ portError: 'Port 1420 is taken.' });
    await mount();
    expect(status.devices.length).toBeGreaterThan(0);
    expect([...host.querySelectorAll('ol[aria-label="Steps"] li')].map((li) => li.getAttribute('data-state'))).toEqual(['current', 'todo', 'done']);
    expect((host.querySelector('ol[aria-label="Steps"]') as HTMLElement).style.listStyle).toBe('decimal');
  });

  it('never shows a token or the one-time link text', async () => {
    await mount();
    await click(buttonByText(host, 'Show my QR'));
    await settle(2);
    expect(text().toLowerCase()).not.toContain('token:');
    expect(text()).not.toContain('ONETIMECODE');
    expect(host.innerHTML).not.toContain('ONETIMECODE');
  });
});
