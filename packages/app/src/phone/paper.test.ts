// @vitest-environment jsdom
// Paper is the one phone look that brings its own surfaces. These checks keep that deliberate: only under [data-theme='paper'],
// readable in light and dark, no gradients / glass / left stripes, and never offered by the PC.
import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { FakeServer, bot, mountList, waitFor, LAN } from './harness';
// @ts-ignore plain JS module
import { applyTheme, resolveTheme, savedChoice, saveChoice, PHONE_THEMES, THEMES, THEME_KEY } from '../../phone/theme.js';
// @ts-ignore generated script
import { contrast } from '../../../../scripts/generate-phone-characters.mjs';
import { normalizeTheme } from '../lib/themes';
// @ts-ignore plain JS module
import { en, zh } from '../../phone/i18n.js';

const phone = (f: string) => readFileSync(join(__dirname, '..', '..', 'phone', f), 'utf8').replace(/\r\n/g, '\n');
const css = phone('paper.css').replace(/\/\*[\s\S]*?\*\//g, '');
const SCOPE = ":root[data-theme='paper']";
const block = (sel: string) => { const m = new RegExp('^' + sel.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + ' \\{([^}]*)\\}', 'm').exec(css); return new Map([...m![1]!.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((x) => [x[1]!, x[2]!.trim()])); };
const light = block(SCOPE);
const dark = block(SCOPE + "[data-scheme='dark']");

describe('Paper theme: its own rules, only its own', () => {
  it('every rule sits under the Paper scope, so no other theme can change', () => {
    const flat = css.replace(/@media[^{]*\{([\s\S]*?\})\s*\}/g, '$1').replace(/@keyframes[^{]*\{[\s\S]*?\}\s*\}/g, '');
    const sels = [...flat.matchAll(/([^{}]+)\{[^{}]*\}/g)].flatMap((m) => m[1]!.split(',').map((s) => s.trim()));
    expect(sels.length).toBeGreaterThan(100);
    expect(sels.filter((s) => !s.startsWith(SCOPE))).toEqual([]);
  });
  it('no gradients, no glass, no left stripes; raw colours only in the two token blocks', () => {
    expect(css).not.toMatch(/gradient|backdrop-filter|border-left/);
    const rest = css.replace(/^:root\[data-theme='paper'\](\[data-scheme='dark'\])? \{[^}]*\}/gm, '');
    expect(rest).not.toMatch(/#[0-9a-fA-F]{3,8}\b|rgba?\(|hsl/);
  });
  it('dark paper sets every token light paper sets (the drawing of the potato is shared)', () => {
    expect([...dark.keys()].sort()).toEqual([...light.keys()].filter((k) => k !== '--pp-potato').sort());
    for (const k of ['--bg', '--bg2', '--bg3', '--fg', '--fg2', '--fg3', '--line', '--solid', '--on-solid', '--acc', '--on-acc', '--danger']) expect(dark.get(k), k).not.toBe(light.get(k));
  });
  for (const [name, v] of [['light', light], ['dark', dark]] as const) {
    it(`${name} paper: text is at least 4.5:1 on what it sits on, ink lines at least 3:1`, () => {
      const pairs = [
        ['--fg', '--bg'], ['--fg', '--bg2'], ['--fg', '--bg3'], ['--fg2', '--bg'], ['--fg2', '--bg2'], ['--fg2', '--bg3'], ['--fg3', '--bg'], ['--fg3', '--bg2'], ['--fg3', '--bg3'],
        ['--on-solid', '--solid'], ['--on-acc', '--acc'], ['--on-mine', '--mine'], ['--danger', '--bg'], ['--danger', '--bg2'], ['--pp-due', '--bg'], ['--pp-due', '--bg2'],
        ['--pp-knob', '--pp-warm'], ['--accent-fg', '--accent']
      ];
      const low = pairs.map(([a, b]) => [a, b, contrast(v.get(a!)!, v.get(b!)!)] as const).filter((x) => x[2] < 4.5).map((x) => `${x[0]} on ${x[1]} = ${x[2].toFixed(2)}`);
      expect(low).toEqual([]);
      for (const bg of ['--bg', '--bg2']) expect(contrast(v.get('--fg')!, v.get(bg)!)).toBeGreaterThanOrEqual(3);
      // a bot's face (ink eyes and outline) reads on each of its six fills
      for (let n = 1; n <= 6; n++) expect(contrast(v.get('--pf-ink')!, v.get(`--bot-${n}`)!), `bot ${n}`).toBeGreaterThanOrEqual(4.5);
    });
  }
  it('the page loads it after style.css and the offline shell keeps it', () => {
    const html = phone('index.html');
    expect(html.indexOf('paper.css')).toBeGreaterThan(html.indexOf('style.css'));
    expect(phone('sw.js')).toContain("'paper.css'");
  });
});

describe('Paper theme: a pick on the phone only', () => {
  it('is not in the list the PC offers, and a PC that somehow says "paper" gets the default', () => {
    expect(PHONE_THEMES.map((t: any) => t.id)).toEqual(['paper']);
    expect(THEMES.some((t: any) => t.id === 'paper')).toBe(false);
    expect(normalizeTheme('paper')).toBe('dark');
    expect(resolveTheme('pc', 'paper')).toBe('dark');
  });
  it('the pick is kept and applied: its own surfaces, no palette, light and dark from the Appearance setting', () => {
    const data = new Map<string, string>();
    const st = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v), removeItem: (k: string) => void data.delete(k) };
    saveChoice(st, 'paper');
    expect(data.get(THEME_KEY)).toBe('paper');
    expect(savedChoice(st)).toBe('paper');
    expect(resolveTheme('paper', 'pastel')).toBe('paper');
    const root = document.documentElement;
    applyTheme(document, 'paper', 'system', false);
    expect([root.getAttribute('data-theme'), root.hasAttribute('data-palette'), root.getAttribute('data-scheme')]).toEqual(['paper', false, 'light']);
    applyTheme(document, 'paper', 'system', true);
    expect(root.getAttribute('data-scheme')).toBe('dark');
    applyTheme(document, 'paper', 'light', true);
    expect(root.getAttribute('data-scheme')).toBe('light');
  });
  it('has a name in both languages', () => {
    expect(en['theme.paper']).toBe('Paper');
    expect(zh['theme.paper']).toBeTruthy();
  });
  it('the hooks it draws on: a tile that waits for you carries its state, the mark and what it asks; an answer keeps its word for the stamp', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'mochi', name: 'Mochi', state: 'needs_you', lastLine: 'Shall I?' }), bot({ id: 'nimbus', name: 'Nimbus', pinned: true })];
    s.chats.mochi = { rev: 5, bot: s.bots[0], messages: [], job: null, work: null, typing: false, cards: [{ id: 'c1', kind: 'question', action: 'Shall I?', why: '', choices: ['Yes', 'No'], state: 'open', keepGoing: null, connector: null, login: null, mcpAdd: null }] };
    const m = await mountList({ server: s });
    const tile = m.root.querySelector('.tile[data-tile-bot="mochi"]')!;
    expect(tile.getAttribute('data-state')).toBe('needs_you');
    expect(tile.querySelector('.wait-mark')).not.toBeNull();
    expect(tile.querySelector('.tile-sub')!.textContent).toBe('Shall I?');
    expect(m.root.querySelector('.tile[data-tile-bot="nimbus"] .wait-mark')).toBeNull();
    expect(phone('style.css')).toContain('.wait-mark, .tile-sub { display: none; }'); // other themes do not show the hooks
    (m.root.querySelector('.row[data-bot="mochi"]') as HTMLElement).click();
    await waitFor(() => !!m.root.querySelector('.card .btn'));
    (m.root.querySelector('.card .btn') as HTMLElement).click();
    await waitFor(() => !!m.root.querySelector('.card-done'));
    expect(m.root.querySelector('.card-done')!.getAttribute('data-stamp')).toBe('Yes');
  });
});
