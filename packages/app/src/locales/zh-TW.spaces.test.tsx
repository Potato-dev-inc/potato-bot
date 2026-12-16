// @vitest-environment jsdom
// The Spaces page in zh-TW shows no English: the empty page, the page with a space (feed, menus, people, bots), and the Invite,
// Join, Bots (with Add my bot) and Space info sheets. Names and what people typed stay as they are. A new English-only string fails here.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import type { SpaceDetail, SpaceMessage, SpacesView } from '../lib/spaces';
import { botList } from '../components/spaces/botTestKit';
import { ZH_TW } from './zh-TW';
import { ZH_TW_SPACES } from './zh-TW.spaces';
import { waitCaption, type Question } from '../lib/questions';

const state = vi.hoisted(() => ({
  view: null as SpacesView | null,
  detail: null as SpaceDetail | null,
  messages: [] as SpaceMessage[],
  invite: vi.fn(async (_space: string) => null as unknown),
}));

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => null) }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));
vi.mock('../lib/spaces', async (importOriginal) => {
  const orig = await importOriginal<typeof import('../lib/spaces')>();
  return {
    ...orig,
    useSpaces: () => ({
      view: state.view, error: null, create: async () => 's9', invite: state.invite, cancelInvite: async () => {},
      join: async () => true, answer: async () => {}, cancelJoin: async () => {},
    }),
    useSpace: () => ({ detail: state.detail, error: null, reload: () => {} }),
    useChannel: () => ({ messages: state.messages, atStart: true, loadOlder: async () => {}, send: async () => null, error: null }),
    useSpaceBots: () => ({ list: botList(), error: null, set: () => {} }),
  };
});

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

import { SpacesPage } from '../components/spaces/SpacesPage';

/** Sentences with real English words that are still on screen: text nodes plus aria-label, title, alt and placeholder. */
function english(host: HTMLElement): string[] {
  const found = new Set<string>();
  const walker = document.createTreeWalker(host, NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) found.add((walker.currentNode.textContent ?? '').trim());
  host.querySelectorAll('[aria-label],[title],[alt],[placeholder]').forEach((el) => {
    for (const a of ['aria-label', 'title', 'alt', 'placeholder']) found.add(el.getAttribute(a) ?? '');
  });
  // Names that stay as they are: the space, the people, the channels, the bots, what people typed, product names, the link start.
  const same = /^(Potato( Bot)?|Owl club|Quiet|Ann|Kim|Far space|[ab].txt|Me, Sam, Ann|general|books|Me|Sam|Ren|hello|Hi Ren|[# ]*general|#general|Message #general|.*的(Hoot|Cat|fish|cat)|Hoot|pms1:…|[\d.: %$/]+|[A-Z0-9-]{6,})$/;
  return [...found].filter((s) => /[A-Za-z]{3}/.test(s) && !/[㐀-鿿]/.test(s) && !same.test(s));
}

const member = (over = {}) => ({ member: 'm2', name: 'Sam', role: 'member' as const, presence: 'online' as const, blocked: false, isMe: false, short: 'EF56-GH78', ...over });
const detail = (over: Partial<SpaceDetail> = {}): SpaceDetail => ({
  id: 's1', name: 'Owl club', isOwner: true, myMember: 'm1', ownerName: 'Ren',
  channels: [{ id: 'c1', name: 'general', archived: false, unread: 0 }],
  members: [member({ member: 'm1', name: 'Me', role: 'owner', isMe: true }), member(), member({ member: 'm3', name: 'Ann', presence: 'offline', blocked: true })],
  openInvites: 0, relayed: true, anyoneOnline: false, state: 'active', leavePending: true,
  bots: [
    { id: 'b1', name: 'Ren的Hoot', ownerName: 'Ren', mine: true, muted: false, silenced: false, dayCap: 30, usedToday: 0, refused: null },
    { id: 'b2', name: 'Sam的Cat', ownerName: 'Sam', mine: false, muted: true },
  ],
  botRules: { perPerson: 3, channels: ['c1'] }, ...over,
});
const msg = (over: Partial<SpaceMessage> = {}): SpaceMessage => ({
  id: 'x1', channel: 'c1', member: 'm2', authorName: 'Sam', isFish: false, isMine: false, createdAtMs: Date.now() - 86_400_000, text: 'hello',
  replyTo: null, replyPreview: null, deleted: null, reactions: [], file: null, blocked: false, ...over,
});
const messages = (): SpaceMessage[] => [
  msg(),
  msg({ id: 'x2', member: 'm1', authorName: 'Me', isMine: true, createdAtMs: Date.now(), replyTo: 'x1', replyPreview: { authorName: 'Sam', text: 'hello' }, reactions: [{ code: 'thumbs_up', count: 2, mine: true }] }),
  msg({ id: 'x3', isFish: true, botId: 'b1', authorName: 'Ren的Hoot', ownerName: 'Ren', ownedByMe: true, createdAtMs: Date.now() }),
  msg({ id: 'x4', deleted: { byName: 'Sam', byOwner: false }, createdAtMs: Date.now() }),
  msg({ id: 'x5', deleted: { byName: 'Ren', byOwner: true }, createdAtMs: Date.now() }),
  msg({ id: 'x6', blocked: true, createdAtMs: Date.now() }),
  msg({ id: 'x7', file: { sha: 'f', name: 'a.txt', size: 2048, have: false, state: 'idle', percent: 0 }, createdAtMs: Date.now() }),
  msg({ id: 'x8', file: { sha: 'g', name: 'b.txt', size: 5, have: false, state: 'getting', percent: 40 }, createdAtMs: Date.now() }),
];

let host: HTMLDivElement;
let root: Root;
const click = async (el: Element | null | undefined) => {
  if (!el) throw new Error('nothing to click');
  await act(async () => (el as HTMLElement).click());
  await act(async () => {});
};
const byText = (label: string) => [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === label) as HTMLButtonElement | undefined;
const zh = (key: string) => {
  const v = ZH_TW[key];
  if (!v) throw new Error(`no zh-TW entry for ${key}`);
  return v;
};
const view = (over: Partial<SpacesView> = {}): SpacesView => ({
  spaces: [{ id: 's1', name: 'Owl club', isOwner: true, unread: 2, members: 3, online: 1 }, { id: 's2', name: 'Quiet', isOwner: true, unread: 0, members: 1, online: 0 }],
  requests: [], joining: [], invites: [], online: false, relayed: true, showOnline: true, ...over,
});
async function render() {
  await act(async () => root.render(<SpacesPage />));
  await act(async () => {});
}

beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  setLocalePref('zh-TW');
  state.view = view();
  state.detail = detail();
  state.messages = messages();
  state.invite.mockReset();
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  resetLocaleForTests(['en-US']);
});

describe('Spaces in zh-TW, no English left', () => {
  it('the empty page, offline, and the join sheet from it', async () => {
    state.view = view({ spaces: [] });
    await render();
    expect(english(document.body)).toEqual([]);
    expect(document.body.textContent).toContain(zh('Make your first space'));
    await click(byText(zh('I have an invite')));
    expect(english(document.body)).toEqual([]);
    expect(document.body.textContent).toContain(zh('Join a space'));
  });

  it('the join sheet while waiting, and a request to let someone in', async () => {
    state.view = view({
      joining: [{ space: 'sx', spaceName: 'Far space', state: 'wrongWords', triesLeft: 1 } as never],
      requests: [{ id: 1, space: 's1', spaceName: 'Owl club', name: 'Kim', short: 'AB12-CD34', receivedAtMs: 0, answerByMs: 1 }],
    });
    await render();
    expect(english(document.body).filter((s) => s !== 'Kim')).toEqual([]);
  });

  it('the page with a space: header, feed, message menu, people, bots strip, banners', async () => {
    await render();
    expect(english(document.body)).toEqual([]);
    expect(document.body.textContent).toContain(zh('Space info'));
    await click(document.querySelector('.ck-spaces-msg .ck-spaces-more'));
    await click(byText(zh('React')));
    expect(english(document.body)).toEqual([]);
    await click(byText(zh('Delete')));
    expect(english(document.body)).toEqual([]);
    await click(byText(zh('Cancel')));
    const more = [...document.querySelectorAll('.ck-spaces-member-actions .ck-spaces-more')][0];
    await click(more);
    await click(byText(zh('Block')) ?? byText(zh('Unblock')));
    expect(english(document.body)).toEqual([]);
  });

  it('the header menu and the Leave sheet; an owner cannot leave; a left space has its banner', async () => {
    await render();
    await click(document.querySelector('[aria-label="空間操作"]'));
    expect(english(document.body)).toEqual([]);
    state.detail = detail({ isOwner: false, members: [member({ member: 'm1', name: 'Me', isMe: true })], state: 'removed' });
    await render();
    expect(english(document.body)).toEqual([]);
    await click(byText(zh('Delete my copy')));
    expect(english(document.body)).toEqual([]);
  });

  it('the Invite sheet, with the QR code, and the list of open invites', async () => {
    const made = { id: 'i1', space: 's1', link: 'pms1:abc', words: ['one', 'two', 'three', 'four', 'five', 'six', 'seven', 'eight'], qr: 'pms1:abc#x', expiresAtMs: Date.now() + 3_600_000, state: 'open' as const };
    state.invite.mockImplementation(async () => made);
    await render();
    await click(byText(zh('Invite people')));
    await click(byText(zh('Show QR code')));
    // The eight invite words are the code itself: they stay English.
    expect(english(document.body).filter((s) => !made.words.includes(s))).toEqual([]);
    expect(document.body.textContent).toContain(zh('Copy link'));
    await click(byText(zh('Done')));
    state.view = view({ invites: [made] });
    await render();
    await click(byText(zh('Invite people')));
    expect(english(document.body)).toEqual([]);
  });

  it('the Bots panel, the Add my bot sheet, and the Space info sheet', async () => {
    await render();
    await click(byText(zh('Bots')));
    expect(english(document.body)).toEqual([]);
    expect(document.body.textContent).toContain(zh('Add my bot'));
    await click(byText(zh('Add my bot')));
    expect(english(document.body)).toEqual([]);
    await click(byText(zh('Cancel')));
    await click(byText(zh('Close')));
    await click(byText(zh('Space info')));
    expect(english(document.body)).toEqual([]);
    expect(document.body.textContent).toContain(zh('Show when I\'m online'));
  });
});

describe('zh-TW.spaces.ts', () => {
  const holes = (s: string) => (s.match(/\{\w+\}/g) ?? []).sort();
  it('every entry keeps the {placeholders} of its English key and says something', () => {
    for (const [key, value] of Object.entries(ZH_TW_SPACES)) {
      expect(holes(value), key).toEqual(holes(key));
      expect(value.trim(), key).not.toBe('');
    }
  });
  it('the ask_user wait line is all zh-TW too (it shares timeLeftText)', () => {
    const q = { agent: 'Claude', expires_at_ms: 8 * 60_000 } as Question;
    expect(waitCaption(q, 0)).toBe('Claude 將在 8 分鐘後停止等待');
  });
  it('is part of the dictionary the app reads', () => {
    for (const key of Object.keys(ZH_TW_SPACES)) expect(ZH_TW[key], key).toBeTruthy();
  });
});
