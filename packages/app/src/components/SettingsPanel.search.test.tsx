// @vitest-environment jsdom
// Settings search: "/" jumps to the search box (not while typing in a field), and in Traditional Chinese a typed piece of a
// shown word finds its row (Chinese has no spaces between words).
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import type { Settings } from '@puppet-master/shared';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { SECTIONS } from './settings/catalog';
import { searchSections } from './settings/model';
import { SettingsPanel, type SettingsApi } from './SettingsPanel';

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
  resetLocaleForTests(['en-US']);
});

const api: SettingsApi = {
  load: async () => ({ theme: 'dark', potato_bot_enabled: true }) as Settings,
  patch: async () => ({}) as Settings,
  subscribe: () => () => {},
};
const ids = (query: string) => searchSections(SECTIONS, query).flatMap((h) => h.rows.map((r) => r.id));

describe('Settings search', () => {
  it('finds a row by a piece of its Chinese label or hint, and still by English', () => {
    setLocalePref('zh-TW');
    expect(ids('上限')).toContain('potato-limit');
    expect(ids('每日')).toContain('potato-limit');
    expect(ids('朗讀')).toContain('potato-voice');
    expect(ids('limit')).toContain('potato-limit');
    expect(ids('沒有這個詞')).toEqual([]);
  });

  it('"/" focuses the search box, but not while typing in another field', async () => {
    await act(async () => root.render(<SettingsPanel open api={api} initialTab="later" />));
    const search = host.querySelector<HTMLInputElement>('input[type="search"]')!;
    expect(document.activeElement).not.toBe(search);
    await act(async () => {
      document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '/', bubbles: true }));
    });
    expect(document.activeElement).toBe(search);
    search.blur();
    const field = document.createElement('input');
    host.appendChild(field);
    await act(async () => {
      field.dispatchEvent(new KeyboardEvent('keydown', { key: '/', bubbles: true }));
    });
    expect(document.activeElement).not.toBe(search);
  });
});
