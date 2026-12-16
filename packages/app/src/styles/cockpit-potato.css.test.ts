// @vitest-environment node
// Potato Bot styles, every `cockpit-potato*.css` file: grayscale tokens only (no colour literals), every custom
// property exists, every rule sits under the cockpit, both kinds of bubble are filled (no outline), and the text is
// 15 px. One file per area, so later phases touch different files; this test reads all of them.
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const dir = fileURLToPath(new URL('.', import.meta.url));
const FILES = readdirSync(dir)
  .filter((f) => /^cockpit-potato[a-z-]*\.css$/.test(f))
  .sort();
const read = (file: string) => readFileSync(`${dir}${file}`, 'utf8').replace(/\r\n/g, '\n');
const strip = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, '');
const sheets = FILES.map((file) => ({ file, bare: strip(read(file)) }));
const all = sheets.map((s) => s.bare).join('\n');

function definedTokens(): Set<string> {
  const names = new Set<string>();
  for (const file of readdirSync(dir)) {
    if (!file.endsWith('.css')) continue;
    for (const match of readFileSync(`${dir}${file}`, 'utf8').matchAll(/(--[a-zA-Z0-9-]+)\s*:/g)) names.add(match[1]);
  }
  return names;
}

function ruleBody(selector: string): string {
  const start = all.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThan(-1);
  return all.slice(start, all.indexOf('}', start));
}

describe('Potato Bot styles', () => {
  it('has one file per area', () => {
    for (const area of ['', '-list', '-thread', '-composer', '-cards', '-panel', '-ui']) {
      expect(FILES, `cockpit-potato${area}.css`).toContain(`cockpit-potato${area}.css`);
    }
  });

  it('is imported by the code: a file nobody imports styles nothing', () => {
    const sources: string[] = [];
    const walk = (path: string) => {
      for (const entry of readdirSync(path, { withFileTypes: true })) {
        if (entry.isDirectory()) walk(`${path}/${entry.name}`);
        else if (/\.tsx?$/.test(entry.name) && !/\.test\./.test(entry.name)) sources.push(readFileSync(`${path}/${entry.name}`, 'utf8'));
      }
    };
    walk(fileURLToPath(new URL('../components/cockpit/potato', import.meta.url)));
    const code = sources.join('\n');
    for (const file of FILES) expect(code, file).toContain(`styles/${file}'`);
  });

  it.each(sheets.map((s) => [s.file, s.bare] as const))('%s uses no colour literals', (_file, bare) => {
    expect(bare).not.toMatch(/#[0-9a-fA-F]{3,8}\b/);
    // The one exception: a bot's name in a group is tinted from a per-bot hue (--rh), not from a fixed colour.
    expect(bare.replace(/hsl\(var\(--rh\)/g, '')).not.toMatch(/\b(rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/i);
    expect(bare).not.toMatch(/:[^;{}]*\b(black|white|red|green|blue|yellow|orange|purple|pink|gray|grey|silver|navy|teal|maroon|lime|aqua|olive)\b/i);
  });

  it('only reads custom properties that exist', () => {
    const tokens = definedTokens();
    // The page sets its own sizes as inline custom properties (see PotatoLayout.tsx).
    for (const own of ['--potato-list-w', '--potato-list-shown', '--potato-panel-w', '--rh']) tokens.add(own);
    const used = [...all.matchAll(/var\((--[a-zA-Z0-9-]+)/g)].map((m) => m[1]);
    expect(used.length).toBeGreaterThan(0);
    for (const name of used) expect(tokens.has(name), name).toBe(true);
  });

  it.each(sheets.map((s) => [s.file, s.bare] as const))('%s scopes every selector under the cockpit', (_file, bare) => {
    const selectors = [...bare.matchAll(/([^{}]+)\{/g)]
      .map((m) => m[1].trim())
      .filter((s) => !s.startsWith('@') && s !== 'from' && s !== 'to' && !/^\d+%$/.test(s)) // keyframe steps
      .flatMap((s) => s.split(/,(?![^(]*\))/).map((part) => part.trim())); // not the commas inside :is(a, b)
    expect(selectors.length).toBeGreaterThan(0);
    // `.cockpit[data-theme='light'] …` is the light-theme twin of a scoped rule.
    for (const s of selectors) expect(s.startsWith('.cockpit ') || s.startsWith(".cockpit[data-theme='light'] ") || s.startsWith("[data-theme='light'] .cockpit "), s).toBe(true);
  });

  it('fills your bubbles and the bot bubbles, with no outline', () => {
    expect(ruleBody('.cockpit .ck-potato-bubble--you')).toMatch(/background:\s*var\(--fill-active\)/);
    const bot = ruleBody('.cockpit .ck-potato-bubble--bot');
    expect(bot).toMatch(/background:\s*var\(--bg-bubble\)/);
    expect(bot).not.toMatch(/border/);
  });

  it('draws no accent stripe on the open row of the bot list', () => {
    expect(ruleBody('.cockpit .ck-potato-conv.is-active::before')).toMatch(/display:\s*none/);
  });

  it('keeps the hover toolbar out of the message row, so a narrow thread keeps the bubble width', () => {
    expect(ruleBody('.cockpit .ck-potato-line')).toMatch(/position:\s*relative/);
    expect(ruleBody('.cockpit .ck-potato-line > .ck-potato-actions')).toMatch(/position:\s*absolute/);
  });

  it('sets bubble text at 15 px, the list at 280 px by default and the panel between 320 and 1000 px', () => {
    expect(ruleBody('.cockpit .ck-potato-bubble')).toMatch(/font-size:\s*15px/);
    expect(ruleBody('.cockpit .ck-potato-list')).toMatch(/width:\s*var\(--potato-list-w, 280px\)/);
    const panel = ruleBody('.cockpit .ck-potato-panel');
    expect(panel).toMatch(/width:\s*var\(--potato-panel-w, 320px\)/);
    expect(panel).toMatch(/min-width:\s*320px/);
  });
});

describe('toasts and the narrow head', () => {
  it('puts the toasts top-right on the Potato page, never at the bottom middle where the message box is', () => {
    const css = readFileSync(`${dir}cockpit.css`, 'utf8');
    const i = css.indexOf('.cockpit.ck-cockpit--potato .ck-toasts {');
    expect(i).toBeGreaterThan(-1);
    const body = css.slice(i, css.indexOf('}', i));
    expect(body).toContain('top: 60px');
    expect(body).toContain('bottom: auto');
  });

  it('keeps the thread head one line: it never wraps its tools to a second row', () => {
    expect(ruleBody('.cockpit .ck-potato-head')).not.toMatch(/flex-wrap:\s*wrap/);
    expect(ruleBody('.cockpit .ck-potato-head-tools')).not.toMatch(/flex-wrap:\s*wrap/);
    expect(all).toContain('@container potato-thread (max-width: 700px)');
  });
});
