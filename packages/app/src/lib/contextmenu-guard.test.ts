// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { allowsNativeContextMenu, installContextMenuGuard } from './contextmenu-guard';

let off: (() => void) | null = null;
afterEach(() => {
  off?.();
  off = null;
  document.body.innerHTML = '';
});
const rightClick = (el: Element) => {
  const e = new MouseEvent('contextmenu', { bubbles: true, cancelable: true });
  el.dispatchEvent(e);
  return e.defaultPrevented;
};

describe('the right-click guard', () => {
  it('blocks the browser menu on the page, and keeps it in a text box, over a selection and in a terminal', () => {
    off = installContextMenuGuard();
    document.body.innerHTML = '<div id="page">x</div><textarea id="box"></textarea><div class="xterm"><span id="t">t</span></div>';
    expect(rightClick(document.getElementById('page')!)).toBe(true);
    expect(rightClick(document.getElementById('box')!)).toBe(false);
    expect(rightClick(document.getElementById('t')!)).toBe(false);
    expect(allowsNativeContextMenu(document.getElementById('page'), 'some words')).toBe(true);
  });

  it('leaves alone a click the app already answered with its own menu', () => {
    off = installContextMenuGuard();
    document.body.innerHTML = '<button id="b">b</button>';
    const b = document.getElementById('b')!;
    let seen = 0;
    b.addEventListener('contextmenu', (e) => {
      seen += 1;
      e.preventDefault();
    });
    expect(rightClick(b)).toBe(true);
    expect(seen).toBe(1);
  });
});
