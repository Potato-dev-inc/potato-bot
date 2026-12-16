// @vitest-environment jsdom
// A window too narrow for list + thread + panel: the panel floats over the thread (it never squeezes it to a sliver),
// starts closed, and the bot list folds into its strip.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_LAYOUT } from '../../../lib/potato-layout';
import { PotatoLayout } from './PotatoLayout';
import { usePotatoLayout } from './usePotatoLayout';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let width = 1200;
let resize: () => void = () => {};
let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  vi.stubGlobal('ResizeObserver', class {
    constructor(private cb: () => void) {}
    observe() {
      resize = this.cb;
      this.cb();
    }
    unobserve() {}
    disconnect() {}
  });
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockImplementation(() => width);
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function Page({ duet = false }: { duet?: boolean }) {
  const layout = usePotatoLayout({ ...DEFAULT_LAYOUT, panelOpen: true });
  return <PotatoLayout duet={duet} layout={layout} list={<div id="list"><button className="ck-potato-conv" /></div>} thread={<div id="thread" />} panel={layout.panelOpen ? <div id="panel" /> : null} />;
}

describe('PotatoLayout in a narrow window', () => {
  it('docks the panel beside the thread when there is room', async () => {
    width = 1200;
    await act(async () => root.render(<Page />));
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-floating')).toBe(false);
    expect(host.querySelector('#panel')).not.toBeNull();
    expect(host.querySelector('.ck-potato-resize[aria-label="Resize the bot panel"], [aria-label="Resize the bot panel"]')).not.toBeNull();
  });

  it('closes the panel and folds the list when the window is too narrow', async () => {
    width = 600;
    await act(async () => root.render(<Page />));
    expect(host.querySelector('#panel')).toBeNull();
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-mini')).toBe(true);
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-floating')).toBe(true);
  });

  it('New look on a phone: the list starts folded, the menu opens it as a drawer over a scrim, picking a helper closes it', async () => {
    width = 390;
    function Phone() {
      const layout = usePotatoLayout({ ...DEFAULT_LAYOUT });
      return <PotatoLayout duet layout={layout} list={<div id="list"><button className="ck-potato-conv" /></div>} thread={<button id="menu" onClick={layout.toggleList} />} panel={null} />;
    }
    await act(async () => root.render(<Phone />));
    const page = host.querySelector('.ck-potato-page')!;
    expect(page.classList.contains('is-phone')).toBe(true);
    expect(page.classList.contains('is-mini')).toBe(true);
    expect(host.querySelector('.ck-potato-scrim')).toBeNull();
    await act(async () => host.querySelector<HTMLElement>('#menu')!.click());
    expect(page.classList.contains('is-mini')).toBe(false);
    expect(host.querySelector('.ck-potato-scrim')).not.toBeNull();
    await act(async () => host.querySelector<HTMLElement>('.ck-potato-conv')!.click());
    expect(page.classList.contains('is-mini')).toBe(true);
    expect(host.querySelector('.ck-potato-scrim')).toBeNull();
  });

  it('Escape closes the phone drawer and returns focus to the menu button; the open helper takes focus on open', async () => {
    width = 390;
    function Phone() {
      const layout = usePotatoLayout({ ...DEFAULT_LAYOUT });
      return (
        <PotatoLayout
          duet
          layout={layout}
          list={<div className="ck-potato-list"><button className="ck-potato-conv" /><button className="ck-potato-conv is-active" id="open" /></div>}
          thread={<button className="ck-potato-head-menu" onClick={layout.toggleList} />}
          panel={null}
        />
      );
    }
    await act(async () => root.render(<Phone />));
    await act(async () => host.querySelector<HTMLElement>('.ck-potato-head-menu')!.click());
    expect(document.activeElement?.id).toBe('open');
    await act(async () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })));
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-mini')).toBe(true);
    expect(document.activeElement).toBe(host.querySelector('.ck-potato-head-menu'));
  });

  it('a finger tap on a helper in the drawer selects it first, then closes the drawer', async () => {
    width = 390;
    const order: string[] = [];
    function Phone() {
      const layout = usePotatoLayout({ ...DEFAULT_LAYOUT });
      return <PotatoLayout duet layout={layout} list={<button className="ck-potato-conv" id="tile" onClick={() => order.push('open:' + (document.querySelector('.ck-potato-page')?.classList.contains('is-mini') ? 'closed' : 'drawer'))} />} thread={<button id="menu" onClick={layout.toggleList} />} panel={null} />;
    }
    await act(async () => root.render(<Phone />));
    await act(async () => host.querySelector<HTMLElement>('#menu')!.click());
    const tile = host.querySelector<HTMLElement>('#tile')!;
    const Pointer = (globalThis as { PointerEvent?: typeof MouseEvent }).PointerEvent ?? MouseEvent;
    await act(async () => {
      // What a touch tap sends, in order.
      for (const [type, Ctor] of [['pointerdown', Pointer], ['mousedown', MouseEvent], ['pointerup', Pointer], ['mouseup', MouseEvent], ['click', MouseEvent]] as const) {
        tile.dispatchEvent(new Ctor(type, { bubbles: true, cancelable: true }));
      }
    });
    expect(order).toEqual(['open:drawer']);
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-mini')).toBe(true);
  });

  it('narrowing to a phone with the list open folds it instead of popping the drawer', async () => {
    width = 650;
    function Open() {
      const layout = usePotatoLayout({ ...DEFAULT_LAYOUT });
      return <PotatoLayout duet layout={layout} list={<div id="list" />} thread={<button id="menu" onClick={layout.toggleList} />} panel={null} />;
    }
    await act(async () => root.render(<Open />));
    await act(async () => host.querySelector<HTMLElement>('#menu')!.click());
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-mini')).toBe(false);
    width = 390;
    await act(async () => resize());
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-phone')).toBe(true);
    expect(host.querySelector('.ck-potato-page')?.classList.contains('is-mini')).toBe(true);
    expect(host.querySelector('.ck-potato-scrim')).toBeNull();
  });
});
