// @vitest-environment jsdom
// Settings > Vault must not be blank (settings.css hides a row with no `.st-rowwrap > .st-row` or `> section` child, and a group of
// such rows; jsdom does not run CSS, so the two rules are checked here by their own selectors), and it has a menu entry with an icon.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { mountRows, settle, type Mounted } from './test-utils';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
Object.defineProperty(window, '__TAURI_INTERNALS__', { value: {}, configurable: true });

import { BASE_SECTIONS } from './catalog';
import { vaultRows } from './sections/VaultSection';

let m: Mounted | null = null;
afterEach(async () => {
  await m?.unmount();
  m = null;
});

describe('Settings > Vault', () => {
  it('is a section with an icon, and draws (never a blank page) while loading and once loaded', async () => {
    const section = BASE_SECTIONS.find((s) => s.id === 'vault');
    expect(section?.icon).toBe('vault');
    invoke.mockResolvedValue({ items: [], approvals: [], uses: [], bots: {}, secure: true, label: 'Test store' });
    m = await mountRows(vaultRows);
    await settle();
    const wrap = m.host.querySelector('.st-rowwrap')!;
    expect([...wrap.children].some((c) => c.matches('.st-row, section'))).toBe(true);
    expect(m.host.textContent).toContain('Nothing saved yet');
    expect(invoke).toHaveBeenCalledWith('vault_list');
  });

  it('shows a sentence when the list cannot be read', async () => {
    invoke.mockRejectedValue(new Error('POTATO_NOT_READY: Potato Bot is not ready yet. Try again in a moment.'));
    m = await mountRows(vaultRows);
    await settle();
    expect(m.host.textContent).toContain('not ready yet');
    expect([...m.host.querySelector('.st-rowwrap')!.children].some((c) => c.matches('.st-row, section'))).toBe(true);
  });
});
