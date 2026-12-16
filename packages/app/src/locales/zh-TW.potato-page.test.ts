// @vitest-environment jsdom
// The Potato Bot page chrome reads in Traditional Chinese, and every key of the page dictionary is a sentence the screens really use.
import { afterEach, describe, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { COMPOSER_COPY } from '../lib/potato-composer';
import { FILES_COPY } from '../lib/potato-files';
import { LIST_COPY } from '../lib/potato-list';
import { PANEL_COPY, TAB_INTRO } from '../lib/potato-panel';
import { THREAD_COPY } from '../lib/potato-thread';
import { COPY } from '../lib/potato';
import { COMPUTER_COPY } from '../lib/potato-computer';
import { ZH_TW_POTATO_PAGE } from './zh-TW.potato-page';

afterEach(() => resetLocaleForTests(['en-US']));

describe('Potato Bot page in zh-TW', () => {
  it('stays English by default', () => {
    expect(LIST_COPY.bots).toBe('Helpers');
    expect(LIST_COPY.status.paused).toBe('Paused');
  });

  it('translates the list, thread, message box, panel and files words, nested ones too', () => {
    setLocalePref('zh-TW');
    expect(LIST_COPY.bots).toBe('小幫手');
    expect(LIST_COPY.status.paused).toBe('已暫停');
    expect(LIST_COPY.sentence.needsAnswer).toBe('需要你回答。');
    expect(THREAD_COPY.today).toBe('今天');
    expect(COMPOSER_COPY.retry).toBe('重試');
    expect(PANEL_COPY.openComputer).toBe('開啟它的電腦');
    expect(COMPUTER_COPY.takeControl).toBe('接手控制');
    expect(FILES_COPY.show).toBe('顯示檔案');
    expect(COPY.composer('Potato')).toBe('傳訊息給 Potato');
  });

  it('every dictionary key is a real sentence in one of the copy objects (no dead translations)', () => {
    const live = new Set<string>(['Stop', 'Start', 'Computer', 'Its computer', 'Routines', 'Advanced', 'Settings for {name} only. Settings for the whole app are at the bottom left.', 'Message {name}', 'The computer is where {name} opens apps, browses the web and works on files for you.', 'Not in use', 'Copy']);
    const walk = (o: object) => {
      for (const v of Object.values(o)) {
        if (typeof v === 'string') live.add(v);
        else if (v && typeof v === 'object') walk(v);
      }
    };
    // read the raw English: the copy objects are proxies that translate on read, so switch back first
    resetLocaleForTests(['en-US']);
    [LIST_COPY, THREAD_COPY, COMPOSER_COPY, PANEL_COPY, TAB_INTRO, COMPUTER_COPY, FILES_COPY].forEach(walk);
    const dead = Object.keys(ZH_TW_POTATO_PAGE).filter((k) => !live.has(k));
    expect(dead).toEqual([]);
  });
});

describe('the header menu in zh-TW', () => {
  it('names the "..." button', () => {
    setLocalePref('zh-TW');
    expect(THREAD_COPY.more).toBe('更多選項');
  });
});
