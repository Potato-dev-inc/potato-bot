// @vitest-environment jsdom
// The potato characters: a stable shape and colour per bot id, drawn in every theme's bot colour, a group pile capped at four.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { POTATO_SHAPES, botShapeIndex } from '../../../lib/potato-characters';
import { THEMES, botColorIndex } from '../../../lib/themes';
import { ChatMarkdown } from '../../chat/ChatMarkdown';
import { CharacterCluster, CLUSTER_MAX, PotatoCharacter, mentionChips } from './PotatoCharacter';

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
});

const ids = Array.from({ length: 400 }, (_, i) => `bot-${i}`);

describe('potato characters', () => {
  it('there are eight shapes, each one body path with two eyes', () => {
    expect(POTATO_SHAPES).toHaveLength(8);
    for (const shape of POTATO_SHAPES) {
      expect(shape.body.match(/M/g)).toHaveLength(1);
      expect(shape.body.endsWith('Z')).toBe(true);
      expect(shape.eyes).toHaveLength(2);
    }
    expect(new Set(POTATO_SHAPES.map((s) => s.body)).size).toBe(8);
  });

  it('a bot keeps its shape: the same id gives the same shape, and ids spread over all eight', () => {
    expect(botShapeIndex('fish')).toBe(botShapeIndex('fish'));
    expect(new Set(ids.map(botShapeIndex)).size).toBe(8);
    for (const id of ids) expect(botShapeIndex(id)).toBeLessThan(8);
  });

  it('shape and colour are picked apart: every colour meets every shape', () => {
    expect(new Set(ids.map((id) => `${botShapeIndex(id)}-${botColorIndex(id)}`)).size).toBe(48);
  });

  it('draws the shape of the id in the bot colour of the id, hidden from screen readers', () => {
    act(() => root.render(<PotatoCharacter id="fish" size={72} />));
    const svg = host.querySelector('svg.pf')!;
    expect(svg.getAttribute('aria-hidden')).toBe('true');
    expect(svg.getAttribute('data-shape')).toBe(String(botShapeIndex('fish')));
    expect((svg as SVGElement).style.getPropertyValue('--pf')).toBe(`var(--bot-${botColorIndex('fish')})`);
    expect(svg.querySelector('.pf-body')?.getAttribute('d')).toBe(POTATO_SHAPES[botShapeIndex('fish')]!.body);
    expect(svg.querySelectorAll('.pf-eye')).toHaveLength(2);
    expect(svg.getAttribute('width')).toBe('72');
  });

  it('renders in every theme: each theme sets the six bot colours the characters are filled with', () => {
    const css = readFileSync(resolve(__dirname, '../../../styles/themes.css'), 'utf8');
    const own = readFileSync(resolve(__dirname, '../../../styles/potato-characters.css'), 'utf8');
    expect(own).toMatch(/\.pf-body,\s*\.pf-extra\s*\{\s*fill: var\(--pf/);
    expect(own.replace(/\/\*[\s\S]*?\*\//g, '')).not.toMatch(/gradient|backdrop-filter/);
    for (const theme of THEMES) {
      if (theme.id === 'light') continue; // Light uses Default's colours, darkened in potato-characters.css
      const start = theme.id === 'dark' ? css.indexOf(':root {') : css.indexOf(`:root[data-theme='${theme.id}']`);
      expect(start, theme.id).toBeGreaterThanOrEqual(0);
      const block = css.slice(start, css.indexOf('}', start));
      for (let n = 1; n <= 6; n++) expect(block, `${theme.id} --bot-${n}`).toMatch(new RegExp(`--bot-${n}: #[0-9a-f]{6};`));
    }
    expect(own).toContain("[data-theme='light'] .pf-body");
  });

  it('the typing bob and the hover blink run only when motion is allowed', () => {
    const own = readFileSync(resolve(__dirname, '../../../styles/potato-characters.css'), 'utf8');
    const outside = own.slice(0, own.indexOf('@media (prefers-reduced-motion: no-preference)'));
    expect(outside).not.toContain('animation:');
    act(() => root.render(<PotatoCharacter id="fish" size={24} working />));
    expect(host.querySelector('svg.pf.is-working')).not.toBeNull();
  });
});

describe('group pile', () => {
  it('shows every member up to four, and never more than four', () => {
    expect(CLUSTER_MAX).toBe(4);
    for (const n of [1, 2, 3, 4, 5, 9]) {
      act(() => root.render(<CharacterCluster ids={ids.slice(0, n)} size={50} />));
      expect(host.querySelectorAll('.pf-pile > svg.pf')).toHaveLength(Math.min(n, 4));
    }
    act(() => root.render(<CharacterCluster ids={ids.slice(0, 7)} size={22} row />));
    expect(host.querySelectorAll('.pf-row > svg.pf')).toHaveLength(4);
    expect(host.querySelector('.pf-row')?.getAttribute('aria-hidden')).toBe('true');
  });

  it('an empty group draws nothing and does not throw', () => {
    act(() => root.render(<CharacterCluster ids={[]} size={50} />));
    expect(host.querySelectorAll('svg')).toHaveLength(0);
  });
});

describe('mention chips', () => {
  const bots = [
    { id: 'a', name: 'Research' },
    { id: 'b', name: 'Research helper' },
  ];
  it('puts the small character before a bot name and keeps the name as text', () => {
    act(() => root.render(<p>{mentionChips('hi @Researchhelper and @research, not @Nobody or mail@research.com', bots)}</p>));
    const chips = [...host.querySelectorAll('.ck-potato-mention')];
    expect(chips.map((c) => c.textContent)).toEqual(['@Researchhelper', '@research']);
    expect(chips[0]!.querySelector('svg.pf')?.getAttribute('data-shape')).toBe(String(botShapeIndex('b')));
    expect(host.textContent).toBe('hi @Researchhelper and @research, not @Nobody or mail@research.com');
  });

  it('text with no mention is returned as it is', () => {
    expect(mentionChips('plain words', bots)).toBe('plain words');
    expect(mentionChips('@Researcher', bots)).toBe('@Researcher');
  });

  it('a bot reply gets chips in its text but never inside code', () => {
    const decorate = (text: string) => mentionChips(text, bots);
    act(() => root.render(<ChatMarkdown text={'ask @Researchhelper, run `@Researchhelper`'} decorateText={decorate} />));
    expect(host.querySelectorAll('.ck-potato-mention')).toHaveLength(1);
    expect(host.querySelector('code')?.textContent).toBe('@Researchhelper');
  });
});
