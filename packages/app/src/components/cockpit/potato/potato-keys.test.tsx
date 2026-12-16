// @vitest-environment jsdom
// Ctrl/Cmd+B and Ctrl/Cmd+Shift+B (Ctrl+\ is the split view's, so the page does not take it).
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { describe, expect, it, vi } from 'vitest';
import { isHelpShortcut, isListShortcut, isNewBotShortcut, isPanelShortcut, usePotatoKeys } from './potato-keys';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const key = (init: KeyboardEventInit) => new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });

describe('the shortcut tests', () => {
  it('Ctrl+B or Cmd+B is the list; with Shift it is the panel', () => {
    expect(isListShortcut(key({ key: 'b', ctrlKey: true }))).toBe(true);
    expect(isListShortcut(key({ key: 'b', metaKey: true }))).toBe(true);
    expect(isListShortcut(key({ key: 'B', ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(isPanelShortcut(key({ key: 'B', ctrlKey: true, shiftKey: true }))).toBe(true);
    expect(isPanelShortcut(key({ key: 'B', metaKey: true, shiftKey: true }))).toBe(true);
    expect(isPanelShortcut(key({ key: 'b', ctrlKey: true }))).toBe(false);
  });

  it("a plain b, Alt+B and Ctrl+\\ are not the page's", () => {
    for (const e of [key({ key: 'b' }), key({ key: 'b', altKey: true, ctrlKey: true }), key({ key: '\\', ctrlKey: true })]) {
      expect(isListShortcut(e)).toBe(false);
      expect(isPanelShortcut(e)).toBe(false);
    }
  });
});

function Probe({ toggleList, togglePanel }: { toggleList: () => void; togglePanel: () => void }) {
  usePotatoKeys({ toggleList, togglePanel });
  return null;
}

describe('usePotatoKeys', () => {
  it('toggles the right thing, stops the browser, and lets go when the page goes away', () => {
    const toggleList = vi.fn();
    const togglePanel = vi.fn();
    const host = document.createElement('div');
    const root = createRoot(host);
    act(() => root.render(<Probe toggleList={toggleList} togglePanel={togglePanel} />));

    const list = key({ key: 'b', ctrlKey: true });
    act(() => void window.dispatchEvent(list));
    expect(toggleList).toHaveBeenCalledTimes(1);
    expect(list.defaultPrevented).toBe(true);

    act(() => void window.dispatchEvent(key({ key: 'B', ctrlKey: true, shiftKey: true })));
    expect(togglePanel).toHaveBeenCalledTimes(1);
    expect(toggleList).toHaveBeenCalledTimes(1);

    // typing in the message box does not get in the way: these are chords
    const field = document.createElement('textarea');
    document.body.appendChild(field);
    act(() => void field.dispatchEvent(key({ key: 'b', metaKey: true })));
    expect(toggleList).toHaveBeenCalledTimes(2);
    field.remove();

    // the split view's key is left alone
    const split = key({ key: '\\', ctrlKey: true });
    act(() => void window.dispatchEvent(split));
    expect(split.defaultPrevented).toBe(false);

    act(() => root.unmount());
    act(() => void window.dispatchEvent(key({ key: 'b', ctrlKey: true })));
    expect(toggleList).toHaveBeenCalledTimes(2);
  });
});

describe('Ctrl/Cmd+N', () => {
  it('is the New bot key, not with Shift or Alt', () => {
    expect(isNewBotShortcut(key({ key: 'n', ctrlKey: true }))).toBe(true);
    expect(isNewBotShortcut(key({ key: 'N', metaKey: true }))).toBe(true);
    expect(isNewBotShortcut(key({ key: 'n', ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(isNewBotShortcut(key({ key: 'n', ctrlKey: true, altKey: true }))).toBe(false);
    expect(isNewBotShortcut(key({ key: 'n' }))).toBe(false);
  });

  it('opens the picker through the page, and does nothing when the page gave no action', () => {
    const newBot = vi.fn();
    const host = document.createElement('div');
    const root = createRoot(host);
    function WithNew() {
      usePotatoKeys({ toggleList: () => {}, togglePanel: () => {}, newBot });
      return null;
    }
    act(() => root.render(<WithNew />));
    const e = key({ key: 'n', ctrlKey: true });
    act(() => void window.dispatchEvent(e));
    expect(newBot).toHaveBeenCalledTimes(1);
    expect(e.defaultPrevented).toBe(true);
    act(() => root.unmount());
    const plain = key({ key: 'n', ctrlKey: true });
    act(() => void window.dispatchEvent(plain));
    expect(newBot).toHaveBeenCalledTimes(1);
  });
});

describe('jump keys stand down', () => {
  function mount(actions: Parameters<typeof usePotatoKeys>[0]) {
    const host = document.createElement('div');
    const root = createRoot(host);
    function P() {
      usePotatoKeys(actions);
      return null;
    }
    act(() => root.render(<P />));
    return () => act(() => root.unmount());
  }

  it('Ctrl+/ and ? open the help, but not while typing and Ctrl+N not in a dialog or another field', () => {
    expect(isHelpShortcut(key({ key: '/', ctrlKey: true }))).toBe(true);
    expect(isHelpShortcut(key({ key: '?', shiftKey: true }))).toBe(true);
    expect(isHelpShortcut(key({ key: '/' }))).toBe(false);
    const newBot = vi.fn();
    const help = vi.fn();
    const stop = mount({ toggleList: () => {}, togglePanel: () => {}, newBot, help });
    const search = document.createElement('input');
    const composer = document.createElement('textarea');
    composer.className = 'ck-potato-field';
    document.body.append(search, composer);
    act(() => void search.dispatchEvent(key({ key: 'n', ctrlKey: true })));
    act(() => void search.dispatchEvent(key({ key: '?', shiftKey: true })));
    act(() => void composer.dispatchEvent(key({ key: '?', shiftKey: true })));
    expect(newBot).not.toHaveBeenCalled();
    expect(help).not.toHaveBeenCalled();
    act(() => void composer.dispatchEvent(key({ key: 'n', ctrlKey: true })));
    expect(newBot).toHaveBeenCalledTimes(1);
    act(() => void document.body.dispatchEvent(key({ key: '?', shiftKey: true })));
    expect(help).toHaveBeenCalledTimes(1);
    const dialog = document.createElement('div');
    dialog.setAttribute('aria-modal', 'true');
    document.body.append(dialog);
    act(() => void document.body.dispatchEvent(key({ key: 'n', ctrlKey: true })));
    expect(newBot).toHaveBeenCalledTimes(1);
    dialog.remove();
    search.remove();
    composer.remove();
    stop();
  });
});
