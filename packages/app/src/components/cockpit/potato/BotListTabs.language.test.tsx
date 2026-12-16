// @vitest-environment jsdom
// The Bots | Activity switch of the bot list and the Details | Members tabs of a group panel are Traditional Chinese
// when the app language is, and so is the voice switch (they were English: the labels were read once when the file loaded).
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref } from '../../../lib/i18n';
import type { RoomView } from '../../../lib/potato-rooms';
import { BotList } from './BotList';
import { PersonaSwitch } from './PersonaSwitch';
import { RoomPanel } from './RoomPanel';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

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

it('the bot list switch reads in Chinese', async () => {
  setLocalePref('zh-TW');
  await act(async () => root.render(<BotList bots={[]} avatars={new Map()} openId={null} onOpen={() => {}} onNew={() => {}} candidates={[]} onUseCompanion={() => {}} />));
  const labels = [...host.querySelectorAll('.ck-potato-views button')].map((b) => b.textContent);
  expect(labels).toEqual(['小幫手', '動態']);
});

it('the group panel tabs read in Chinese', async () => {
  setLocalePref('zh-TW');
  const room = { id: 'r', name: 'Plans', bots: [], mode: 'listen' } as unknown as RoomView;
  await act(async () => root.render(<RoomPanel room={room} avatars={new Map()} onClose={() => undefined} onOpenBot={() => undefined} />));
  expect([...host.querySelectorAll('[role="tab"]')].map((b) => b.textContent)).toEqual(['詳細資料', '成員']);
});

it('the voice switch reads in Chinese', async () => {
  setLocalePref('zh-TW');
  await act(async () => root.render(<PersonaSwitch value="fish" onChange={() => {}} />));
  expect([...host.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['小魚', 'Potato', '專業']);
});
