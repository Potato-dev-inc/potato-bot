// @vitest-environment jsdom
// Settings > Phone > Sign in with Discord: setup (with the account picker), secrets cleared and never shown back,
// the redirect address and Copy, claim and change owner, the status line, and the error sentence.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DiscordApi, DiscordSetupArgs, DiscordSetupResult, DiscordStatus } from '../../lib/phone-api';
import { buttonByText, byLabel, click, settle, typeInto } from './test-utils';
import { CLAIM_WAIT_MS, CONNECT_POLL_MS, DISCORD_POLL_MS, DiscordLoginCard } from './DiscordLoginCard';

const TOKEN = 'cf-token-SECRET-123';
const SECRET = 'discord-SECRET-456';

const base = (over: Partial<DiscordStatus> = {}): DiscordStatus => ({
  workerUrl: null, redirectUrl: null, clientId: null, workerUp: false, discordSaved: false, keysMatch: true,
  link: 'waiting', linkProblem: null, ownerClaimed: false, claimOpen: false, ...over,
});

let status: DiscordStatus;
let setupAnswers: Array<DiscordSetupResult | string>;
let setupCalls: DiscordSetupArgs[];
let connectCalls: Array<string | undefined>;
let connectAnswers: Array<DiscordSetupResult | string>;
let connectGate: Promise<void>;
let cancelConnect: ReturnType<typeof vi.fn>;
let api: DiscordApi & { claim: ReturnType<typeof vi.fn>; reset: ReturnType<typeof vi.fn> };
let host: HTMLDivElement;
let root: Root;

const mount = async () => {
  await act(async () => root.render(<DiscordLoginCard api={api} />));
  await settle();
};
const input = (label: string) => byLabel<HTMLInputElement>(host, label)!;

beforeEach(() => {
  status = base();
  setupAnswers = [];
  setupCalls = [];
  connectCalls = [];
  connectAnswers = [];
  connectGate = Promise.resolve();
  cancelConnect = vi.fn(async () => undefined);
  const claim = vi.fn(async () => undefined);
  const reset = vi.fn(async () => undefined);
  api = {
    discordStatus: async () => status,
    discordSetup: async (args) => {
      setupCalls.push(args);
      const a = setupAnswers.shift() ?? { status: 'done', url: 'https://w.example.workers.dev' };
      if (typeof a === 'string') throw a;
      return a;
    },
    discordClaim: claim,
    discordOwnerReset: reset,
    discordConnect: async (accountId) => {
      connectCalls.push(accountId);
      const a = connectAnswers.shift() ?? { status: 'done', url: 'https://w.example.workers.dev' };
      if (typeof a === 'string') throw a;
      await connectGate;
      return a;
    },
    discordConnectCancel: cancelConnect,
    claim,
    reset,
  };
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

describe('DiscordLoginCard', () => {
  it('Connect Cloudflare is one button; the token field hides under the fold; Connected as shows the account', async () => {
    await mount();
    expect(host.querySelector('details')!.textContent).toContain('Use an API token instead');
    expect(host.querySelector('details')!.hasAttribute('open')).toBe(false);
    status = base({ accountName: 'Maya Home', workerUp: true, redirectUrl: 'https://w/cb' });
    await click(buttonByText(host, 'Connect Cloudflare'));
    await settle();
    expect(connectCalls).toEqual([undefined]);
    expect(setupCalls).toEqual([]);
    expect(host.textContent).toContain('Connected as Maya Home');
    expect(buttonByText(host, 'Connect again')).toBeTruthy();
  });

  it('shows each stage while connecting, and Cancel asks the PC to stop', async () => {
    let release!: () => void;
    connectGate = new Promise<void>((r) => (release = r));
    await mount();
    await click(buttonByText(host, 'Connect Cloudflare'));
    expect(host.textContent).toContain('Getting Cloudflare tools…');
    status = base({ connectStage: 'browser' });
    await act(async () => void (await new Promise((r) => setTimeout(r, CONNECT_POLL_MS + 50))));
    expect(host.textContent).toContain('Waiting for you to press Allow in the browser…');
    status = base({ connectStage: 'setup' });
    await act(async () => void (await new Promise((r) => setTimeout(r, CONNECT_POLL_MS + 50))));
    expect(host.textContent).toContain('Setting up…');
    await click(buttonByText(host, 'Cancel'));
    expect(cancelConnect).toHaveBeenCalledTimes(1);
    release();
    await settle();
    expect(buttonByText(host, 'Connect Cloudflare')).toBeTruthy();
  });

  it('a connect error shows the sentence and the button comes back; several accounts use the picker without a token', async () => {
    connectAnswers = ['LOGIN_TIMED_OUT: Cloudflare was not allowed in time.'];
    await mount();
    await click(buttonByText(host, 'Connect Cloudflare'));
    await settle();
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('Cloudflare was not allowed in time.');
    connectAnswers = [{ status: 'pick_account', accounts: [{ id: 'a1', name: 'Home' }, { id: 'a2', name: 'Work' }] }];
    await click(buttonByText(host, 'Connect Cloudflare'));
    await settle();
    status = base({ accountName: 'Work' });
    await click(host.querySelector<HTMLInputElement>('input[value="a2"]')!);
    await click(buttonByText(host, 'Use this account'));
    await settle();
    expect(setupCalls).toEqual([{ accountId: 'a2' }]);
  });

  it('with Cloudflare connected, saving the Discord app sends no token at all', async () => {
    status = base({ redirectUrl: 'https://w/cb', workerUp: true, accountName: 'Maya Home' });
    await mount();
    await typeInto(input('Discord Client ID'), '1234');
    await typeInto(input('Discord Client Secret'), SECRET);
    await click(buttonByText(host, 'Save Discord app'));
    await settle();
    expect(setupCalls).toEqual([{ clientId: '1234', clientSecret: SECRET }]);
    expect(host.innerHTML).not.toContain(SECRET);
  });

  it('sets up with the token, then clears it', async () => {
    await mount();
    await typeInto(input('Cloudflare API token'), TOKEN);
    expect(input('Cloudflare API token').type).toBe('password');
    status = base({ redirectUrl: 'https://w.example.workers.dev/cb', workerUp: true });
    await click(buttonByText(host, 'Set up'));
    await settle();
    expect(setupCalls).toEqual([{ token: TOKEN }]);
    expect(input('Cloudflare API token').value).toBe('');
    expect(host.innerHTML).not.toContain(TOKEN);
  });

  it('asks which account when there are several, then calls again with it', async () => {
    setupAnswers = [{ status: 'pick_account', accounts: [{ id: 'a1', name: 'Home' }, { id: 'a2', name: 'Work' }] }];
    await mount();
    await typeInto(input('Cloudflare API token'), TOKEN);
    await click(buttonByText(host, 'Set up'));
    await settle();
    expect(host.textContent).toContain('Which Cloudflare account?');
    await click(host.querySelector('input[value="a2"]'));
    await click(buttonByText(host, 'Use this account'));
    await settle();
    expect(setupCalls).toEqual([{ token: TOKEN }, { token: TOKEN, accountId: 'a2' }]);
    expect(host.textContent).not.toContain('Which Cloudflare account?');
  });

  it('shows the redirect address with Copy and the steps', async () => {
    status = base({ redirectUrl: 'https://w.example.workers.dev/cb' });
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    await mount();
    const field = input('Redirect address');
    expect(field.value).toBe('https://w.example.workers.dev/cb');
    expect(field.readOnly).toBe(true);
    expect(host.textContent).toContain('Add Redirect');
    await click(buttonByText(host, 'Copy'));
    expect(writeText).toHaveBeenCalledWith('https://w.example.workers.dev/cb');
    expect(buttonByText(host, 'Copied')).toBeTruthy();
  });

  it('saves the Discord app and never shows the secret back', async () => {
    status = base({ redirectUrl: 'https://w/cb', workerUp: true });
    await mount();
    await click(buttonByText(host, 'Save Discord app'));
    expect(host.textContent).toContain('Press Connect Cloudflare first, or paste an API token.');
    await typeInto(input('Cloudflare API token'), TOKEN);
    await typeInto(input('Discord Client ID'), '1234');
    await typeInto(input('Discord Client Secret'), SECRET);
    expect(input('Discord Client Secret').type).toBe('password');
    await click(buttonByText(host, 'Save Discord app'));
    await settle();
    expect(setupCalls).toEqual([{ token: TOKEN, clientId: '1234', clientSecret: SECRET }]);
    expect(input('Discord Client Secret').value).toBe('');
    expect(input('Cloudflare API token').value).toBe('');
    expect(host.innerHTML).not.toContain(SECRET);
    expect(host.textContent).toContain('Saved');
  });

  it('claims, then shows the owner and asks before changing it', async () => {
    status = base({ workerUp: true, discordSaved: true, link: 'linked' });
    await mount();
    status = { ...status, ownerClaimed: true }; // what the browser claim will have done by the time we refresh
    await click(buttonByText(host, 'Claim with my Discord'));
    await settle();
    expect(api.claim).toHaveBeenCalledTimes(1);
    expect(host.textContent).toContain('Owner: claimed');
    await click(buttonByText(host, 'Change owner'));
    expect(api.reset).not.toHaveBeenCalled();
    expect(host.textContent).toContain('Change the owner?');
    await click([...host.querySelectorAll('.st-sheet button')].find((b) => b.textContent === 'Change owner'));
    await settle();
    expect(api.reset).toHaveBeenCalledTimes(1);
  });

  it('shows the three facts, the link problem and the keys warning', async () => {
    status = base({ workerUp: true, discordSaved: true, keysMatch: false, link: 'failed', linkProblem: 'Cloudflare said no.' });
    await mount();
    const facts = host.querySelector('ul')!.textContent!;
    expect(facts).toContain('Worker up: yes');
    expect(facts).toContain('Link registered: no (Cloudflare said no.)');
    expect(facts).toContain('Owner claimed: no');
    expect(host.textContent).toContain('Press Set up again');
  });

  it('shows the error sentence without the code', async () => {
    setupAnswers = ['TOKEN_BAD: That Cloudflare token was not accepted.'];
    await mount();
    await typeInto(input('Cloudflare API token'), TOKEN);
    await click(buttonByText(host, 'Set up'));
    await settle();
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('That Cloudflare token was not accepted.');
  });

  const stepStates = () => [...host.querySelectorAll('.st-step')].map((li) => li.getAttribute('data-state'));

  it('reads as five numbered steps and shows where each one stands', async () => {
    await mount();
    expect([...host.querySelectorAll('.st-step strong')].map((e) => e.textContent)).toEqual([
      '1. Connect Cloudflare', '2. Set up the Worker (automatic)', '3. Add the Redirect address in Discord', '4. Save your Discord app keys', '5. Claim this PC with your Discord',
    ]);
    expect(stepStates()).toEqual(['next', 'later', 'later', 'later', 'later']);
    await typeInto(input('Cloudflare API token'), TOKEN);
    expect(stepStates()).toEqual(['done', 'next', 'later', 'later', 'later']);
    const remount = async () => {
      await act(async () => root.unmount());
      root = createRoot(host);
      await mount();
    };
    status = base({ workerUrl: 'https://w.example.workers.dev', redirectUrl: 'https://w.example.workers.dev/cb', workerUp: true });
    await remount();
    expect(stepStates()).toEqual(['done', 'done', 'next', 'later', 'later']);
    status = base({ workerUp: true, discordSaved: true, ownerClaimed: true, redirectUrl: 'https://w/cb' });
    await remount();
    expect(stepStates()).toEqual(['done', 'done', 'done', 'done', 'done']);
  });

  it('copies the Worker address and the Redirect address, each with its own Copied', async () => {
    status = base({ workerUrl: 'https://w.example.workers.dev', redirectUrl: 'https://w.example.workers.dev/cb', workerUp: true });
    const writeText = vi.fn(async () => undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    await mount();
    const copyButtons = [...host.querySelectorAll('button')].filter((b) => b.getAttribute('aria-label')?.startsWith('Copy'));
    expect(copyButtons.map((b) => b.getAttribute('aria-label'))).toEqual(['Copy: Worker address', 'Copy: Redirect address']);
    await click(copyButtons[0]);
    expect(writeText).toHaveBeenLastCalledWith('https://w.example.workers.dev');
    await click(copyButtons[1]);
    expect(writeText).toHaveBeenLastCalledWith('https://w.example.workers.dev/cb');
    expect(copyButtons.map((b) => b.textContent)).toEqual(['Copy', 'Copied']);
  });

  it('a failed status call shows a plain line and Try again, never the script error', async () => {
    let calls = 0;
    api.discordStatus = async () => {
      calls += 1;
      if (calls === 1) throw new TypeError("Cannot read properties of undefined (reading 'invoke')");
      return status;
    };
    await mount();
    const alert = host.querySelector('[role="alert"]')!.textContent!;
    expect(alert).toBe('Could not read the Discord sign-in status.');
    expect(host.textContent).not.toContain('Cannot read properties');
    await click(buttonByText(host, 'Try again'));
    await settle();
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(buttonByText(host, 'Try again')).toBeUndefined();
  });

  it('after Claim it says to finish in the browser and notices the owner by itself', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    try {
      status = base({ workerUp: true, discordSaved: true, link: 'linked' });
      await mount();
      await click(buttonByText(host, 'Claim with my Discord'));
      await settle();
      expect(host.textContent).toContain('Finish in the browser window');
      status = { ...status, ownerClaimed: true };
      await act(async () => {
        vi.advanceTimersByTime(3100);
      });
      await settle();
      expect(host.textContent).toContain('Owner: claimed');
      expect(host.textContent).not.toContain('Finish in the browser window');
    } finally {
      vi.useRealTimers();
    }
  });

  it('stops polling the Worker when a claim is never finished', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval', 'setTimeout', 'clearTimeout'] });
    try {
      status = base({ workerUp: true, discordSaved: true, link: 'linked' });
      const polls = vi.fn(async () => status);
      api.discordStatus = polls;
      await mount();
      await click(buttonByText(host, 'Claim with my Discord'));
      await act(async () => {
        vi.advanceTimersByTime(CLAIM_WAIT_MS + 100);
      });
      expect(host.textContent).not.toContain('Finish in the browser window');
      const after = polls.mock.calls.length;
      await act(async () => {
        vi.advanceTimersByTime(DISCORD_POLL_MS * 5);
      });
      expect(polls.mock.calls.length).toBe(after);
    } finally {
      vi.useRealTimers();
    }
  });
});
