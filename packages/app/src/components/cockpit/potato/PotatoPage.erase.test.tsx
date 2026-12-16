// @vitest-environment jsdom
// Screen-level test: "Delete helper…" in a bot's row menu (active and archived) asks first ("Delete <name> forever?"), and
// Delete removes the bot for good through the transport; Cancel removes nothing.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { fakeCompanionTransport } from '../../../lib/companion';
import { fakePotatoTransport, type PotatoState } from '../../../lib/potato';
import { usePotatoState } from '../../../hooks/usePotato';
import { PotatoPage } from './PotatoPage';
import { bot } from './test-helpers';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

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

const transport = () => fakePotatoTransport({ bots: [bot({ id: 'fish', name: 'Fish' }), bot({ id: 'bee', name: 'Bee', archived: true })], messages: { fish: [], bee: [] } });

function Harness({ t, notes }: { t: ReturnType<typeof transport>; notes: string[] }) {
  const potato = usePotatoState(t);
  if (!potato.state) return null;
  return (
    <PotatoPage
      state={potato.state as PotatoState}
      version={potato.version}
      transport={t}
      companionTransport={fakeCompanionTransport({ companions: [] })}
      companions={[]}
      openBotId={null}
      onOpenBot={() => {}}
      onChanged={() => potato.refresh()}
      onCompanionsChanged={() => {}}
      onNotify={(text) => notes.push(text)}
      onOpenSettings={() => {}}
    />
  );
}

const rightClick = (el: Element) => act(async () => void el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 20, clientY: 20 })));
const click = (el: Element | undefined) => act(async () => void (el as HTMLElement).click());
const byText = (scope: ParentNode, text: string) => [...scope.querySelectorAll('button, [role="menuitem"]')].find((b) => b.textContent?.trim() === text);
const rowOf = (name: string) => [...host.querySelectorAll('.ck-potato-conv')].find((b) => b.querySelector('.ck-row-title')?.textContent === name || b.textContent?.includes(name));

describe('Delete helper…', () => {
  it('asks first, Cancel keeps the bot, Delete removes an archived bot for good', async () => {
    const t = transport();
    const notes: string[] = [];
    await act(async () => root.render(<Harness t={t} notes={notes} />));
    await act(async () => {});
    await click(host.querySelector('button.ck-potato-archived-toggle')!);
    await rightClick(rowOf('Bee')!);
    expect([...host.querySelectorAll('[role="menuitem"]')].map((n) => n.textContent)).toEqual(['Restore', 'Delete helper…']);
    await click(byText(host, 'Delete helper…'));
    const dialog = () => document.querySelector('[role="alertdialog"]') as HTMLElement;
    expect(dialog().textContent).toContain('Delete Bee forever?');
    expect(dialog().textContent).toContain("Its chats, memory, routines, skills and files are removed. This can't be undone.");
    await click(byText(dialog(), 'Cancel'));
    expect(document.querySelector('[role="alertdialog"]')).toBeNull();
    expect(t.calls.some((c) => c.method === 'eraseBot')).toBe(false);
    await rightClick(rowOf('Bee')!);
    await click(byText(host, 'Delete helper…'));
    await click(byText(dialog(), 'Delete'));
    await act(async () => {});
    expect(t.calls.filter((c) => c.method === 'eraseBot').map((c) => c.args)).toEqual([['bee']]);
    expect(notes).toContain('Bee was deleted.');
    expect(host.querySelector('button.ck-potato-archived-toggle')).toBeNull();
  });
});
