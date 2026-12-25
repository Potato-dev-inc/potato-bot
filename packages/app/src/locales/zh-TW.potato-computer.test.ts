// @vitest-environment jsdom
// The Computer tab, the full-window computer, Lend an app and the sandbox words read in Traditional Chinese.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref, t } from '../lib/i18n';
import { COMPUTER_COPY, LEND_COPY, sandboxLine } from '../lib/potato-computer';
import { FILES_COPY, crumbs } from '../lib/potato-files';
import { PANEL_COPY, PANEL_TABS } from '../lib/potato-panel';
import { ALWAYS_INCLUDED, LOOK_LABEL, OS_CHOICES, PANACEA_CHOICE, SIGN_IN_NOTE, STATE_WORD, USE_LABEL, joinWords, plainSandboxError, type SandboxView } from '../lib/potato-sandbox';
import { fakeScreenTransport, headerWords, viewerNote } from '../lib/potatoScreen';
import { lendErrorText } from '../lib/potatoLend';
import { WORK_COPY, elapsedLabel } from '../lib/potato-work';
import { JOBFILES_COPY } from '../components/cockpit/potato/JobFiles';
import { ComputerBanner } from '../components/cockpit/potato/ComputerBanner';
import { ComputerPanel } from '../components/cockpit/potato/ComputerPanel';
import { ZH_TW } from './zh-TW';
import { ZH_TW_POTATO_COMPUTER } from './zh-TW.potato-computer';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
afterEach(() => resetLocaleForTests(['en-US']));

const SRC = resolve(__dirname, '..');
const FILES = [
  'components/cockpit/potato/BotPanel.tsx',
  'components/cockpit/potato/ComputerBanner.tsx',
  'components/cockpit/potato/ComputerClipboard.tsx',
  'components/cockpit/potato/ComputerFiles.tsx',
  'components/cockpit/potato/ComputerLentApps.tsx',
  'components/cockpit/potato/ComputerMaintenance.tsx',
  'components/cockpit/potato/ComputerMode.tsx',
  'components/cockpit/potato/ComputerModeToggle.tsx',
  'components/cockpit/potato/ComputerOverlay.tsx',
  'components/cockpit/potato/ComputerPanel.tsx',
  'components/cockpit/potato/ComputerPreview.tsx',
  'components/cockpit/potato/ComputerTab.tsx',
  'components/cockpit/potato/LendPicker.tsx',
  'components/cockpit/potato/SandboxWizardHost.tsx',
  'components/cockpit/potato/SaveAsFile.tsx',
  'components/cockpit/potato/JobFiles.tsx',
  'components/cockpit/potato/useScreenLink.ts',
  'components/cockpit/potato/useScreenState.ts',
  'lib/potato-computer.ts',
  'lib/potato-sandbox.ts',
  'lib/potato-files.ts',
  'lib/potatoScreen.ts',
  'lib/potatoLend.ts',
  'lib/potato-panel.ts',
  'lib/potato-work.ts',
  'lib/potato-open-work.ts',
];

/** Sentences passed to t() that are deliberately not in a dictionary. None today. */
const EXCEPTIONS: string[] = [];

const CJK = /[一-鿿]/;
const dictionary = (key: string) => key in ZH_TW_POTATO_COMPUTER || key in ZH_TW;

describe('Computer words in zh-TW', () => {
  it('every t() sentence in the computer files has a Chinese entry', () => {
    const missing: string[] = [];
    for (const file of FILES) {
      const source = readFileSync(resolve(SRC, file), 'utf8');
      for (const match of source.matchAll(/\b(?:t|tr)\(\s*('(?:[^'\\\n]|\\.)*'|"(?:[^"\\\n]|\\.)*"|`(?:[^`\\]|\\.)*`)/g)) {
        const key = new Function(`return ${match[1]}`)() as string;
        if (!dictionary(key) && !EXCEPTIONS.includes(key)) missing.push(`${file}: ${key}`);
      }
    }
    expect(missing).toEqual([]);
  });

  it('every plain sentence of the copy objects has a Chinese entry, and the keys of the dictionary keep their {slots}', () => {
    resetLocaleForTests(['en-US']);
    const keep = new Set(['Ubuntu', 'Linux Mint', 'Panacea']);
    const sentences: string[] = [ALWAYS_INCLUDED, SIGN_IN_NOTE, ', ', 'That did not work.'];
    for (const copy of [COMPUTER_COPY, LEND_COPY, PANEL_COPY, FILES_COPY, WORK_COPY, JOBFILES_COPY, STATE_WORD, LOOK_LABEL, USE_LABEL]) {
      for (const value of Object.values(copy)) if (typeof value === 'string' && !keep.has(value)) sentences.push(value);
    }
    sentences.push(...OS_CHOICES.map((o) => o.description), PANACEA_CHOICE.description);
    expect(sentences.filter((s) => !dictionary(s))).toEqual([]);
    for (const [key, zh] of Object.entries(ZH_TW_POTATO_COMPUTER)) {
      const slots = (text: string) => [...text.matchAll(/\{\w+\}/g)].map((m) => m[0]).sort();
      expect({ key, slots: slots(zh) }).toEqual({ key, slots: slots(key) });
    }
  });

  it('copy functions and helpers give Chinese', () => {
    setLocalePref('zh-TW');
    const view = { state: 'stopped', activeDesktop: 'xfce', desktops: ['xfce'], diskBytes: 4 * 1024 ** 3 } as unknown as SandboxView;
    const said = [
      COMPUTER_COPY.screenOf('Potato'),
      COMPUTER_COPY.overlayTitle('Potato'),
      COMPUTER_COPY.confirmTitle('Potato'),
      COMPUTER_COPY.confirmBody('Potato'),
      COMPUTER_COPY.setUpBody('Potato'),
      COMPUTER_COPY.settingUp(41.6),
      COMPUTER_COPY.labsOff('Potato'),
      LEND_COPY.empty('Potato'),
      LEND_COPY.stateFree('Potato'),
      LEND_COPY.stateBot('Potato'),
      LEND_COPY.stateYou('Potato'),
      LEND_COPY.stateNeedsYou('Potato', 'a code'),
      LEND_COPY.stateNeedsYou('Potato', null),
      LEND_COPY.returned('LINE'),
      LEND_COPY.willUse('Potato', 'LINE'),
      LEND_COPY.willUse('Potato', null),
      LEND_COPY.showElevated(2),
      LEND_COPY.lend('LINE'),
      LEND_COPY.lend(null),
      LEND_COPY.restartTitle('LINE'),
      LEND_COPY.restartBody('LINE'),
      LEND_COPY.restarting('LINE'),
      LEND_COPY.pagesHint('Potato'),
      LEND_COPY.webFailed('LINE'),
      LEND_COPY.pictureInstead('LINE'),
      LEND_COPY.didTitle('Potato'),
      LEND_COPY.offerTitle('LINE'),
      PANEL_COPY.noComputer('Potato'),
      PANEL_COPY.needsYou('Potato'),
      FILES_COPY.asleep('Potato'),
      FILES_COPY.downloaded('a.txt'),
      FILES_COPY.uploaded('~/a.txt'),
      WORK_COPY.stoppedAt('x'),
      WORK_COPY.earlier(1),
      WORK_COPY.earlier(3),
      WORK_COPY.exit(2),
      WORK_COPY.worked('8s', 1),
      WORK_COPY.worked('8s', 4),
      JOBFILES_COPY.tooBig(600_000),
      elapsedLabel(500),
      elapsedLabel(8_000),
      elapsedLabel(80_000),
      elapsedLabel(7_500_000),
      headerWords({ enabled: true, phase: 'you', bot: null, cardId: null, reason: null, cardExpiresMs: null }, 'a', 'Potato'),
      headerWords({ enabled: true, phase: 'bot', bot: 'a', cardId: null, reason: null, cardExpiresMs: null }, 'a', 'Potato'),
      headerWords({ enabled: true, phase: 'needs_you', bot: 'b', cardId: null, reason: null, cardExpiresMs: null }, 'a', 'Potato'),
      viewerNote('connecting', null) ?? '',
      viewerNote('failed', 'timeout') ?? '',
      lendErrorText(new Error('window is gone')),
      lendErrorText(new Error('whatever')),
      plainSandboxError(new Error(''), 'That did not work.'),
      sandboxLine(view),
      crumbs('~')[0].label,
      joinWords(['Python', 'Go', 'Rust']),
      ...PANEL_TABS.map((tab) => t(tab.label)),
      ...OS_CHOICES.map((o) => o.description),
    ];
    expect(said.filter((s) => !CJK.test(s))).toEqual([]);
    expect(COMPUTER_COPY.screenOf('Potato')).toContain('Potato');
    expect(COMPUTER_COPY.settingUp(41.6)).toContain('42');
    expect(sandboxLine(view)).toContain('xfce');
    expect(STATE_WORD.stopped).not.toBe('Stopped');
  });

  it('stays English when the language is English', () => {
    expect(COMPUTER_COPY.screenOf('Potato')).toBe('Potato’s screen');
    expect(STATE_WORD.running).toBe('Running');
    expect(LEND_COPY.lend(null)).toBe('Lend this app');
    expect(joinWords(['a', 'b', 'c'])).toBe('a, b and c');
  });

  it('draws the banner and the computer panel in Chinese', async () => {
    setLocalePref('zh-TW');
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    await act(async () => root.render(createElement(ComputerBanner, { botName: 'Potato', reason: null, onOpen: () => {} })));
    expect(host.textContent).toContain('需要你');
    expect(host.textContent).not.toContain('Needs you');
    await act(async () => root.render(createElement(ComputerPanel, { bot: { id: 'a', name: 'Potato' }, transport: fakeScreenTransport() })));
    await act(async () => {});
    expect(host.querySelector('.ck-potato-computer-label')?.textContent).toBe('Potato 的畫面');
    expect(host.querySelector('.ck-potato-computer-state')?.textContent).toBe('未使用');
    expect([...host.querySelectorAll('button')].map((b) => b.textContent)).toContain('接手控制');
    act(() => root.unmount());
    host.remove();
  });
});
