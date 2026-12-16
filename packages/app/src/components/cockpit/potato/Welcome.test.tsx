// @vitest-environment jsdom
// The first-run welcome: three steps; the key step is a button until a key is saved, then it reads done.
// A bot that needs a key says so in its message box.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { GET_KEY_URL } from '../../../lib/potato';
import { tauri } from '../../../lib/tauri';
import { Welcome } from './Welcome';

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

const button = (label: string) => [...host.querySelectorAll('button')].find((b) => b.textContent === label);

describe('Welcome', () => {
  it('has three steps and opens the picker from step 1', () => {
    const onNewBot = vi.fn();
    act(() => root.render(<Welcome keySet={false} onNewBot={onNewBot} />));
    expect(host.querySelectorAll('li')).toHaveLength(3);
    act(() => button('New helper')!.click());
    expect(onNewBot).toHaveBeenCalledOnce();
    expect(button('Add key')).toBeDefined();
  });
  it('explains what a key is and opens the key page from Get a key, until a key is saved', () => {
    const open = vi.spyOn(tauri, 'openExternalUrl').mockResolvedValue(undefined as never);
    act(() => root.render(<Welcome keySet={false} onNewBot={() => {}} />));
    expect(host.textContent).toContain('A key is a secret code');
    act(() => button('Get a key')!.click());
    expect(open).toHaveBeenCalledWith(GET_KEY_URL);
    act(() => root.render(<Welcome keySet onNewBot={() => {}} />));
    expect(button('Get a key')).toBeUndefined();
  });
  it('shows the key step as done once a key is saved', () => {
    act(() => root.render(<Welcome keySet onNewBot={() => {}} />));
    expect(button('Add key')).toBeUndefined();
    expect(host.textContent).toContain('AI key saved');
  });
});
