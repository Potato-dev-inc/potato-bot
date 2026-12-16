// @vitest-environment jsdom
// The New look tile and the old-look row of a group both answer a right-click with the app's menu (not the browser's).
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { RoomView } from '../../../lib/potato-rooms';
import { GroupRow } from './GroupRow';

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
const room = { id: 'r1', name: 'test group', unread: 0, bots: [{ id: 'fish', name: 'Fish' }] } as unknown as RoomView;

describe('GroupRow right-click', () => {
  it.each([
    ['tile', new Map()],
    ['row', undefined],
  ])('the %s opens the app menu at the pointer and blocks the browser menu', (_name, avatars) => {
    const onMenu = vi.fn();
    act(() => root.render(<GroupRow room={room} active={false} onOpen={() => {}} avatars={avatars} onMenu={onMenu} />));
    const e = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 12, clientY: 34 });
    act(() => void host.querySelector('button')!.dispatchEvent(e));
    expect(e.defaultPrevented).toBe(true);
    expect(onMenu).toHaveBeenCalledWith(12, 34);
  });
});
