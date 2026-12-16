// @vitest-environment jsdom
// Run 35 (speed): when one bot moves, the other rows of the list are not drawn again (a long list drew every row,
// every face, for each reply, each hover and each key typed in the search box).
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { AvatarId } from '../../../lib/companion';
import { BotList, type BotListProps } from './BotList';
import { bot } from './test-helpers';

const faceDraws = vi.hoisted(() => new Map<string, number>());
vi.mock('./PotatoCharacter', () => ({
  PotatoCharacter: ({ id }: { id: string }) => {
    faceDraws.set(id, (faceDraws.get(id) ?? 0) + 1);
    return null;
  },
  CharacterCluster: () => null,
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  faceDraws.clear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const NOW = new Date(2026, 10, 1, 15, 0).getTime();
const props = (over: Partial<BotListProps>): BotListProps => ({
  bots: [],
  avatars: new Map<string, AvatarId>(),
  openId: null,
  onOpen: () => {},
  onNew: () => {},
  candidates: [],
  onUseCompanion: () => {},
  now: NOW,
  ...over,
});

describe('BotList, drawing', () => {
  it('draws only the row of the bot that moved', () => {
    const a = bot({ id: 'a', name: 'Aa', lastAt: NOW - 60_000 });
    const b = bot({ id: 'b', name: 'Bb', lastAt: NOW - 120_000 });
    const c = bot({ id: 'c', name: 'Cc', lastAt: NOW - 180_000 });
    act(() => root.render(<BotList {...props({ bots: [a, b, c], onOpen: () => {} })} />));
    expect([...faceDraws.values()]).toEqual([1, 1, 1]);
    faceDraws.clear();
    // The next read: a new list, new objects only for the bot that changed, a new handler from the page.
    act(() => root.render(<BotList {...props({ bots: [a, { ...b, lastLine: 'A new reply' }, c], onOpen: () => {} })} />));
    expect(faceDraws.get('b')).toBe(1);
    expect(faceDraws.get('a') ?? 0).toBe(0);
    expect(faceDraws.get('c') ?? 0).toBe(0);
  });

  it('opens the right bot through the stable handler, and the latest onOpen', () => {
    const first = vi.fn();
    const second = vi.fn();
    const bots = [bot({ id: 'a', name: 'Aa' }), bot({ id: 'b', name: 'Bb' })];
    act(() => root.render(<BotList {...props({ bots, onOpen: first })} />));
    act(() => root.render(<BotList {...props({ bots, onOpen: second })} />));
    const row = [...host.querySelectorAll<HTMLButtonElement>('.ck-potato-conv')].find((r) => r.textContent?.includes('Bb'))!;
    act(() => row.dispatchEvent(new MouseEvent('click', { bubbles: true })));
    expect(first).not.toHaveBeenCalled();
    expect(second).toHaveBeenCalledWith('b');
  });
});
