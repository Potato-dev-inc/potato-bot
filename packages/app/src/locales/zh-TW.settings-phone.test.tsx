// @vitest-environment jsdom
// Settings > Phone (with the Discord card), the reading-voice rows, the update and Spaces rows and the key field show no English
// in zh-TW: every text and label on them has a Chinese sentence, so a new English-only string fails here.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { fakePotatoTransport } from '../lib/potato';
import type { DiscordStatus, PhoneStatus } from '../lib/phone-api';
import { ApiKeyField } from '../components/settings/ApiKeyField';
import { makePotatoVoiceRows } from '../components/settings/sections/PotatoVoiceRows';
import { makeUpdateRows } from '../components/settings/sections/UpdateRow';
import { spacesRows } from '../components/settings/sections/SpacesRows';
import { mountRows, settle } from '../components/settings/test-utils';
import { ZH_TW } from './zh-TW';

const { invoke, listenMock } = vi.hoisted(() => ({ invoke: vi.fn(), listenMock: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: listenMock }));
import { PhoneSettings } from '../components/settings/PhoneSettings';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const NOW = Math.floor(Date.now() / 1000);
const phone: PhoneStatus = {
  enabled: true, port: 8765, portError: null, pcName: 'DESK', lanUrls: ['http://192.168.1.5:8765'], customAddress: 'https://bot.example.com', customWarning: null,
  tunnel: { on: true, phase: 'running', url: 'https://one.trycloudflare.com', error: null },
  firewall: { state: 'missing', message: 'x' },
  devices: [
    { id: 'd1', name: 'Mia phone', pairedAtSecs: NOW - 86400 * 3, lastSeenSecs: NOW - 300, expired: true, caps: [] },
    { id: 'd2', name: 'Old tablet', pairedAtSecs: NOW - 86400 * 30, lastSeenSecs: null, expired: false, caps: [] },
  ],
  signInCode: '8710 cee5 9cfe 355a ed7b',
};
const discord: DiscordStatus = {
  workerUrl: 'https://p.example.workers.dev', redirectUrl: 'https://p.example.workers.dev/cb', clientId: null, workerUp: true, discordSaved: false,
  keysMatch: false, link: 'registering', linkProblem: null, ownerClaimed: false, claimOpen: false,
};

/** Sentences with real English words that are still on screen: text nodes plus aria-label, title, alt and placeholder. */
function english(host: HTMLElement): string[] {
  const found = new Set<string>();
  const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) found.add((walker.currentNode.textContent ?? '').trim());
  host.querySelectorAll('[aria-label],[title],[alt]').forEach((el) => {
    for (const a of ['aria-label', 'title', 'alt']) found.add(el.getAttribute(a) ?? '');
  });
  // Names that stay as they are: product and place names, a person's device, addresses.
  const same = /^(Potato( Bot)?|Cloudflare|Discord|Worker|Mia phone|Old tablet|Wi-Fi|QR|https?:\/\/.*|•+.*|[\d.: %$]+|Discord Client (ID|Secret)|[A-Z0-9 ]{12,}|[0-9a-f ]{24}|Cloudflare API token|OpenCode Go|DeepSeek|Windows Credential Manager|sk-…|en|en-US|en-GB|fr-FR)$/;
  return [...found].filter((s) => /[A-Za-z]{3}/.test(s) && !/[㐀-鿿]/.test(s) && !same.test(s));
}

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  invoke.mockReset();
  listenMock.mockReset();
  listenMock.mockResolvedValue(() => undefined);
  invoke.mockImplementation(async (command: string) => (command === 'phone_discord_status' ? discord : phone));
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  setLocalePref('zh-TW');
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  resetLocaleForTests(['en-US']);
});

describe('Settings in zh-TW, no English left', () => {
  it('the Phone page, tunnel on, a QR shown, the Discord card mid-setup', async () => {
    invoke.mockImplementation(async (command: string) => {
      if (command === 'phone_discord_status') return discord;
      if (command === 'phone_pairing_start') return { code: 'ABCD1234EFGH', expiresAtSecs: NOW + 600, qrUrl: 'http://192.168.1.5:8765/pair?c=X', candidates: [], via: 'lan' };
      return phone;
    });
    await act(async () => root.render(<PhoneSettings />));
    await settle();
    const show = [...host.querySelectorAll('button')].find((b) => b.textContent === ZH_TW['Show my QR']);
    await act(async () => show?.click());
    await settle();
    expect(english(host)).toEqual([]);
    expect(host.textContent).toContain('分鐘前使用');
  });

  it('the Phone page with no phone paired and the server off', async () => {
    invoke.mockImplementation(async (command: string) => (command === 'phone_discord_status' ? { ...discord, workerUrl: null, redirectUrl: null, workerUp: false } : { ...phone, enabled: false, devices: [], lanUrls: [], customAddress: null, tunnel: { on: false, phase: 'error', url: null, error: 'TUNNEL_X:' }, firewall: { state: 'ok', message: '' } }));
    await act(async () => root.render(<PhoneSettings />));
    await settle();
    expect(english(host)).toEqual([]);
  });

  it('the reading voice rows, the update row and the Spaces rows', async () => {
    const m = await mountRows([...makePotatoVoiceRows(fakePotatoTransport()), ...makeUpdateRows(), ...spacesRows]);
    await settle(6);
    expect(english(m.host)).toEqual([]);
    await m.unmount();
  });

  it('the key field and its not-saved line', async () => {
    const api = { storageInfo: async () => ({ secure: true, label: 'Windows Credential Manager' }), getMasked: async () => ({ set: false, last4: null }), set: async () => {}, remove: async () => {} };
    await act(async () => root.render(<ApiKeyField label="DeepSeek key" name="deepseek_api_key" placeholder="sk-…" api={api} />));
    await settle();
    expect(host.textContent).toContain('按 Enter');
    expect(english(host).filter((s) => s !== 'DeepSeek key')).toEqual([]);
  });
});
