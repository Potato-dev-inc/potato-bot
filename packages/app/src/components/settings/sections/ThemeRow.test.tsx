// @vitest-environment jsdom
// The theme picker: seven choices (the run 69 background themes are gone), the saved one carries the check, a click saves it, and an unknown saved value shows Default.
import { afterEach, describe, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref } from '../../../lib/i18n';
import { THEMES } from '../../../lib/themes';
import { buttonByText, click, mountRows, type Mounted } from '../test-utils';
import { makeThemeRows } from './ThemeRow';

let m: Mounted | null = null;
afterEach(async () => {
  await m?.unmount();
  m = null;
  resetLocaleForTests(['en-US']);
});

const radios = (host: HTMLElement) => [...host.querySelectorAll<HTMLButtonElement>('[role="radio"]')];
const checked = (host: HTMLElement) => radios(host).filter((r) => r.getAttribute('aria-checked') === 'true').map((r) => r.dataset.themeId);

describe('theme picker', () => {
  it('shows all seven themes with names, a check on the saved one only', async () => {
    m = await mountRows(makeThemeRows(), { settings: { theme: 'forest' } });
    expect(radios(m.host).map((r) => r.dataset.themeId)).toEqual(THEMES.map((t) => t.id));
    expect(THEMES).toHaveLength(7);
    expect(checked(m.host)).toEqual(['forest']);
    expect(m.host.querySelectorAll('.st-theme-check')).toHaveLength(1);
    // Every colour theme card shows the accent and five bot colours as dots on the black base.
    expect(m.host.querySelectorAll('[data-theme-id="neon"] .st-theme-dots > span')).toHaveLength(6);
    expect(radios(m.host).map((r) => r.textContent)).toEqual(['Default', 'Light', 'Pastel', 'Ocean', 'Neon', 'Sunset', 'Forest']);
  });

  it('saves the pick at once and moves the check', async () => {
    m = await mountRows(makeThemeRows(), { settings: { theme: 'dark' } });
    expect(checked(m.host)).toEqual(['dark']);
    await click(buttonByText(m.host, 'Sunset'));
    expect(m.env.patches).toEqual([{ theme: 'sunset' }]);
    expect(checked(m.host)).toEqual(['sunset']);
    await click(buttonByText(m.host, 'Sunset'));
    expect(m.env.patches).toHaveLength(1);
  });

  it('shows Default when the saved value is unknown or missing', async () => {
    m = await mountRows(makeThemeRows(), { settings: { theme: 'midnight' as never } });
    expect(checked(m.host)).toEqual(['dark']);
    await m.unmount();
    m = await mountRows(makeThemeRows(), { settings: { theme: undefined } });
    expect(checked(m.host)).toEqual(['dark']);
  });

  it('puts the checked card back when the save fails', async () => {
    m = await mountRows(makeThemeRows(), { settings: { theme: 'dark' }, env: { patch: async () => { throw new Error('no disk'); } } });
    await click(buttonByText(m.host, 'Ocean'));
    await new Promise((r) => setTimeout(r, 0));
    expect(checked(m.host)).toEqual(['dark']);
  });

  it('has Traditional Chinese names', async () => {
    setLocalePref('zh-TW');
    m = await mountRows(makeThemeRows(), { settings: { theme: 'dark' } });
    expect(radios(m.host).map((r) => r.textContent)).toEqual(['預設', '淺色', '柔彩', '海洋', '霓虹', '夕陽', '森林']);
    expect(m.host.textContent).toContain('主題');
  });
});
