// @vitest-environment jsdom
// Group "more" in zh-TW: the bot list, groups, routines, artifacts, search, palette, Settings rows for Potato Bot and the phone page.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { act } from 'react';
import { getLocale, resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { ARTIFACT_COPY, KIND_LABEL } from '../lib/potato-artifacts';
import { LIST_COPY, listTime } from '../lib/potato-list';
import { PALETTE_COPY } from '../lib/potato-palette';
import { LIST_NEXT_COPY, ROUTINE_COPY, ROUTINE_EXAMPLES, WAIT_COPY, nextLookWords, routineStatusLine } from '../lib/potato-routines';
import { ROOM_COPY, ROOM_ERROR_TEXT, roomProblem } from '../lib/potato-rooms';
import { SEARCH_COPY } from '../lib/potato-search';
import { limitWord, moneyText } from '../lib/potato-usage';
import { NOTIFY_CHOICES } from '../lib/potato-notify';
import { goKeyShapeProblem } from '../lib/potato-go-models';
import { OPEN_WORK_COPY } from '../components/cockpit/potato/OpenWork';
import { NOTIFY_COPY } from '../components/cockpit/potato/NotifySection';
import { CONNECTORS_COPY } from '../components/settings/potato/ConnectorsSection';
import { MCP_COPY } from '../components/settings/potato/McpServersSection';
import { FOREVER_COPY } from '../components/cockpit/potato/DeleteForeverSheet';
import { TRASH_COPY } from '../components/settings/potato/RecentlyDeleted';
import { BRAIN_NOTE } from '../components/settings/potato/PotatoModelsPage';
import { UsagePage } from '../components/settings/potato/PotatoUsagePage';
import { fakeUsageTransport } from '../lib/potato-usage';
import { ActivityList } from '../components/cockpit/potato/ActivityList';
import { RoutineForm } from '../components/cockpit/potato/RoutineForm';
import { fakeRoutinesTransport } from '../lib/potato-routines';
import { ZH_TW } from './zh-TW';
import { ZH_TW_POTATO_MORE } from './zh-TW.potato-more';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
afterEach(() => resetLocaleForTests(['en-US']));

const SRC = resolve(__dirname, '..');
const FILES = [
  ...['BotList', 'BotListRow', 'BotListSearch', 'BotContextMenu', 'GroupRow', 'ActivityList', 'RoutinesTab', 'RoutineForm', 'ArtifactsPage', 'ArtifactPreview', 'ArtifactSandbox', 'SearchChatsPage', 'CommandPalette', 'RoomPanel', 'RoomSettings', 'RoomThread', 'NewGroupSheet', 'MoveBotsSheet', 'StarterPicker', 'OpenWork', 'NotifySection', 'MoodChip', 'PersonaSwitch', 'DeleteForeverSheet'].map((n) => `components/cockpit/potato/${n}.tsx`),
  ...['ConnectorsSection', 'GoKeyField', 'McpServersSection', 'PotatoModelsPage', 'PotatoSubPages', 'PotatoUsagePage', 'RecentlyDeleted'].map((n) => `components/settings/potato/${n}.tsx`),
  'components/settings/sections/PotatoSection.tsx',
  'components/cockpit/PotatoPaneView.tsx',
  ...['potato-list', 'potato-routines', 'potato-artifacts', 'potato-search', 'potato-rooms', 'potato-palette', 'potato-usage', 'potato-go-models'].map((n) => `lib/${n}.ts`),
];
/** Sentences that are looked up by name, not as a literal t('...'): dynamic keys, the weekday and month names. */
const EXTRA = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec', 'Item'];
/** Not translated on purpose. */
const EXCEPTIONS: string[] = [];

const literals = (file: string): string[] => {
  const src = readFileSync(resolve(SRC, file), 'utf8');
  const out: string[] = [];
  for (const m of src.matchAll(/\bt\(\s*(?:'((?:[^'\\]|\\.)*)'|"((?:[^"\\]|\\.)*)"|`((?:[^`\\]|\\.)*)`)/g)) {
    const raw = m[1] ?? m[2] ?? m[3];
    out.push(raw.replace(/\\(['"`\\])/g, '$1').replace(/\\u2019/g, '’'));
  }
  return out;
};
const strings = (o: unknown, into: Set<string>) => {
  if (typeof o === 'string') into.add(o);
  else if (o && typeof o === 'object') for (const v of Object.values(o)) strings(v, into);
};

describe('zh-TW "more" dictionary', () => {
  it('has an entry for every t() literal in the files of the group', () => {
    const missing = new Set<string>();
    for (const file of FILES) for (const key of literals(file)) if (!(key in ZH_TW) && !EXCEPTIONS.includes(key)) missing.add(`${file}: ${key}`);
    for (const key of EXTRA) if (!(key in ZH_TW)) missing.add(`extra: ${key}`);
    expect([...missing]).toEqual([]);
  });

  it('has an entry for every plain sentence of the copy objects', () => {
    const all = new Set<string>();
    for (const copy of [LIST_COPY, ROUTINE_COPY, WAIT_COPY, LIST_NEXT_COPY, ARTIFACT_COPY, KIND_LABEL, SEARCH_COPY, ROOM_COPY, ROOM_ERROR_TEXT, PALETTE_COPY, OPEN_WORK_COPY, NOTIFY_COPY, CONNECTORS_COPY, MCP_COPY, TRASH_COPY, FOREVER_COPY, BRAIN_NOTE]) strings(copy, all);
    for (const choice of NOTIFY_CHOICES) all.add(choice.label);
    for (const example of ROUTINE_EXAMPLES) {
      all.add(example.label);
      all.add(example.values.title ?? '');
      all.add(example.values.prompt ?? '');
    }
    all.delete('');
    const missing = [...all].filter((s) => !(s in ZH_TW) && !EXCEPTIONS.includes(s));
    expect(missing).toEqual([]);
  });

  it('has no dead keys: every key is used by a file of the group', () => {
    const used = new Set<string>(EXTRA);
    for (const file of FILES) for (const key of literals(file)) used.add(key);
    for (const copy of [LIST_COPY, ROUTINE_COPY, WAIT_COPY, LIST_NEXT_COPY, ARTIFACT_COPY, KIND_LABEL, SEARCH_COPY, ROOM_COPY, ROOM_ERROR_TEXT, PALETTE_COPY, OPEN_WORK_COPY, NOTIFY_COPY, CONNECTORS_COPY, MCP_COPY, TRASH_COPY, FOREVER_COPY, BRAIN_NOTE]) strings(copy, used);
    for (const choice of NOTIFY_CHOICES) used.add(choice.label);
    for (const example of ROUTINE_EXAMPLES) [example.label, example.values.title, example.values.prompt].forEach((s) => s && used.add(s));
    for (const [key] of [...Object.entries(ZH_TW_POTATO_MORE)]) {
      // Sentences that only a function or the Rust side builds are listed by hand here.
      if (!used.has(key) && !FROM_FUNCTIONS.includes(key)) expect(key).toBe('(unused)');
    }
  });
});

/** Keys that only a function value of a copy object, or a message from the app, uses. */
const FROM_FUNCTIONS: string[] = ['Routine: Wait finished']; // WAIT_NOTE lives in lib/potato-notes.ts

describe('zh-TW "more" in use', () => {
  it('stays English by default', () => {
    expect(ROOM_COPY.newGroup).toBe('New team');
    expect(nextLookWords(10 * 60_000, 0)).toBe('in 10 minutes');
    expect(moneyText(0)).toBe('$0.00');
    expect(getLocale()).toBe('en');
  });

  it('translates copy objects, functions and the small word makers', () => {
    setLocalePref('zh-TW');
    expect(ROOM_COPY.newGroup).toBe('新增團隊');
    expect(ROOM_COPY.botsCount(3)).toBe('3 個小幫手');
    expect(ROOM_COPY.typingMany(['A', 'B'])).toBe('A 和 B 正在輸入…');
    expect(ROUTINE_COPY.title).toBe('例行工作');
    expect(nextLookWords(10 * 60_000, 0)).toBe('10 分鐘後');
    expect(listTime(Date.now() - 86_400_000, Date.now())).toBe('昨天');
    expect(limitWord(85)).toBe('快到上限了。');
    expect(roomProblem('', [])).toBe('請為群組取個名字。');
    expect(goKeyShapeProblem('')).toBe('請貼上你的 OpenCode Go 金鑰。');
    expect(routineStatusLine({ status: 'paused', nextRunMs: null, lastRunMs: null } as never, 0)).toBe('已暫停');
    expect(LIST_COPY.noMatch('x')).toBe('沒有符合「x」的小幫手。');
  });

  const render = async (el: ReturnType<typeof createElement>) => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    await act(async () => {
      root.render(el);
    });
    return { host, done: () => act(async () => root.unmount()) };
  };

  it('draws the activity list, the routine form and the usage page in Chinese', async () => {
    setLocalePref('zh-TW');
    const a = await render(createElement(ActivityList, { events: [], now: Date.now(), onOpen: () => undefined }));
    expect(a.host.textContent).toContain('還沒有動態。');
    await a.done();
    const f = await render(createElement(RoutineForm, { botId: 'b1', transport: fakeRoutinesTransport(), onSaved: () => undefined, onCancel: () => undefined }));
    expect(f.host.textContent).toContain('多久一次');
    expect(f.host.textContent).toContain('每天');
    await f.done();
    const empty = { messages: 0, tokens: 0, costNano: 0, sandboxActions: 0 };
    const u = await render(createElement(UsagePage, { transport: fakeUsageTransport({ today: '2026-11-20', limitCents: 100, sandboxActionsPerDay: 100, total: empty, todayTotal: empty, days: [], bots: [] }) }));
    await act(async () => undefined);
    expect(u.host.textContent).toContain('今天');
    expect(u.host.textContent).toContain('最近 30 天');
    await u.done();
  });
});
