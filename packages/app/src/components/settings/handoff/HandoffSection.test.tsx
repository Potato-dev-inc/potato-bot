// @vitest-environment jsdom
// Settings > Connect another AI: the states, the setup text that shows once, the switch and the Remove confirm.
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fakeHandoffTransport, type FakeHandoff, type HandoffConnection } from '../../../lib/potato-handoff';
import { makeSandboxRows } from '../sandbox/SandboxRows';
import { visibleSections } from '../model';
import { buttonByText, byLabel, click, hasText, mountRows, settle, typeInto, type Mounted } from '../test-utils';
import { HandoffSection } from './HandoffSection';

let m: Mounted;
afterEach(async () => {
  await m?.unmount();
});

const conn = (over: Partial<HandoffConnection> = {}): HandoffConnection => ({ id: 'c1', name: 'Claude Code', enabled: true, createdAt: 1, jobsToday: 2, ...over });

async function mountSection(fake: FakeHandoff) {
  m = await mountRows([{ id: 'x', label: 'x', hint: '', keywords: '', group: 'g', render: () => <HandoffSection transport={fake} /> }]);
  await settle(3);
}

describe('Connect another AI', () => {
  it('shows Loading, then the empty line', async () => {
    const fake = fakeHandoffTransport();
    let release: () => void = () => {};
    fake.list = () => new Promise((r) => (release = () => r([])));
    await mountSection(fake);
    expect(hasText(m.host, 'Loading…')).toBe(true);
    release();
    await settle(3);
    expect(hasText(m.host, 'No AI apps are connected yet.')).toBe(true);
  });

  it('shows the list with jobs today and last used', async () => {
    await mountSection(fakeHandoffTransport({ connections: [conn({ lastUsedAt: Date.now() }), conn({ id: 'c2', name: 'Codex', jobsToday: 0, enabled: false })] }));
    expect(hasText(m.host, 'Claude Code')).toBe(true);
    expect(hasText(m.host, '2 jobs today')).toBe(true);
    expect(hasText(m.host, 'Last used')).toBe(true);
    expect(hasText(m.host, 'Not used yet')).toBe(true);
    expect(byLabel(m.host, 'Allow Codex')?.getAttribute('aria-checked')).toBe('false');
  });

  it('shows an error with Try again that loads again', async () => {
    const fake = fakeHandoffTransport({ connections: [conn()] });
    fake.failNext('list', 'STORE: The store is damaged.');
    await mountSection(fake);
    expect(m.host.querySelector('[role="alert"]')?.textContent).toBe('The store is damaged.');
    await click(buttonByText(m.host, 'Try again'));
    await settle(3);
    expect(hasText(m.host, 'Claude Code')).toBe(true);
  });

  it('flips the switch through the app', async () => {
    const fake = fakeHandoffTransport({ connections: [conn()] });
    await mountSection(fake);
    await click(byLabel(m.host, 'Allow Claude Code'));
    await settle(3);
    expect(fake.connections[0]!.enabled).toBe(false);
    expect(byLabel(m.host, 'Allow Claude Code')?.getAttribute('aria-checked')).toBe('false');
  });

  it('asks before removing, and Cancel keeps it', async () => {
    const fake = fakeHandoffTransport({ connections: [conn()] });
    await mountSection(fake);
    await click(byLabel(m.host, 'Remove Claude Code'));
    expect(hasText(m.host, 'Remove this connection? Jobs that are open stop.')).toBe(true);
    expect(fake.connections).toHaveLength(1);
    await click(buttonByText(m.host, 'Cancel'));
    expect(hasText(m.host, 'Jobs that are open stop.')).toBe(false);
    await click(byLabel(m.host, 'Remove Claude Code'));
    await click(buttonByText(m.host, 'Remove'));
    await settle(3);
    expect(fake.connections).toHaveLength(0);
    expect(hasText(m.host, 'No AI apps are connected yet.')).toBe(true);
  });

  it('shows the setup text once, read-only, and forgets it on Done', async () => {
    const fake = fakeHandoffTransport({ config: '{"secret":"ph_abc"}' });
    const setItem = vi.spyOn(Storage.prototype, 'setItem');
    const log = vi.spyOn(console, 'log');
    await mountSection(fake);
    await typeInto(m.host.querySelector('#hf-new-name') as HTMLInputElement, '  Claude Code ');
    await click(buttonByText(m.host, 'Add a connection'));
    await settle(3);
    expect(fake.connected).toEqual(['Claude Code']);
    const box = m.host.querySelector('textarea') as HTMLTextAreaElement;
    expect(box.readOnly).toBe(true);
    expect(box.value).toBe('{"secret":"ph_abc"}');
    expect(hasText(m.host, 'Shown only once. Anyone with this text can send you jobs. Works only with AI apps on this computer.')).toBe(true);
    expect(buttonByText(m.host, 'Copy')).toBeDefined();
    // the new connection is in the list already
    expect(hasText(m.host, 'Claude Code')).toBe(true);
    await click(buttonByText(m.host, 'Done'));
    expect(m.host.querySelector('textarea')).toBeNull();
    expect(m.host.textContent).not.toContain('ph_abc');
    expect(setItem).not.toHaveBeenCalled();
    expect(log).not.toHaveBeenCalled();
    setItem.mockRestore();
    log.mockRestore();
  });

  it('shows the sentence of a failed add and does not show a setup', async () => {
    const fake = fakeHandoffTransport();
    await mountSection(fake);
    fake.failNext('connect', 'LIMIT: You can have up to 20 connections.');
    await typeInto(m.host.querySelector('#hf-new-name') as HTMLInputElement, 'Codex');
    await click(buttonByText(m.host, 'Add a connection'));
    await settle(3);
    expect(m.host.querySelector('[role="alert"]')?.textContent).toBe('You can have up to 20 connections.');
    expect(m.host.querySelector('textarea')).toBeNull();
  });

  it('keeps Add off until there is a name', async () => {
    await mountSection(fakeHandoffTransport());
    expect(buttonByText(m.host, 'Add a connection')?.disabled).toBe(true);
  });

  it('has its row only while the Job handoff switch is on', () => {
    const sections = [{ id: 'potato', title: 'p', blurb: '', rows: makeSandboxRows() }] as unknown as Parameters<typeof visibleSections>[0];
    const ids = (flag: boolean) => visibleSections(sections, { potato_bot_enabled: true, potato_handoff_enabled: flag })[0]!.rows.map((r) => r.id);
    expect(ids(true)).toContain('potato-handoff');
    expect(ids(false)).not.toContain('potato-handoff');
  });
});
