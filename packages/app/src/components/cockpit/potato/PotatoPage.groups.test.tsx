// @vitest-environment jsdom
// Screen-level test (plan 12, G9): the page with the group switch on shows Groups, makes a group with the New group
// sheet, opens it, sends a message and sees two bots answer by name (G10). Without the switch the page has no Groups at all.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { fakeCompanionTransport } from '../../../lib/companion';
import { fakePotatoTransport, type PotatoState } from '../../../lib/potato';
import { fakeRoomsTransport, ROOM_COPY, type FakeRooms } from '../../../lib/potato-rooms';
import { fakeTrashTransport, type Notify, type TrashTransport } from '../../../lib/potato-trash';
import { usePotatoState } from '../../../hooks/usePotato';
import { PotatoPage } from './PotatoPage';
import { bot, typeInto } from './test-helpers';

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
  chatOnly = null;
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

/** Set by a test: Potato's brain is an agent on this PC. */
let chatOnly: string | null = null;
const transport = () =>
  fakePotatoTransport({
    bots: [bot({ id: 'fish', name: 'Fish' }), bot({ id: 'potato', name: 'Potato', pcAgent: chatOnly })],
    messages: { fish: [], potato: [] },
  });

function Harness({ groupsOn, roomsTransport, potatoTransport, trashTransport, onNotify = () => {} }: { groupsOn: boolean; roomsTransport: FakeRooms; potatoTransport: ReturnType<typeof transport>; trashTransport?: TrashTransport; onNotify?: Notify }) {
  const potato = usePotatoState(potatoTransport);
  if (!potato.state) return null;
  return (
    <PotatoPage
      state={potato.state as PotatoState}
      version={potato.version}
      transport={potatoTransport}
      companionTransport={fakeCompanionTransport({ companions: [] })}
      companions={[]}
      openBotId={null}
      onOpenBot={() => {}}
      onChanged={() => potato.refresh()}
      onCompanionsChanged={() => {}}
      onNotify={onNotify}
      onOpenSettings={() => {}}
      groupsOn={groupsOn}
      roomsTransport={roomsTransport}
      trashTransport={trashTransport}
    />
  );
}

async function mount(groupsOn: boolean, rooms: FakeRooms = fakeRoomsTransport(), trash?: TrashTransport, notify: Notify = () => {}) {
  const potatoTransport = transport();
  await act(async () => root.render(<Harness groupsOn={groupsOn} roomsTransport={rooms} potatoTransport={potatoTransport} trashTransport={trash} onNotify={notify} />));
  await act(async () => {});
  return rooms;
}

function buttonNamed(label: string): HTMLButtonElement | undefined {
  return Array.from(host.querySelectorAll('button')).find((b) => b.textContent?.trim() === label) as HTMLButtonElement | undefined;
}

function setInput(el: HTMLInputElement, value: string) {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
  setter?.call(el, value);
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

// The group chat and its sheet load lazily, so wait until the screen shows the piece the test needs.
async function until(check: () => boolean) {
  for (let i = 0; i < 200 && !check(); i++) await act(async () => new Promise((r) => setTimeout(r, 5)));
}

describe('PotatoPage with bot groups', () => {
  it('shows no Groups block while the switch is off', async () => {
    await mount(false);
    expect(host.textContent).toContain('Fish');
    expect(host.textContent).not.toContain('Teams');
    expect(buttonNamed('New team')).toBeUndefined();
  });

  it('shows Groups, makes a group, and opens it', async () => {
    const rooms = await mount(true);
    expect(host.textContent).toContain('Teams');

    await act(async () => buttonNamed('New team')?.click());
    await until(() => host.querySelector('[role="dialog"]') !== null);
    const dialog =host.querySelector('[role="dialog"]') as HTMLElement | null;
    expect(dialog).not.toBeNull();

    await act(async () => setInput(host.querySelector('[role="dialog"] input[type="text"]') as HTMLInputElement, 'Weekend'));
    const boxes = host.querySelectorAll<HTMLInputElement>('[role="dialog"] input[type="checkbox"]');
    await act(async () => boxes[0].click());
    await act(async () => boxes[1].click());
    await act(async () => buttonNamed('Make team')?.click());
    await until(() => host.querySelector('[aria-label="Group chat Weekend"]') !== null);

    expect(rooms.rooms.map((r) => r.name)).toEqual(['Weekend']);
    expect(host.querySelector('[role="dialog"]')).toBeNull();
    const thread = host.querySelector('[aria-label="Group chat Weekend"]');
    expect(thread?.textContent).toContain('Weekend');
    expect(thread?.textContent).toContain('2 helpers');
    expect(host.querySelector('textarea')?.getAttribute('placeholder')).toBe('Message the team, or @ one helper');
    expect(host.querySelector('[data-room-id]')?.getAttribute('aria-pressed')).toBe('true');
  });

  it('opens a group, sends a message and shows both bots answering with their names', async () => {
    const rooms = fakeRoomsTransport({ names: { fish: 'Fish', potato: 'Potato' }, everyone: true });
    await rooms.create('Weekend', ['fish', 'potato']);
    await mount(true, rooms);
    await act(async () => (host.querySelector('[data-room-id]') as HTMLButtonElement).click());
    await until(() => host.textContent?.includes('Say hi.') ?? false);
    expect(host.textContent).toContain('Say hi. Call a helper with @ and its name, for example @Fish.');

    typeInto(host.querySelector('textarea') as HTMLTextAreaElement, '@everyone hi');
    await act(async () => (host.querySelector('button.ck-potato-send') as HTMLButtonElement).click());
    for (let i = 0; i < 4; i++) await act(async () => {});

    expect(rooms.sent).toEqual(['@everyone hi']);
    const rowText = Array.from(host.querySelectorAll('ol.ck-potato-rows > li')).map((li) => li.textContent ?? '');
    expect(rowText.some((t) => t.includes('@everyone hi'))).toBe(true);
    const fish = rowText.find((t) => t.includes('Got it.'));
    const potato = rowText.find((t) => t.includes('Me too.'));
    expect(fish).toContain('Fish');
    expect(potato).toContain('Potato');
    expect(Array.from(host.querySelectorAll('.ck-potato-roomline-from')).map((n) => n.textContent)).toEqual(['Fish', 'Potato']);
    // the person's own line shows no name
    expect(rowText.find((t) => t.includes('@everyone hi'))).not.toContain('You');
  });

  it('opens the group panel from the head: its members, and a click on one opens that bot', async () => {
    const rooms = fakeRoomsTransport({ names: { fish: 'Fish', potato: 'Potato' } });
    await rooms.create('Weekend', ['fish', 'potato']);
    await mount(true, rooms);
    await act(async () => (host.querySelector('[data-room-id]') as HTMLButtonElement).click());
    await until(() => host.querySelector('button[aria-label="Show the team panel"]') !== null);
    await act(async () => (host.querySelector('button[aria-label="Show the team panel"]') as HTMLButtonElement).click());
    await until(() => host.querySelector('.ck-potato-roompanel') !== null);
    const panel = host.querySelector('.ck-potato-roompanel') as HTMLElement;
    expect(panel.textContent).toContain('Weekend');
    await act(async () => (Array.from(panel.querySelectorAll('[role="tab"]')).find((t) => t.textContent === 'Members') as HTMLButtonElement).click());
    const members = Array.from(panel.querySelectorAll<HTMLButtonElement>('.ck-potato-roompanel-member'));
    expect(members.map((m) => m.textContent)).toEqual(['Fish', 'Potato']);
    await act(async () => members[1].click());
    expect(host.querySelector('[aria-label="Group chat Weekend"]')).toBeNull();
    // The bot's own panel loads on demand and takes the group panel's place.
    await until(() => host.querySelector('.ck-potato-roompanel') === null);
    expect(host.querySelector('.ck-potato-roompanel')).toBeNull();
  });

  it('Change bots says why a chat-only helper cannot join, and Change model leads to it', async () => {
    chatOnly = 'Antigravity';
    const rooms = fakeRoomsTransport({ names: { fish: 'Fish', potato: 'Potato' } });
    await rooms.create('Weekend', ['fish', 'potato']);
    await mount(true, rooms);
    await act(async () => (host.querySelector('[data-room-id]') as HTMLButtonElement).click());
    await until(() => host.querySelector('.ck-potato-roommenu') !== null);
    await act(async () => (host.querySelector('.ck-potato-roommenu') as HTMLButtonElement).click());
    await act(async () => buttonNamed(ROOM_COPY.menuBots)!.click());
    await until(() => document.body.textContent!.includes('cannot run routines or join teams'));
    const change = [...document.querySelectorAll('button')].find((b) => b.textContent === 'Change model')!;
    await act(async () => change.click());
    expect(host.querySelector('[aria-label="Group chat Weekend"]')).toBeNull();
  });

  it('deleting a group offers Undo, and Undo brings it back from Recently deleted', async () => {
    const rooms = fakeRoomsTransport({ names: { fish: 'Fish', potato: 'Potato' } });
    const made = await rooms.create('Weekend', ['fish', 'potato']);
    const trash = fakeTrashTransport([{ id: 'room-1', kind: 'room', bot: made.id, title: 'Weekend', deletedAt: 1 }]);
    const notes: Array<{ text: string; action?: { label: string; run: () => void } }> = [];
    await mount(true, rooms, trash, (text, action) => notes.push({ text, action }));
    await act(async () => (host.querySelector('[data-room-id]') as HTMLButtonElement).click());
    await act(async () => {});
    await act(async () => (host.querySelector('[aria-label="Team menu"]') as HTMLButtonElement).click());
    await act(async () => (Array.from(host.querySelectorAll('[role="menuitem"]')).find((n) => n.textContent === 'Remove team') as HTMLElement).click());
    await act(async () => buttonNamed('Remove team')?.click());
    for (let i = 0; i < 3; i++) await act(async () => {});
    expect(rooms.rooms).toHaveLength(0);
    expect(notes.at(-1)?.text).toBe('Weekend is in Recently deleted for 7 days.');
    await act(async () => notes.at(-1)!.action!.run());
    expect(trash.calls.map((c) => c.method)).toEqual(['list', 'restore']);
    expect(trash.calls[1]!.args).toEqual(['room-1']);
  });

  it('right-clicking a group opens the app menu (not the browser one), and Remove team asks the same confirm', async () => {
    const rooms = fakeRoomsTransport({ names: { fish: 'Fish', potato: 'Potato' } });
    await rooms.create('Weekend', ['fish', 'potato']);
    await mount(true, rooms);
    const row = host.querySelector('[data-room-id]') as HTMLButtonElement;
    const event = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 40, clientY: 60 });
    await act(async () => void row.dispatchEvent(event));
    expect(event.defaultPrevented).toBe(true);
    const items = Array.from(host.querySelectorAll('[role="menu"] [role="menuitem"]')).map((n) => n.textContent);
    expect(items).toEqual(['Open', 'Rename team', 'Remove team', 'Delete team…']);
    await act(async () => (Array.from(host.querySelectorAll('[role="menuitem"]')).find((n) => n.textContent === 'Remove team') as HTMLElement).click());
    await until(() => host.querySelector('[role="dialog"]') !== null);
    expect(host.querySelector('[aria-label="Group chat Weekend"]')).not.toBeNull();
    expect(host.querySelector('[role="dialog"]')?.textContent).toContain('Remove team');
    expect(rooms.rooms).toHaveLength(1);
    await act(async () => (Array.from(host.querySelectorAll('[role="dialog"] button')).find((b) => b.textContent === 'Remove team') as HTMLElement).click());
    for (let i = 0; i < 3; i++) await act(async () => {});
    expect(rooms.rooms).toHaveLength(0);
  });

  it('the right-click menu Rename opens the name box in the group', async () => {
    const rooms = fakeRoomsTransport({ names: { fish: 'Fish', potato: 'Potato' } });
    await rooms.create('Weekend', ['fish', 'potato']);
    await mount(true, rooms);
    await act(async () => void (host.querySelector('[data-room-id]') as HTMLButtonElement).dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })));
    await act(async () => (Array.from(host.querySelectorAll('[role="menuitem"]')).find((n) => n.textContent === 'Rename team') as HTMLElement).click());
    await until(() => host.querySelector('[aria-label="Group chat Weekend"] input') !== null);
    expect((host.querySelector('[aria-label="Group chat Weekend"] input') as HTMLInputElement).value).toBe('Weekend');
  });

  it('closes a group that is deleted somewhere else, and says so', async () => {
    const rooms = fakeRoomsTransport({ names: { fish: 'Fish', potato: 'Potato' } });
    const made = await rooms.create('Weekend', ['fish', 'potato']);
    await mount(true, rooms);
    await act(async () => (host.querySelector('[data-room-id]') as HTMLButtonElement).click());
    await act(async () => {});
    expect(host.querySelector('[aria-label="Group chat Weekend"]')).not.toBeNull();
    await act(async () => rooms.remove(made.id));
    for (let i = 0; i < 3; i++) await act(async () => {});
    expect(host.querySelector('[aria-label="Group chat Weekend"]')).toBeNull();
    expect(host.querySelector('textarea[placeholder="Message the team, or @ one helper"]')).toBeNull();
  });
});
