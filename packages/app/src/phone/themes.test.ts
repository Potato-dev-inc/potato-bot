// @vitest-environment jsdom
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { FakeServer, bot, mountList, waitFor, LAN, pairedStore } from './harness';
// @ts-ignore plain JS modules
import { applyTheme, resolveTheme, resolveScheme, savedScheme, saveScheme, savedChoice, saveChoice, characterEl, pileEl, THEME_KEY, PC_THEME_KEY, SCHEME_KEY, PHONE_THEMES } from '../../phone/theme.js';
// @ts-ignore generated script
import { build, contrast, deltaE, MIN_DE } from '../../../../scripts/generate-phone-characters.mjs';
import { POTATO_SHAPES, botShapeIndex } from '../lib/potato-characters';
import { botColorIndex, THEMES } from '../lib/themes';

const phone = (f: string) => readFileSync(join(__dirname, '..', '..', 'phone', f), 'utf8').replace(/\r\n/g, '\n');
const IDS = ['b1', 'mochi', 'nimbus', 'scout', 'writer', 'luna', 'pip', 'bot-6', 'x', ''];

describe('phone themes: generated from the desktop files', () => {
  it('characters.js and themes.css are up to date (run scripts/generate-phone-characters.mjs after a change)', () => {
    const out = build();
    expect(phone('characters.js')).toBe(out.characters);
    expect(phone('themes.css')).toBe(out.themesCss);
    expect(phone('themes-light.css')).toBe(out.lightCss);
  });
  it('the same id gets the same shape and colour as the PC, and the same drawing', () => {
    for (const id of IDS) {
      const el = characterEl(document, id, 44) as SVGElement;
      expect(el.getAttribute('data-shape'), id).toBe(String(botShapeIndex(id)));
      expect(el.getAttribute('data-color'), id).toBe(botColorIndex(id));
      expect(el.style.getPropertyValue('--pf')).toBe(`var(--bot-${botColorIndex(id)})`);
      expect(el.style.getPropertyValue('--pf-l')).toBe(`var(--bot-${botColorIndex(id)}-l)`);
      expect(el.querySelector('.pf-body')!.getAttribute('d')).toBe(POTATO_SHAPES[botShapeIndex(id)]!.body);
      expect(el.getAttribute('aria-hidden')).toBe('true');
    }
  });
  it('a group is a pile of at most four', () => {
    expect(pileEl(document, ['a', 'b', 'c', 'd', 'e', 'f'], 44).querySelectorAll('svg.pf').length).toBe(4);
    expect(pileEl(document, ['a', 'b'], 44).querySelectorAll('svg.pf').length).toBe(2);
    expect(pileEl(document, ['a', 'b', 'c'], 30, { row: true }).className).toBe('pf-row');
  });
});

describe('phone themes: offline shell', () => {
  it('the service worker caches the new files', () => {
    const sw = phone('sw.js');
    for (const f of ['theme.js', 'characters.js', 'themes.css', 'themes-light.css', 'paper.css']) expect(sw, f).toContain(`'${f}'`);
    expect(sw).toContain('potato-phone-shell-v39');
  });
});

describe('phone chat: floating pill and send button', () => {
  const css = phone('style.css');
  const rule = (sel: string) => css.split('\n').filter((l) => l.startsWith(sel + ' {')).join('\n');
  it('the needs-you pill and the jump button float over the list (no dock layout row)', () => {
    const pill = css.slice(css.indexOf('.needs-pill {'), css.indexOf('}', css.indexOf('.needs-pill {')));
    expect(pill).toContain('position: absolute');
    expect(pill).toContain('bottom: calc(100% + 12px)');
    expect(pill).toContain('box-shadow');
    expect(rule('.needs-pill[data-kind="jump"]')).toContain('right:');
    expect(rule('.dock')).toContain('position: relative');
  });
  it('the send button is the full accent with a dark arrow, not the darkened --acc', () => {
    expect(rule('.send')).toContain('var(--send-bg)');
    expect(css).toContain('--send-bg: var(--accent, #f29a3c)');
    expect(css).toContain('--send-fg: var(--accent-fg, #1b1409)');
    expect(css).not.toMatch(/\.tag, \.send,/);
  });
});

describe('phone themes: applying', () => {
  it('sets the palette; Default has none; an unknown name is Default; the PC Light theme forces the light look', () => {
    const root = document.documentElement;
    applyTheme(document, 'neon');
    expect(root.getAttribute('data-theme')).toBe('neon');
    expect(root.hasAttribute('data-palette')).toBe(true);
    expect(root.getAttribute('data-scheme')).toBe('light');
    applyTheme(document, 'neon', 'system', true);
    expect(root.getAttribute('data-scheme')).toBe('dark');
    applyTheme(document, 'light', 'system', true);
    expect(root.getAttribute('data-scheme')).toBe('light');
    expect(root.hasAttribute('data-palette')).toBe(false);
    applyTheme(document, 'no-such-theme', 'system', true);
    expect(root.getAttribute('data-theme')).toBe('dark');
    expect(root.hasAttribute('data-palette')).toBe(false);
  });
  it('Appearance: Light and Dark beat the phone, System follows it; saved on this phone only', () => {
    expect(resolveScheme('light', 'pastel', true)).toBe('light');
    expect(resolveScheme('dark', 'light', false)).toBe('dark');
    expect(resolveScheme('system', 'pastel', true)).toBe('dark');
    expect(resolveScheme('system', 'pastel', false)).toBe('light');
    const data = new Map<string, string>();
    const st = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v), removeItem: (k: string) => void data.delete(k) };
    expect(savedScheme(st)).toBe('system');
    saveScheme(st, 'dark');
    expect(data.get(SCHEME_KEY)).toBe('dark');
    expect(savedScheme(st)).toBe('dark');
    saveScheme(st, 'system');
    expect(data.has(SCHEME_KEY)).toBe(false);
    data.set(SCHEME_KEY, 'purple');
    expect(savedScheme(st)).toBe('system');
  });
  it('the phone pick beats the PC; nothing or garbage follows the PC; garbage from the PC is Default', () => {
    expect(resolveTheme('ocean', 'pastel')).toBe('ocean');
    expect(resolveTheme('pc', 'pastel')).toBe('pastel');
    expect(resolveTheme('pc', 'from-the-future')).toBe('dark');
    expect(resolveTheme('pc', undefined)).toBe('dark');
  });
  it('the saved pick lives in localStorage and a bad value is ignored', () => {
    const data = new Map<string, string>();
    const st = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v), removeItem: (k: string) => void data.delete(k) };
    expect(savedChoice(st)).toBe('pc');
    saveChoice(st, 'forest');
    expect(data.get(THEME_KEY)).toBe('forest');
    expect(savedChoice(st)).toBe('forest');
    data.set(THEME_KEY, 'nope');
    expect(savedChoice(st)).toBe('pc');
    saveChoice(st, 'forest'); saveChoice(st, null);
    expect(data.has(THEME_KEY)).toBe(false);
  });
});

describe('phone themes: in the app', () => {
  const server = () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'mochi', name: 'Mochi' }), bot({ id: 'nimbus', name: 'Nimbus' })];
    s.rooms = [{ id: 'r1', name: 'Team', bots: ['Mochi', 'Nimbus'], botIds: ['mochi', 'nimbus'], lastMs: 1_700_000_000_000, unread: 0, typing: [] }];
    s.me = { ...s.me, groups: true, theme: 'pastel' };
    return s;
  };
  it('follows the theme the PC says, draws a character per bot and a pile per group', async () => {
    const m = await mountList({ server: server() });
    expect(document.documentElement.getAttribute('data-theme')).toBe('pastel');
    expect(m.storage.getItem(PC_THEME_KEY)).toBe('pastel');
    const rows = Array.from(m.root.querySelectorAll('.row')) as HTMLElement[];
    expect(rows[0]!.querySelector('svg.pf')!.getAttribute('data-shape')).toBe(String(botShapeIndex('mochi')));
    expect(rows[0]!.querySelector('.avatar-ch')).toBeNull();
    expect(m.root.querySelector('[data-room="r1"] .pf-pile')!.querySelectorAll('svg.pf').length).toBe(2);
  });
  it('an older PC (no botIds) keeps the letter for a group', async () => {
    const s = server();
    delete s.rooms[0].botIds;
    const m = await mountList({ server: s });
    expect(m.root.querySelector('[data-room="r1"] .avatar-ch')!.textContent).toBe('T');
  });
  it('the Settings picker: Same as PC by default, a pick is applied and kept on this phone, and can go back', async () => {
    const m = await mountList({ server: server() });
    (m.root.querySelector('[data-act="settings"]') as HTMLElement).click();
    const opts = () => Array.from(document.querySelectorAll('.theme-opt')) as HTMLElement[];
    await waitFor(() => opts().length === 1 + PHONE_THEMES.length + THEMES.length);
    expect(opts()[1]!.getAttribute('data-pick')).toBe('paper'); // the phone's own look comes first after Same as PC
    expect(opts()[0]!.textContent).toContain('Same as PC (Pastel)');
    expect(opts()[0]!.getAttribute('aria-checked')).toBe('true');
    (document.querySelector('[data-pick="ocean"]') as HTMLElement).click();
    expect(document.documentElement.getAttribute('data-theme')).toBe('ocean');
    expect(m.storage.getItem(THEME_KEY)).toBe('ocean');
    expect(document.querySelector('[data-pick="ocean"]')!.getAttribute('aria-checked')).toBe('true');
    (document.querySelector('[data-pick="pc"]') as HTMLElement).click();
    expect(m.storage.getItem(THEME_KEY)).toBeNull();
    expect(document.documentElement.getAttribute('data-theme')).toBe('pastel');
  });
  it('a saved pick wins over the PC at start', async () => {
    await mountList({ server: server(), stored: { ...pairedStore(), [THEME_KEY]: 'sunset' } });
    expect(document.documentElement.getAttribute('data-theme')).toBe('sunset');
  });
});

describe('phone layout: home, chat menu, Settings', () => {
  const server = () => {
    const s = new FakeServer([LAN]);
    s.bots = ['Mochi', 'Nimbus', 'Scout', 'Writer'].map((n) => bot({ id: n.toLowerCase(), name: n, lastLine: 'line of ' + n, ...(n === 'Mochi' ? { state: 'needs_you' } : {}), ...(n === 'Nimbus' ? { pinned: true } : {}) }));
    s.rooms = [{ id: 'r1', name: 'Team', bots: ['A', 'B', 'C', 'D', 'E'], botIds: ['a', 'b', 'c', 'd', 'e'], lastMs: 1_700_000_000_000, unread: 0, typing: [], pinned: true }];
    s.me = { ...s.me, groups: true, theme: 'dark', version: '9.9.9' };
    s.chats.mochi = { rev: 5, bot: s.bots[0], messages: [{ id: 'm1', at: 1_700_000_000_000, from: { kind: 'bot', id: 'mochi', name: 'Mochi' }, kind: 'text', text: 'The invoice total is 42' }, { id: 'm2', at: 1_700_000_000_001, from: { kind: 'you' }, kind: 'text', text: 'thanks' }], cards: [], job: null, work: null, typing: false };
    return s;
  };
  it('home: big tiles only for a bot that needs you or a pinned one (4 at most), +N on a big group, the list under them', async () => {
    const m = await mountList({ server: server() });
    expect(m.root.querySelectorAll('.tile[data-tile-bot]').length).toBe(2);
    expect(m.root.querySelector('.tiles')!.getAttribute('data-n')).toBe('3');
    const team = m.root.querySelector('.tile[data-tile-room="r1"]')!;
    expect(team.querySelectorAll('svg.pf').length).toBe(3);
    expect(team.querySelector('.tile-more')!.textContent).toBe('+2');
    expect(m.root.querySelectorAll('.row').length).toBe(5);
    expect(m.root.querySelector('.round-btn[data-act="settings"]')).not.toBeNull();
  });
  it('home: no tiles when nothing needs you and nothing is pinned', async () => {
    const s = server();
    s.bots = s.bots.map((b: any) => ({ ...b, state: 'idle', pinned: false }));
    s.rooms = s.rooms.map((r: any) => ({ ...r, pinned: false }));
    const m = await mountList({ server: s });
    expect(m.root.querySelector('.tiles')).toBeNull();
    expect(m.root.querySelector('[data-tab="spaces"]')).toBeNull();
  });
  it('the Search field filters the list and the tiles, and says when nothing matches', async () => {
    const m = await mountList({ server: server() });
    const input = m.root.querySelector('.search-input') as HTMLInputElement;
    const visible = () => Array.from(m.root.querySelectorAll('.rows li')).filter((li) => !(li as HTMLElement).hidden).length;
    input.value = 'scou'; input.dispatchEvent(new Event('input'));
    expect(visible()).toBe(1);
    expect((m.root.querySelector('.tiles') as HTMLElement).hidden).toBe(true);
    input.value = 'zzz'; input.dispatchEvent(new Event('input'));
    expect(visible()).toBe(0);
    expect(m.root.querySelector('.nomatch')!.textContent).toContain('zzz');
    input.value = ''; input.dispatchEvent(new Event('input'));
    expect(visible()).toBe(5);
  });
  it('the "..." menu offers View profile and Find in chat (no Rename or Delete: the phone API has none) and Find jumps to a message', async () => {
    const m = await mountList({ server: server() });
    (m.root.querySelector('.row[data-bot="mochi"]') as HTMLElement).click();
    await waitFor(() => !!m.root.querySelector('.composer'));
    (m.root.querySelector('[data-act="info"]') as HTMLElement).click();
    await waitFor(() => !!m.root.querySelector('[data-act="menu-find"]'));
    expect(m.root.querySelectorAll('.menu-list .list-row').length).toBe(2);
    (m.root.querySelector('[data-act="menu-find"]') as HTMLElement).click();
    const input = await (async () => { await waitFor(() => !!m.root.querySelector('.find-input')); return m.root.querySelector('.find-input') as HTMLInputElement; })();
    input.value = 'invoice'; input.dispatchEvent(new Event('input'));
    expect(m.root.querySelectorAll('.find-hit').length).toBe(1);
    (m.root.querySelector('.find-hit') as HTMLElement).click();
    expect(m.root.querySelector('.sheet')).toBeNull();
  });
  it('Settings: Appearance System / Light / Dark is saved on this phone and applied at once; the version is at the bottom', async () => {
    const m = await mountList({ server: server() });
    (m.root.querySelector('[data-act="settings"]') as HTMLElement).click();
    await waitFor(() => !!m.root.querySelector('.appearance-row'));
    expect(Array.from(m.root.querySelectorAll('.seg-btn')).map((b) => b.getAttribute('data-scheme'))).toEqual(['system', 'light', 'dark']);
    (m.root.querySelector('[data-scheme="dark"]') as HTMLElement).click();
    expect(document.documentElement.getAttribute('data-scheme')).toBe('dark');
    expect(m.storage.getItem(SCHEME_KEY)).toBe('dark');
    (m.root.querySelector('[data-scheme="light"]') as HTMLElement).click();
    expect(document.documentElement.getAttribute('data-scheme')).toBe('light');
    (m.root.querySelector('[data-scheme="system"]') as HTMLElement).click();
    expect(m.storage.getItem(SCHEME_KEY)).toBeNull();
    expect(m.root.querySelector('.sheet .version')!.textContent).toBe('Potato Bot v9.9.9');
    expect(m.root.querySelector('.sheet [data-act="forget"]')).not.toBeNull();
  });
});

describe('phone colours: light look', () => {
  const css = phone('themes.css');
  const lightCss = phone('themes-light.css');
  const PAGE = '#f7f7f8';
  const CARD = '#ffffff';
  const BUBBLE = '#ececef';
  const lum = (hex: string) => {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
  };
  const ratio = (a: string, b: string) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x! + 0.05) / (y! + 0.05); };
  const darken = (hex: string, keep: number) => '#' + [1, 3, 5].map((i) => Math.round(parseInt(hex.slice(i, i + 2), 16) * keep).toString(16).padStart(2, '0')).join('');
  const blocks = () => [...lightCss.matchAll(/^(:root(?:\[data-theme='(\w+)'\])?) \{([^}]*)\}/gm)].map((m) => ({ name: m[2] ?? 'default', body: m[3]! }));
  it('the accent button text reads on both the black base and the light base, in every theme', () => {
    const accents = [...css.matchAll(/(?::root|:root\[data-theme='(\w+)'\])[^{]*\{([^}]*)\}/g)].filter((m) => m[2]!.includes('--accent:'));
    expect(accents.length).toBe(THEMES.length - 1);
    for (const m of accents) {
      const accent = /--accent:\s*(#[0-9a-f]{6})/i.exec(m[2]!)![1]!;
      const fg = /--accent-fg:\s*(#[0-9a-f]{6})/i.exec(m[2]!)![1]!;
      expect(ratio(accent, fg), `${m[1] ?? 'default'} dark: button text on accent`).toBeGreaterThanOrEqual(4.5);
      expect(ratio(darken(accent, 0.52), '#ffffff'), `${m[1] ?? 'default'} light: white text on the darker accent`).toBeGreaterThanOrEqual(4.5);
    }
  });
  it('bot and status fills (graphics) have 3:1 on the page and on white; bot-coloured text has 4.5:1 on the bubble and the page', () => {
    expect(blocks().length).toBe(THEMES.length - 1);
    for (const { name, body } of blocks()) {
      for (const m of body.matchAll(/--([\w-]+)-l: (#[0-9a-f]{6})/g)) {
        expect(ratio(m[2]!, PAGE), `${name} ${m[1]} on the page`).toBeGreaterThanOrEqual(3);
        expect(ratio(m[2]!, CARD), `${name} ${m[1]} on a card`).toBeGreaterThanOrEqual(3);
      }
      for (const m of body.matchAll(/--([\w-]+)-t: (#[0-9a-f]{6})/g)) {
        expect(ratio(m[2]!, BUBBLE), `${name} ${m[1]} text on a bubble`).toBeGreaterThanOrEqual(4.5);
        expect(ratio(m[2]!, PAGE), `${name} ${m[1]} text on the page`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });
  it("a theme's six light fills stay clearly different colours (the palette does not collapse when darkened)", () => {
    for (const { name, body } of blocks()) {
      if (name === 'default') continue; // Default is grey on purpose
      const fills = [...body.matchAll(/--bot-\d-l: (#[0-9a-f]{6})/g)].map((m) => m[1]!);
      expect(fills.length, name).toBe(6);
      for (let i = 0; i < 6; i++) for (let j = i + 1; j < 6; j++) expect(deltaE(fills[i], fills[j]), `${name}: ${fills[i]} vs ${fills[j]}`).toBeGreaterThanOrEqual(MIN_DE);
      expect(contrast(fills[0], PAGE)).toBeGreaterThanOrEqual(3);
    }
  });
});
