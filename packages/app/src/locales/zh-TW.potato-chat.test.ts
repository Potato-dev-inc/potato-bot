// @vitest-environment jsdom
// The Potato Bot chat (messages, cards, job bar, composer, welcome) reads in Traditional Chinese, and every sentence the
// chat files pass to t() or keep in a copy object has a translation.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { createElement, act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { getLocale, resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { BRAIN_LABEL, COPY, PERSONA_LABEL, STATE_WORD, brainStateWord, errorSentence, formatWhen, moodLine } from '../lib/potato';
import { COMPOSER_COPY, helpText, slashItems } from '../lib/potato-composer';
import { FIRST_RUN_CHOICES, VOICES, firstRunScript } from '../lib/potato-firstrun';
import { STARTERS, STARTER_COPY } from '../lib/potato-starters';
import { FAILURES, PLAIN_VERBS, THREAD_COPY, TOOL_LABELS, activityTitle, clockLabel, dayLabel, failedStepOffer, toolStep } from '../lib/potato-thread';
import { WORK_COPY, elapsedLabel } from '../lib/potato-work';
import { BOT_TALK_COPY } from '../components/cockpit/potato/BotTalkCards';
import { answeredLine, DECISION_COPY } from '../components/cockpit/potato/DecisionCard';
import { JOB_COPY } from '../components/cockpit/potato/JobBar';
import { DecisionCard } from '../components/cockpit/potato/DecisionCard';
import { FileCard } from '../components/cockpit/potato/FileCard';
import { Welcome } from '../components/cockpit/potato/Welcome';
import { LOGIN_COPY } from '../components/cockpit/potato/LoginCard';
import { UNDO_COPY } from '../components/cockpit/potato/UndoToast';
import { ZH_TW } from './zh-TW';
import { fakePotatoTransport } from '../lib/potato';
import { ZH_TW_POTATO_CHAT } from './zh-TW.potato-chat';

afterEach(() => resetLocaleForTests(['en-US']));

const FILES = [
  ...['MessageRow', 'Transcript', 'DecisionCard', 'ChoiceCard', 'TypingRow', 'UndoToast', 'FileCard', 'WorkSteps', 'ToolActivity', 'JobBar', 'BrainStateCard', 'HelperCard', 'LoginCard', 'PlotCard', 'BotTalkCards', 'Welcome', 'KeyPath', 'PlanStopCard', 'ComputerStep', 'FirstMessage', 'StarterPicker', 'Separators', 'Reactions', 'HoverActions', 'SpeakButton', 'ThreadView', 'ThreadHeader', 'Composer', 'ComposerPickers', 'PotatoPage', 'PotatoLayout', 'ResizeHandle'].map((n) => `components/cockpit/potato/${n}.tsx`),
  ...['potato', 'potato-brains', 'potato-composer', 'potato-firstrun', 'potato-starters', 'potato-thread', 'potato-work'].map((n) => `lib/${n}.ts`),
];

/** t('...') literals that are not meant to be in the dictionary (none today). */
const EXCEPTIONS: string[] = [];

const LITERAL = /\bt\(\s*(?:'((?:[^'\\]|\\.)*)'|"((?:[^"\\]|\\.)*)"|`((?:[^`\\$]|\\.)*)`)/g;

function literals(path: string): string[] {
  const source = readFileSync(join(process.cwd(), 'src', path), 'utf8');
  const out: string[] = [];
  for (const m of source.matchAll(LITERAL)) out.push((m[1] ?? m[2] ?? m[3]).replace(/\\(['"`\\])/g, '$1'));
  return out;
}

const strings = (o: object): string[] => Object.values(o).filter((v): v is string => typeof v === 'string');
const has = (key: string) => key in ZH_TW_POTATO_CHAT || key in ZH_TW;

describe('chat dictionary coverage', () => {
  it('every t() literal in the chat files has a Traditional Chinese entry', () => {
    const missing = FILES.flatMap((f) => literals(f).map((l) => `${f}: ${l}`.replace(/^(.*?): /, '$1\t'))).filter((row) => {
      const text = row.split('\t')[1];
      return !has(text) && !EXCEPTIONS.includes(text);
    });
    expect(missing).toEqual([]);
  });

  it('every sentence kept in a copy object or a table has an entry', () => {
    const tables: string[] = [
      ...strings(COMPOSER_COPY), ...strings(STARTER_COPY), ...strings(DECISION_COPY), ...strings(UNDO_COPY), ...strings(JOB_COPY),
      ...strings(LOGIN_COPY), ...strings(BOT_TALK_COPY), ...strings(WORK_COPY), ...strings(COPY), ...strings(THREAD_COPY),
      ...Object.values(TOOL_LABELS), ...Object.values(FAILURES), ...Object.values(PLAIN_VERBS), ...Object.values(STATE_WORD), ...Object.values(BRAIN_LABEL),
      ...Object.values(PERSONA_LABEL),
      ...FIRST_RUN_CHOICES.flatMap((c) => [c.label, c.text]),
      ...Object.values(VOICES).flatMap((v) => [v.chat, v.project, v.computer, v.question]),
      ...STARTERS.flatMap((s) => [s.name, s.doing]),
    ];
    // Names that stay as they are in every language.
    const same = new Set(['DeepSeek', 'OpenCode Go', 'Potato', 'Ctrl+Shift+B']);
    expect(tables.filter((s) => !same.has(s) && !has(s))).toEqual([]);
  });

  it('has no dictionary entry that the English never uses twice (no empty values)', () => {
    expect(Object.entries(ZH_TW_POTATO_CHAT).filter(([, v]) => v.trim() === '')).toEqual([]);
  });
});

describe('chat in zh-TW', () => {
  it('stays English by default', () => {
    expect(brainStateWord('ready')).toBe('Running');
    expect(PERSONA_LABEL.pro).toBe('Professional');
    expect(THREAD_COPY.needsAnswer(2)).toBe('2 things need you');
    expect(answeredLine('allow_once', [])).toBe('Allowed once.');
  });

  it('shows the brain state, persona names, mood, errors and costs in Chinese', () => {
    setLocalePref('zh-TW');
    expect(brainStateWord('ready')).toBe('執行中');
    expect(PERSONA_LABEL.fish).toBe('小魚');
    expect(PERSONA_LABEL.potato).toBe('Potato');
    expect(PERSONA_LABEL.pro).toBe('專業');
    expect(moodLine({ mood: 'genki', intensity: 1, energy: 72.2, hunger: 0 })).toContain('72');
    expect(errorSentence('Potato', 'NETWORK')).toBe('Potato 無法連上網路。');
    expect(COPY.typing('Potato')).toBe('Potato 正在輸入…');
  });

  it('shows the pill, the job bar and the answered card lines in Chinese', () => {
    setLocalePref('zh-TW');
    expect(THREAD_COPY.needsAnswer(1)).toBe('1 件事需要你');
    expect(THREAD_COPY.needsAnswer(3)).toBe('3 件事需要你');
    expect(JOB_COPY.steps(2)).toBe('已完成 2 個步驟');
    expect(UNDO_COPY.undo).toBe('復原');
    expect(answeredLine('allow_once', [])).toBe('已允許一次。');
    expect(answeredLine('1', ['A', 'B'])).toBe('你選了：B。');
    expect(firstRunScript('fish', 'Fishy', true).points).toHaveLength(3);
    expect(firstRunScript('fish', 'Fishy', true).greeting).toContain('Fishy');
    expect(slashItems()[0].hint).toBe('用小魚的口吻說話');
    expect(helpText()).toContain('/help');
    expect(COMPOSER_COPY.tooManyFiles(4)).toBe('最多只能附加 4 個檔案。');
  });

  it('shows tool steps and the failed-step offer in Chinese', () => {
    setLocalePref('zh-TW');
    const step = toolStep({ id: '1', text: 'Fish used computer_observe: ok, saw Fake desktop' })!;
    expect(step.label).toBe('看了畫面');
    expect(activityTitle([step])).toBe('用了電腦 · 1 個步驟');
    const failed = toolStep({ id: '2', text: 'Fish used browser_navigate: failed LEASE_LOST' })!;
    expect(failed.summary).toBe('畫面換人了。');
    expect(failedStepOffer([failed])?.text).toBe('無法開啟頁面');
    expect(activityTitle([step, step])).toContain('2 個步驟');
    expect(WORK_COPY.worked('1m 20s', 4)).toContain('4 個步驟');
    expect(elapsedLabel(80_000)).toBe('1 分 20 秒');
  });

  it('formats times and days with the app language, English unchanged', () => {
    const now = new Date(2026, 9, 30, 16, 30).getTime();
    const todayAt = new Date(2026, 9, 30, 16, 2).getTime();
    const other = new Date(2026, 9, 12, 9, 5).getTime();
    expect(getLocale()).toBe('en');
    expect(formatWhen(other, now)).toBe('Oct 12');
    expect(clockLabel(todayAt)).toBe('4:02 PM');
    expect(dayLabel(other, now)).toBe('Oct 12');
    setLocalePref('zh-TW');
    expect(formatWhen(todayAt, now)).toContain('4:02');
    expect(formatWhen(todayAt, now)).toMatch(/下午/);
    expect(formatWhen(other, now)).toBe('10月12日');
    expect(clockLabel(todayAt)).toMatch(/下午/);
    expect(dayLabel(other, now)).toBe('10月12日');
    expect(dayLabel(now, now)).toBe('今天');
  });
});

describe('chat components in zh-TW', () => {
  const draw = (node: Parameters<ReturnType<typeof createRoot>['render']>[0]) => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    const host = document.createElement('div');
    const root = createRoot(host);
    act(() => root.render(node));
    return { text: () => host.textContent ?? '', done: () => act(() => root.unmount()) };
  };

  it('Welcome shows the first screen in Chinese, and in English by default', () => {
    const props = { transport: fakePotatoTransport({ bots: [] }), keyState: { set: false, last4: null }, onNewBot: () => {}, onChanged: () => {}, claudeApi: { state: () => new Promise<never>(() => {}), signIn: async () => {} } };
    const en = draw(createElement(Welcome, props));
    expect(en.text()).toContain('Make a helper that works for you');
    en.done();
    setLocalePref('zh-TW');
    const zh = draw(createElement(Welcome, props));
    expect(zh.text()).toContain('建立一個幫你做事的小幫手');
    expect(zh.text()).toContain('這些我都沒有');
    expect(zh.text()).toContain('正在檢查這台電腦…');
    zh.done();
  });

  it('an answered decision card says what was chosen in Chinese, with the time', () => {
    setLocalePref('zh-TW');
    const at = new Date(2026, 9, 30, 16, 2).getTime();
    const card = draw(
      createElement(DecisionCard, { botName: 'Potato', card: { kind: 'approval', why: '', choices: [] }, text: 'npm test', answer: 'allow_once', answeredAt: at, onAnswer: async () => {} }),
    );
    expect(card.text()).toContain('已允許一次。');
    card.done();
  });

  it('the file card buttons read Open and Save in Chinese', () => {
    setLocalePref('zh-TW');
    const noop = () => Promise.reject(new Error('x'));
    const card = draw(
      createElement(FileCard, {
        botId: 'b',
        file: { id: 'f', name: 'a.txt', kind: 'text', size: 5 } as never,
        files: { open: noop, download: noop } as never,
      }),
    );
    expect(card.text()).toContain('開啟');
    expect(card.text()).toContain('儲存');
    card.done();
  });
});
