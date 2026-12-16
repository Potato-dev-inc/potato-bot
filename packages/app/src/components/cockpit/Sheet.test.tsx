// @vitest-environment jsdom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { describe, expect, it, vi } from 'vitest';
import { useSheetKeys } from './Sheet';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function Box({ onClose }: { onClose: () => void }) {
  const ref = useSheetKeys(onClose);
  return <div ref={ref}><button type="button">a</button></div>;
}

describe('useSheetKeys', () => {
  it('leaves Escape and Tab alone while its page is hidden, and takes them again when it shows', async () => {
    const host = document.createElement('div');
    host.hidden = true;
    document.body.appendChild(host);
    const onClose = vi.fn();
    const root = createRoot(host);
    await act(async () => root.render(<Box onClose={onClose} />));
    const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    window.dispatchEvent(esc);
    const tab = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    window.dispatchEvent(tab);
    expect(onClose).not.toHaveBeenCalled();
    expect(tab.defaultPrevented).toBe(false);
    host.hidden = false;
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    expect(onClose).toHaveBeenCalledTimes(1);
    await act(async () => root.unmount());
    host.remove();
  });

  it('moves focus into the sheet when it opens and gives it back to the opener when it closes', async () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const opener = document.createElement('button');
    host.appendChild(opener);
    opener.focus();
    const mount = document.createElement('div');
    host.appendChild(mount);
    const root = createRoot(mount);
    await act(async () => root.render(<Box onClose={() => {}} />));
    expect(document.activeElement?.textContent).toBe('a');
    await act(async () => root.unmount());
    expect(document.activeElement).toBe(opener);
    host.remove();
  });

  it('gives focus back to the opener even when a field inside took focus first', async () => {
    const host = document.createElement('div');
    document.body.appendChild(host);
    const opener = document.createElement('button');
    host.appendChild(opener);
    opener.focus();
    function Field() {
      const ref = useSheetKeys(() => {});
      return <div ref={ref}><input aria-label="name" ref={(el) => el?.focus()} /></div>;
    }
    const mount = document.createElement('div');
    host.appendChild(mount);
    const root = createRoot(mount);
    await act(async () => root.render(<Field />));
    expect(document.activeElement?.getAttribute('aria-label')).toBe('name');
    await act(async () => root.unmount());
    expect(document.activeElement).toBe(opener);
    host.remove();
  });
});
