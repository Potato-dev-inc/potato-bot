// @vitest-environment jsdom
// Settings > Vault: the list with its tabs and counts, search, New item, edit, delete behind a confirm, a shown secret that hides
// itself after 30 seconds, secret boxes that are emptied on Save, and "Used by" with Remove access. Fake data only.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeVaultTransport, SECRET_SHOWN_MS, type FakeVaultTransport, type VaultItem } from '../../../lib/vault';
import { subLine, VaultPage } from './VaultPage';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  vi.useRealTimers();
  act(() => root.unmount());
  host.remove();
});

const PASSWORD = 'fake-pw-Zq81x';
const CARD_NUMBER = '4242424242424242';
const base = { autoSignIn: false, secrets: [] as string[], createdMs: 1, updatedMs: 1 };
const ITEMS: VaultItem[] = [
  { ...base, id: 'v1', kind: 'login', title: 'GitHub', site: 'https://github.com', username: 'pat@example.com', secrets: ['password'] },
  { ...base, id: 'v2', kind: 'login', title: 'Shop', site: 'https://shop.example.com', username: 'pat', secrets: ['password'] },
  { ...base, id: 'v3', kind: 'card', title: 'Test card', brand: 'Visa', last4: '4242', exp: '03/30', secrets: ['number', 'cvc'] },
  { ...base, id: 'v4', kind: 'identity', title: 'Home', fullName: 'Pat Example', email: 'pat@example.com' },
  { ...base, id: 'v5', kind: 'note', title: 'Safe', secrets: ['note'] },
];
const SECRETS = { 'v1:password': PASSWORD, 'v3:number': CARD_NUMBER };

const flush = () => act(async () => { await new Promise((resolve) => setImmediate(resolve)); });
const text = () => host.textContent ?? '';
const byText = (label: string) => [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent?.trim().startsWith(label));
const rows = () => [...host.querySelectorAll<HTMLElement>('.vt-row')];

async function show(transport: FakeVaultTransport, confirm?: () => Promise<boolean>) {
  await act(async () => root.render(<VaultPage transport={transport} confirm={confirm} />));
  await flush();
}

function typeInto(el: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(el, value);
  el.dispatchEvent(new Event('input', { bubbles: true }));
}
const box = (label: string) => host.querySelector<HTMLInputElement | HTMLTextAreaElement>(`[aria-label="${label}"]`)!;

describe('Vault page', () => {
  it('lists the items with counts per tab, a sub line that never holds a secret, and filters by tab', async () => {
    await show(fakeVaultTransport({ items: ITEMS, secrets: SECRETS }));
    expect(text()).toContain('All 5');
    expect(text()).toContain('Logins 2');
    expect(text()).toContain('Payments 1');
    expect(rows().map((r) => r.querySelector('.vt-title')?.textContent)).toEqual(['GitHub', 'Home', 'Safe', 'Shop', 'Test card']);
    expect(text()).toContain('pat@example.com');
    expect(text()).toContain('•••• 4242 · 03/30');
    expect(text()).not.toContain(PASSWORD);
    expect(text()).not.toContain(CARD_NUMBER);
    await act(async () => byText('Payments')!.click());
    expect(rows()).toHaveLength(1);
    await act(async () => byText('More')!.click());
    await act(async () => byText('Identities')!.click());
    expect(rows().map((r) => r.querySelector('.vt-title')?.textContent)).toEqual(['Home']);
    await act(async () => byText('Identities')!.click());
    await act(async () => byText('Notes')!.click());
    expect(rows().map((r) => r.querySelector('.vt-title')?.textContent)).toEqual(['Safe']);
  });

  it('a letter tile for a login and an icon for the rest', async () => {
    await show(fakeVaultTransport({ items: ITEMS }));
    const tiles = [...host.querySelectorAll('.vt-tile')];
    expect(tiles.filter((t) => t.classList.contains('is-letter')).map((t) => t.textContent)).toEqual(['G', 'S']);
    expect(host.querySelectorAll('.vt-tile svg').length).toBe(3);
    expect(subLine(ITEMS[2]!)).toBe('•••• 4242 · 03/30');
  });

  it('searches by title, site and user name', async () => {
    await show(fakeVaultTransport({ items: ITEMS }));
    const search = host.querySelector<HTMLInputElement>('input[type="search"]')!;
    await act(async () => typeInto(search, 'shop'));
    expect(rows()).toHaveLength(1);
    await act(async () => typeInto(search, 'nothing here'));
    expect(text()).toContain('Nothing in the Vault matches that.');
  });

  it('shows the empty state and refuses New item when there is no secure store', async () => {
    await show(fakeVaultTransport({ secure: false }));
    expect(text()).toContain('Nothing saved yet');
    expect(text()).toContain('Secure storage is not available');
    expect(byText('New item')!.disabled).toBe(true);
  });

  it('New item > Login saves through the app, the password box is emptied, and no secret stays in the page', async () => {
    const transport = fakeVaultTransport({ items: [] });
    await show(transport);
    await act(async () => byText('New item')!.click());
    await act(async () => [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent?.includes('Login'))!.click());
    await act(async () => typeInto(box('Name') as HTMLInputElement, 'Example'));
    await act(async () => typeInto(box('Website') as HTMLInputElement, 'example.com'));
    await act(async () => typeInto(box('User name or email') as HTMLInputElement, 'pat@example.com'));
    const pw = box('Password') as HTMLInputElement;
    expect(pw.type).toBe('password');
    await act(async () => typeInto(pw, PASSWORD));
    await act(async () => byText('Save')!.click());
    await flush();
    expect(pw.value).toBe('');
    const save = transport.calls.find((c) => c.method === 'save')!;
    expect(JSON.stringify(save.args)).not.toContain(PASSWORD); // the fake's call log hides it, as the real log never has it
    expect(transport.items).toHaveLength(1);
    expect(host.innerHTML).not.toContain(PASSWORD);
    expect(rows()).toHaveLength(1);
    expect(rows()[0]!.querySelector('.vt-title')!.textContent).toBe('Example');
  });

  it('New item > Card takes a number, an expiry and a code, and the list shows only the last four', async () => {
    const transport = fakeVaultTransport({ items: [] });
    await show(transport);
    await act(async () => byText('New item')!.click());
    await act(async () => [...host.querySelectorAll<HTMLButtonElement>('[role="menuitem"]')].find((b) => b.textContent?.includes('Card'))!.click());
    await act(async () => typeInto(box('Name') as HTMLInputElement, 'Test card'));
    await act(async () => typeInto(box('Card number') as HTMLInputElement, '4242 4242 4242 4242'));
    await act(async () => typeInto(box('Expiry') as HTMLInputElement, '03/30'));
    await act(async () => typeInto(box('Security code') as HTMLInputElement, '737'));
    expect((box('Security code') as HTMLInputElement).type).toBe('password');
    await act(async () => byText('Save')!.click());
    await flush();
    expect(text()).toContain('•••• 4242');
    expect(host.innerHTML).not.toContain('4242 4242 4242 4242');
    expect(host.innerHTML).not.toContain('737');
  });

  it('Show reveals a saved secret by a click, hides it after 30 seconds, and Copy never puts it on the page', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    const transport = fakeVaultTransport({ items: ITEMS, secrets: SECRETS });
    await show(transport);
    await act(async () => rows().find((r) => r.textContent?.includes('GitHub'))!.click());
    expect(host.innerHTML).not.toContain(PASSWORD);
    await act(async () => byText('Show')!.click());
    await act(async () => { await Promise.resolve(); });
    expect(host.querySelector('.vt-shown code')?.textContent).toBe(PASSWORD);
    await act(async () => { vi.advanceTimersByTime(SECRET_SHOWN_MS - 1); });
    expect(host.querySelector('.vt-shown')).not.toBeNull();
    await act(async () => { vi.advanceTimersByTime(2); });
    expect(host.querySelector('.vt-shown')).toBeNull();
    expect(host.innerHTML).not.toContain(PASSWORD);
    await act(async () => byText('Copy')!.click());
    expect(transport.calls.some((c) => c.method === 'copy' && c.args[1] === 'password')).toBe(true);
    expect(host.innerHTML).not.toContain(PASSWORD);
  });

  it('Delete asks first, and removes the item only after a yes', async () => {
    const transport = fakeVaultTransport({ items: ITEMS, secrets: SECRETS });
    const confirm = vi.fn().mockResolvedValueOnce(false).mockResolvedValueOnce(true);
    await show(transport, confirm);
    await act(async () => rows().find((r) => r.textContent?.includes('Shop'))!.click());
    await act(async () => byText('Delete')!.click());
    await flush();
    expect(confirm).toHaveBeenCalledTimes(1);
    expect(transport.items).toHaveLength(5);
    await act(async () => byText('Delete')!.click());
    await flush();
    expect(transport.items.map((i) => i.id)).not.toContain('v2');
    expect(rows().map((r) => r.querySelector('.vt-title')?.textContent)).not.toContain('Shop');
  });

  it('an item page lists which bots used it and lets the person remove a bot\'s access', async () => {
    const transport = fakeVaultTransport({
      items: ITEMS,
      bots: { nimbus: 'Nimbus' },
      uses: [{ bot: 'nimbus', item: 'v4', what: 'identity', at: Date.UTC(2026, 11, 8, 10, 0) }],
      approvals: [{ bot: 'nimbus', item: 'v4', at: 1 }],
    });
    await show(transport);
    await act(async () => rows().find((r) => r.textContent?.includes('Home'))!.click());
    expect(text()).toContain('Used by');
    expect(text()).toContain('Nimbus');
    expect(text()).toContain('Nimbus may use this');
    await act(async () => host.querySelector<HTMLButtonElement>('[aria-label="Remove access for Nimbus"]')!.click());
    await flush();
    expect(transport.calls.some((c) => c.method === 'revoke' && c.args[0] === 'nimbus' && c.args[1] === 'v4')).toBe(true);
  });

  it('keeps no secret in React state: the secret boxes are uncontrolled and the source never stores one', async () => {
    const { readFileSync } = await import('node:fs');
    const { resolve } = await import('node:path');
    const source = readFileSync(resolve(process.cwd(), 'src/components/settings/vault/VaultPage.tsx'), 'utf8');
    expect(source).not.toMatch(/localStorage|sessionStorage|console\./);
    expect(source).not.toMatch(/value=\{(shown|secret|password|number|cvc)/);
  });
});

describe('the two hard switches (off until the safer bot computer)', () => {
  it('the sign-in-without-asking switch is shown disabled with the reason, and a card page says paying is coming soon', async () => {
    await show(fakeVaultTransport({ items: ITEMS, secrets: SECRETS }));
    await act(async () => rows().find((r) => r.textContent?.includes('GitHub'))!.click());
    const check = host.querySelector<HTMLInputElement>('.vt-check input[type="checkbox"]')!;
    expect(check.disabled).toBe(true);
    expect(check.checked).toBe(false);
    expect(text()).toContain('Coming soon: needs the safer bot computer');
    await act(async () => byText('Back')!.click());
    await act(async () => rows().find((r) => r.textContent?.includes('Test card'))!.click());
    expect(text()).toContain('Paying with saved cards is coming soon.');
    expect(text()).not.toContain('Every time.');
    // a card can still be saved, edited and deleted
    expect(byText('Save')).toBeTruthy();
    expect(byText('Delete')).toBeTruthy();
  });

  it('with the switches on (tests only) the switch works and the card note is the old one', async () => {
    await show(fakeVaultTransport({ items: ITEMS, secrets: SECRETS, payments: true, autoSignin: true }));
    await act(async () => rows().find((r) => r.textContent?.includes('GitHub'))!.click());
    expect(host.querySelector<HTMLInputElement>('.vt-check input[type="checkbox"]')!.disabled).toBe(false);
    await act(async () => byText('Back')!.click());
    await act(async () => rows().find((r) => r.textContent?.includes('Test card'))!.click());
    expect(text()).toContain('Every time.');
  });
});
