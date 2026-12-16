// @vitest-environment jsdom
// The Labs switch "Panacea computer": its row, its own key, and what "Add OS" offers with it off and on.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fakeSandboxTransport, osRecipe } from '../../../lib/potato-sandbox';
import { byLabel, click, hasText, mountRows, settle, type Mounted } from '../test-utils';
import { AddOsSheet, makeSandboxRows } from './SandboxRows';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let mounted: Mounted | undefined;
let root: Root | undefined;
let host: HTMLElement | undefined;
afterEach(async () => {
  await mounted?.unmount();
  mounted = undefined;
  await act(async () => root?.unmount());
  host?.remove();
  root = undefined;
  host = undefined;
});

async function sheet(props: { installed: string[]; panacea?: boolean }): Promise<HTMLElement> {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () => root!.render(<AddOsSheet installed={props.installed} panacea={props.panacea} onAdd={vi.fn()} onCancel={vi.fn()} />));
  return host;
}

describe('the Panacea computer Labs switch', () => {
  it('has its own row, off by default, and saves only potato_panacea_enabled when turned on', async () => {
    mounted = await mountRows(makeSandboxRows(fakeSandboxTransport()), { settings: { potato_sandbox_enabled: true } });
    await settle(6);
    const ids = [...mounted.host.querySelectorAll('[data-row]')].map((el) => el.getAttribute('data-row'));
    expect(ids).toContain('potato-panacea-labs');
    expect(hasText(mounted.host, 'Panacea computer')).toBe(true);
    const toggle = byLabel(mounted.host, 'Panacea computer');
    expect(toggle).toBeTruthy();
    await click(toggle!);
    await settle(4);
    expect(mounted.env.patches).toEqual([{ potato_panacea_enabled: true }]);
  });
});

describe('Add OS and Panacea', () => {
  it('does not offer Panacea while the switch is off', async () => {
    const el = await sheet({ installed: ['mint'] });
    expect(el.textContent).not.toContain('Panacea');
  });

  it('offers Panacea once the switch is on, and not again after it is installed', async () => {
    let el = await sheet({ installed: ['mint'], panacea: true });
    expect(el.textContent).toContain('Panacea');
    expect(el.textContent).toContain('Arch with the Panacea desktop');
    await act(async () => root?.unmount());
    host?.remove();
    el = await sheet({ installed: ['mint', 'panacea'], panacea: true });
    expect(el.textContent).not.toContain('Panacea');
  });

  it('knows the Panacea word', () => {
    expect(osRecipe('panacea')).toBe('panacea');
    expect(osRecipe('mint')).toBe('mint');
    expect(osRecipe('nothing')).toBeNull();
  });
});
