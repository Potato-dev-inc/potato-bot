// @vitest-environment jsdom
// Render sweep: the real screens in zh-TW, with every text, aria-label, title, alt and placeholder read off the page. A sentence with
// real English words in it that is not a name fails here. (Static counterpart: zh-TW.coverage.test.ts.)
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Settings } from '@puppet-master/shared';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { useState } from 'react';
import { fakeCompanionTransport, type CompanionView } from '../lib/companion';
import { fakeBotSettingsTransport } from '../lib/potato-botsettings';
import { fakeScreenTransport } from '../lib/potatoScreen';
import { usePotatoState } from '../hooks/usePotato';
import { PotatoPage } from '../components/cockpit/potato/PotatoPage';
import '../components/cockpit/potato/BotPanel';
import { bot, msg, you } from '../components/cockpit/potato/test-helpers';
import type { FakePotatoTransport, PotatoState } from '../lib/potato';
import { SpacesRow } from '../components/cockpit/SpacesRow';
import { UpdateNoticeView } from '../components/updates/UpdateNotice';
import { SettingsPanel, type SettingsApi } from '../components/SettingsPanel';
import { fakePotatoTransport } from '../lib/potato';
import type { SecretsApi } from '../lib/secrets';
import { fakeSandboxTransport } from '../lib/potato-sandbox';
import { fakeMcpTransport } from '../lib/potato-mcp';
import { fakeUsageTransport, type UsageReport } from '../lib/potato-usage';
import { makeSandboxRows } from '../components/settings/sandbox/SandboxRows';
import { makePotatoVoiceRows } from '../components/settings/sections/PotatoVoiceRows';
import { makeUpdateRows } from '../components/settings/sections/UpdateRow';
import { makePotatoRows } from '../components/settings/sections/PotatoSection';
import { mountRows, settle } from '../components/settings/test-utils';
import { COVERAGE_ALLOW } from './zh-TW.coverage-allow';

const { invoke, listenMock } = vi.hoisted(() => ({ invoke: vi.fn(), listenMock: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/api/event', () => ({ listen: listenMock }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/** Every visible English sentence: text nodes plus aria-label, title, alt and placeholder. */
export function englishOn(host: HTMLElement): string[] {
  const found = new Set<string>();
  const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) found.add((walker.currentNode.textContent ?? '').trim());
  host.querySelectorAll('[aria-label],[title],[alt],[placeholder]').forEach((el) => {
    for (const a of ['aria-label', 'title', 'alt', 'placeholder']) found.add(el.getAttribute(a) ?? '');
  });
  return [...found].filter((s) => /[A-Za-z]{3}/.test(s) && !/[㐀-鿿]/.test(s) && !COVERAGE_ALLOW.test(s));
}

const none = { messages: 0, tokens: 0, costNano: 0, sandboxActions: 0 };
const USAGE: UsageReport = {
  today: '2026-12-09', limitCents: 200, sandboxActionsPerDay: 3000, total: { ...none, messages: 12, tokens: 9000, costNano: 12_000_000 }, todayTotal: { ...none, messages: 2 },
  days: [{ ...none, date: '2026-12-08', messages: 10 }, { ...none, date: '2026-12-09', messages: 2 }],
  bots: [{ id: 'b1', name: 'Potato', total: { ...none, messages: 12 }, today: { ...none, messages: 2 }, days: [] }],
} as UsageReport;

const NOW = Math.floor(Date.now() / 1000);
const PHONE = {
  enabled: true, port: 8765, portError: null, pcName: 'DESK', lanUrls: ['http://192.168.1.5:8765'], customAddress: null, customWarning: null,
  tunnel: { on: false, phase: 'off', url: null, error: null }, firewall: { state: 'missing', message: 'x' },
  devices: [{ id: 'd1', name: '小美的手機', pairedAtSecs: NOW - 86400 * 3, lastSeenSecs: NOW - 300, expired: false, caps: [] }],
};
const DISCORD = { workerUrl: null, redirectUrl: null, clientId: null, workerUp: false, discordSaved: false, keysMatch: false, link: 'registering', linkProblem: null, ownerClaimed: false, claimOpen: false };

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  invoke.mockReset();
  listenMock.mockReset();
  listenMock.mockResolvedValue(() => undefined);
  invoke.mockImplementation(async (command: string) => {
    if (command === 'phone_discord_status') return DISCORD;
    if (command.startsWith('phone_')) return PHONE;
    return Object.assign([], { on: false }); // an empty list that also answers like the computer-mode status
  });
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

const api: SettingsApi = {
  load: async () => ({ theme: 'dark', potato_bot_enabled: true, potato_sandbox_enabled: true, spaces_enabled: true, acp_chat_enabled: true, model_bridge_enabled: true }) as Settings,
  patch: async () => ({}) as Settings,
  subscribe: () => () => {},
};

describe('render sweep: Settings in zh-TW', { timeout: 90000 }, () => {
  for (const page of ['phone', 'later'] as const) {
    it(`the ${page} page`, async () => {
      await act(async () => root.render(<SettingsPanel open api={api} initialTab={page} />));
      for (let i = 0; i < 150 && !host.querySelector('input[type="search"]'); i += 1) await act(async () => void (await new Promise((r) => setTimeout(r, 20))));
      await settle(8);
      if (process.env.SWEEP_LOG) console.log('SWEEP', page, JSON.stringify(englishOn(host)));
      expect(englishOn(host)).toEqual([]);
    });
  }

  it('the Potato Bot page and every sheet its buttons open', async () => {
    const secrets: SecretsApi = {
      storageInfo: async () => ({ secure: true, label: 'Windows Credential Manager' }),
      getMasked: async () => ({ set: false, last4: null }),
      set: async () => {},
      remove: async () => {},
    };
    const found: string[] = [];
    const names: string[] = [];
    // One fresh mount per button: click it, let the sheet or panel it opens settle, read the English off the page.
    for (let at = -1; at < 40; at += 1) {
      const potato = fakePotatoTransport();
      const m = await mountRows([...makePotatoRows(potato, secrets, fakeUsageTransport(USAGE), fakeMcpTransport()), ...makePotatoVoiceRows(potato), ...makeSandboxRows(fakeSandboxTransport()), ...makeUpdateRows()], { settings: { potato_bot_enabled: true, potato_sandbox_enabled: true } as never });
      await settle(6);
      const buttons = [...document.querySelectorAll<HTMLButtonElement>('button')].filter((b) => !b.disabled);
      if (at >= 0) {
        if (at >= buttons.length) {
          await m.unmount();
          break;
        }
        names.push((buttons[at].textContent || buttons[at].getAttribute('aria-label')) ?? '');
        await act(async () => buttons[at].click());
        await settle(6);
      }
      for (const s of englishOn(document.body)) found.push(`${at < 0 ? 'page' : `click ${at} ${names[at]}`}: ${s}`);
      await m.unmount();
    }
    if (process.env.SWEEP_LOG) console.log('SWEEP potato', JSON.stringify([...new Set(found)], null, 1));
    expect([...new Set(found)]).toEqual([]);
  });
});

(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

function PageHarness({ transport }: { transport: FakePotatoTransport }) {
  const potato = usePotatoState(transport);
  const [openId, setOpenId] = useState<string | null>('fish');
  if (!potato.state) return null;
  return (
    <PotatoPage
      state={potato.state as PotatoState}
      version={potato.version}
      transport={transport}
      companionTransport={fakeCompanionTransport({ companions: [] as CompanionView[] })}
      companions={[]}
      openBotId={openId}
      onOpenBot={setOpenId}
      onChanged={potato.refresh}
      onCompanionsChanged={() => {}}
      onNotify={() => {}}
      onOpenSettings={() => {}}
      screenTransport={fakeScreenTransport()}
      botSettings={fakeBotSettingsTransport()}
    />
  );
}

describe('render sweep: the Potato Bot page in zh-TW', { timeout: 90000 }, () => {
  it('the list, the thread, the panel and each panel tab', async () => {
    window.localStorage.clear();
    const found: string[] = [];
    const fresh = () =>
      fakePotatoTransport({
        bots: [bot({ name: 'Potato', id: 'fish', lastLine: '你好', lastAt: Date.now() - 60000 }), bot({ id: 'b2', name: '小蜜', unread: 2, openCards: 1 })],
        messages: { fish: [you('你好'), msg({ text: '你好！有什麼可以幫你？', from: { kind: 'bot', name: 'Potato' } })] },
      });
    for (let at = -2; at < 80; at += 1) {
      await act(async () => root.render(<PageHarness transport={fresh()} />));
      await settle(6);
      const tabsAll = [...document.querySelectorAll<HTMLElement>('[role="tab"]')];
      if (at === -2) {
        for (const s of englishOn(document.body)) found.push(`page: ${s}`);
        continue;
      }
      // open the panel, then click the at-th tab (-1: just the panel)
      const toggle = document.querySelector<HTMLButtonElement>('.ck-potato-panel-toggle');
      if (toggle) await act(async () => toggle.click());
      await settle(4);
      const tabs = [...document.querySelectorAll<HTMLElement>('.ck-potato-panel [role="tab"]')];
      const buttons = [...document.querySelectorAll<HTMLButtonElement>('button')].filter((b) => !b.disabled);
      if (at === -1) {
        for (const s of englishOn(document.body)) found.push(`panel: ${s}`);
        for (let i = 0; i < tabs.length; i += 1) {
          await act(async () => tabs[i].click());
          await settle(4);
          for (const s of englishOn(document.body)) found.push(`tab ${tabs[i].textContent}: ${s}`);
        }
        continue;
      }
      void tabsAll;
      if (at >= buttons.length) break;
      const label = buttons[at].textContent || buttons[at].getAttribute('aria-label') || '';
      if (/刪除|移除|重設|重新開始|登出/.test(label)) continue;
      await act(async () => buttons[at].click());
      await settle(4);
      for (const s of englishOn(document.body)) found.push(`click ${at} ${label}: ${s}`);
    }
    if (process.env.SWEEP_LOG) console.log('SWEEP page', JSON.stringify([...new Set(found)], null, 1));
    expect([...new Set(found)]).toEqual([]);
  });
});

describe('render sweep: the shell and the update notice in zh-TW', () => {
  it('the Spaces row and every phase of the update notice', async () => {
    await act(async () => root.render(<SpacesRow enabled open={false} onOpen={() => {}} />));
    expect(host.textContent).toBe('空間');
    const base = { offer: { version: '1.2.0' }, busyBots: ['a', 'b'], error: '更新沒有裝好', update: async () => {}, dismissWarning: () => {} };
    for (const phase of ['available', 'warn', 'installing', 'error'] as const) {
      await act(async () => root.render(<UpdateNoticeView state={{ ...base, phase } as never} />));
      expect(host.textContent, phase).toMatch(/[㐀-鿿]/);
      expect(englishOn(host), phase).toEqual([]);
    }
  });
});
