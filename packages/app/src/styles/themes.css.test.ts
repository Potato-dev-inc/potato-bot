// A theme is a palette on the black base: every colour theme sets exactly the palette tokens (no background, surface, text or border
// token: black stays black), the same set as Default, and each colour is readable on the dark surfaces it sits on.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { THEMES } from '../lib/themes';
import { ZH_TW } from '../locales/zh-TW';

const css = (f: string) => readFileSync(join(__dirname, f), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
const FILES = ['theme.css', 'cockpit.css', 'settings.css', 'themes.css'].map(css);

/** Tokens a theme sets: every declaration of a rule whose selector list names that theme (Default: :root, .cockpit, .settings alone). */
function tokens(id: string): Map<string, string> {
  const out = new Map<string, string>();
  const rule = /([^{}]+)\{([^{}]*)\}/g;
  for (const file of FILES) {
    for (const [, sel, body] of file.matchAll(rule)) {
      const parts = sel.split(',').map((s) => s.trim());
      const hit = id === 'dark' ? parts.some((s) => s === ':root' || s === '.cockpit' || s === '.settings') : parts.some((s) => s.includes(`[data-theme='${id}']`));
      if (!hit || (id !== 'dark' && !/^(:root|\.cockpit|\.settings)$|data-theme/.test(parts[0]))) continue;
      for (const [, name, value] of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) out.set(name, value.trim());
    }
  }
  return out;
}

const PALETTE = [
  '--accent', '--accent-hover', '--accent-press', '--accent-soft', '--accent-line', '--accent-fg', '--focus', '--pm-accent',
  ...[1, 2, 3, 4, 5, 6].map((n) => `--bot-${n}`),
  ...['run', 'think', 'wait', 'err', 'sleep'].map((n) => `--st-${n}`),
  ...['computer', 'routines', 'skills', 'memory', 'settings'].map((n) => `--tab-${n}`),
  '--chip-ok', '--chip-fail',
  ...['keyword', 'string', 'number', 'comment', 'fn', 'type'].map((n) => `--syn-${n}`),
].sort();

function lum(rgb: number[]): number {
  const [r, g, b] = rgb.map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
const rgb = (v: string): number[] => {
  if (/^#[0-9a-f]{6}$/i.test(v)) return [1, 3, 5].map((i) => parseInt(v.slice(i, i + 2), 16));
  throw new Error(`not a solid colour: ${v}`);
};
const ratio = (a: string, b: string) => {
  const [x, y] = [lum(rgb(a)), lum(rgb(b))].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
// The dark surfaces the colours sit on (cockpit.css): page, side, raised, bubble, and a bot-tinted face/row (at most 16% of the colour on side).
const SURFACES = ['#141414', '#0a0a0a', '#1c1c1c', '#1f1f1f'];
const COLOURS = PALETTE.filter((k) => /^--(bot|st|tab|chip|syn)-/.test(k) || k === '--accent');
const COLOUR_THEMES = THEMES.filter((t) => !['dark', 'light'].includes(t.id));

describe('themes.css', () => {
  const all = (id: string) => tokens(id);
  it('Default defines every palette token', () => {
    expect([...all('dark').keys()].filter((k) => PALETTE.includes(k)).sort()).toEqual(PALETTE);
  });
  for (const t of COLOUR_THEMES) {
    it(`${t.name} sets exactly the palette tokens and nothing about backgrounds, surfaces, text or borders`, () => {
      expect([...all(t.id).keys()].sort()).toEqual(PALETTE);
    });
    it(`${t.name}: every colour is at least 4.5:1 on the dark surfaces`, () => {
      const v = all(t.id);
      const failures: string[] = [];
      for (const k of COLOURS) for (const bg of SURFACES) {
        const r = ratio(v.get(k)!, bg);
        if (r < 4.5) failures.push(`${k} ${v.get(k)} on ${bg} = ${r.toFixed(2)}`);
      }
      for (const k of ['--bot-1', '--bot-2', '--bot-3', '--bot-4', '--bot-5', '--bot-6']) {
        const mix = (c: string) => '#' + rgb('#0a0a0a').map((b, i) => Math.round(b * 0.84 + rgb(c)[i] * 0.16).toString(16).padStart(2, '0')).join('');
        const r = ratio(v.get(k)!, mix(v.get(k)!));
        if (r < 4.5) failures.push(`${k} on its own tint = ${r.toFixed(2)}`);
      }
      expect(ratio(v.get('--accent-fg')!, v.get('--accent')!)).toBeGreaterThanOrEqual(4.5);
      expect(ratio(v.get('--accent-fg')!, v.get('--accent-hover')!)).toBeGreaterThanOrEqual(4.5);
      expect(failures).toEqual([]);
    });
    it(`${t.name}: the six bot colours are told apart by lightness as well as hue`, () => {
      const v = all(t.id);
      const ls = [1, 2, 3, 4, 5, 6].map((n) => lum(rgb(v.get(`--bot-${n}`)!)));
      for (let i = 0; i < 6; i++) for (let j = i + 1; j < 6; j++) expect(Math.abs(ls[i] - ls[j]), `${i + 1} vs ${j + 1}`).toBeGreaterThanOrEqual(0.012);
    });
    it(`${t.name}: the picker card dots are the theme's accent and bot colours`, () => {
      const v = all(t.id);
      const hex = (k: string) => v.get(k)!.toLowerCase();
      expect(t.dots).toEqual([hex('--accent'), ...[1, 2, 3, 4, 5].map((n) => hex(`--bot-${n}`))]);
    });
  }
  it('the palette rules only run when a colour theme is on, and never set a background on a surface', () => {
    const file = css('themes.css');
    const rules = [...file.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(([, sel]) => sel.includes('data-palette'));
    expect(rules.length).toBeGreaterThan(10);
    for (const [, , body] of rules) expect(body).not.toMatch(/gradient|backdrop-filter|border-left/);
  });
  it('Paper is a look only the phone has: the PC list and the palette file do not know it (it sets its own surfaces, in phone/paper.css)', () => {
    expect(THEMES.map((t) => t.id as string)).not.toContain('paper');
    expect(css('themes.css')).not.toMatch(/paper/i);
  });
  it('every theme name has a Traditional Chinese name', () => {
    for (const t of THEMES) expect(ZH_TW[t.name], t.name).toBeTruthy();
  });
});
