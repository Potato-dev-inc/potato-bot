// @vitest-environment jsdom
// Themes: a saved pick is restored, an unknown value falls back to Default, and the pick is saved through the settings store.
import { beforeEach, describe, expect, it, vi } from 'vitest';

const disk = vi.hoisted(() => ({ settings: undefined as unknown }));
vi.mock('@tauri-apps/plugin-store', () => ({
  LazyStore: class {
    async get() { return disk.settings; }
    async set(_k: string, v: unknown) { disk.settings = v; }
    async save() {}
    async has() { return true; }
    async keys() { return ['settings']; }
    async delete() {}
  },
}));
vi.mock('@tauri-apps/api/path', () => ({ appConfigDir: async () => 'C:/cfg', join: async (...p: string[]) => p.join('/') }));
vi.mock('./dev-labs', () => ({ probeDevLabs: async () => undefined, withDevLabs: (s: unknown) => s }));

import { applyTheme, loadSettings, patchSettings } from './settings';
import { botColorIndex, DEFAULT_THEME, isPaletteTheme, normalizeTheme, THEMES, THEME_EVENT } from './themes';

beforeEach(() => {
  disk.settings = undefined;
  delete document.documentElement.dataset.theme;
});

describe('themes', () => {
  it('normalizeTheme keeps the seven known ids and sends anything else (the run 69 backgrounds too) to Default', () => {
    for (const t of THEMES) expect(normalizeTheme(t.id)).toBe(t.id);
    for (const bad of ['midnight', 'sakura', 'ember', 'paper', '', null, undefined, 7, {}]) expect(normalizeTheme(bad)).toBe(DEFAULT_THEME);
    expect(normalizeTheme('forest')).toBe('forest');
    expect(DEFAULT_THEME).toBe('dark');
  });

  it('a new user gets Default', async () => {
    expect((await loadSettings()).theme).toBe('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
  });

  it('Potato Bot reads as on until the person turns it off, like the Rust default', async () => {
    disk.settings = { potato_handoff_enabled: true };
    expect((await loadSettings()).potato_bot_enabled).toBe(true);
    disk.settings = { potato_bot_enabled: false };
    expect((await loadSettings()).potato_bot_enabled).toBe(false);
  });

  it('saves a pick and restores it on the next start', async () => {
    await patchSettings({ theme: 'ocean' });
    expect(document.documentElement.dataset.theme).toBe('ocean');
    expect(document.documentElement.dataset.palette).toBe('on');
    document.documentElement.dataset.theme = 'dark'; // a restart
    expect((await loadSettings()).theme).toBe('ocean');
    expect(document.documentElement.dataset.theme).toBe('ocean');
  });

  it('an unknown saved value falls back to Default', async () => {
    disk.settings = { theme: 'solarized' };
    expect((await loadSettings()).theme).toBe('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
  });

  it('a saved run 69 theme is Default again, with no palette', async () => {
    disk.settings = { theme: 'sakura' };
    expect((await loadSettings()).theme).toBe('dark');
    expect(document.documentElement.dataset.palette).toBeUndefined();
    applyTheme('light');
    expect(document.documentElement.dataset.palette).toBeUndefined();
    expect(THEMES.filter((t) => isPaletteTheme(t.id)).map((t) => t.id)).toEqual(['pastel', 'ocean', 'neon', 'sunset', 'forest']);
  });

  it('a bot keeps one of six colours, spread over the ids', () => {
    const ids = Array.from({ length: 60 }, (_, i) => `bot-${i}`);
    for (const id of ids) expect(botColorIndex(id)).toBe(botColorIndex(id));
    const seen = new Set(ids.map(botColorIndex));
    expect([...seen].sort()).toEqual(['1', '2', '3', '4', '5', '6']);
    expect(botColorIndex('b0')).toMatch(/^[1-6]$/);
  });

  it('applyTheme tells the window once per change', () => {
    const seen: string[] = [];
    const on = (e: Event) => seen.push((e as CustomEvent).detail);
    window.addEventListener(THEME_EVENT, on);
    applyTheme('neon');
    applyTheme('neon');
    applyTheme('nope' as never);
    window.removeEventListener(THEME_EVENT, on);
    expect(seen).toEqual(['neon', 'dark']);
  });
});
