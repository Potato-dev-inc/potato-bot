// One group's chat (plan 12, slice G10), in the middle of the Potato page. It reads the group's lines, draws them with
// the same rows as a bot's thread (so Markdown, notes, day lines and file cards look alike), and puts the bot's name
// and face above what it said. The person writes in the same message box as in a bot's thread (`@` lists the group's
// bots and `@everyone`). The page never shows a bot panel for a group.
//
// What the lines map to:
// - the person's line: a filled bubble on the right, no name
// - a bot's line: an outlined bubble with the bot's face and name above it; a file card opens with that bot's id
// - a note line (hop 255: a bot stopped, is over its limit...): a small grey centred note
import { DeleteForeverSheet, FOREVER_COPY } from './DeleteForeverSheet';
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import type { AvatarId } from '../../../lib/companion';
import { floorMinute, plainError, type PotatoBotView, type PotatoMessage, type PotatoTransport } from '../../../lib/potato';
import { botColorIndex } from '../../../lib/themes';
import { ROOM_COPY, ROOM_EVERYONE, ROOM_NOTE_HOP, isRoomGone, roomHue, roomErrorText, roomProblem, type RoomLine, type RoomsTransport, type RoomView } from '../../../lib/potato-rooms';
import { THREAD_COPY, firstUnreadId } from '../../../lib/potato-thread';
import { CharacterCluster, PotatoCharacter } from './PotatoCharacter';
import { Composer } from './Composer';
import { MessageRow } from './MessageRow';
import { useJumpTo, type JumpTarget } from './useJumpTo';
import { NewGroupSheet } from './NewGroupSheet';
import { RoomSettings } from './RoomSettings';
import { DaySeparator, TimeSeparator, UnreadDivider } from './Separators';
import { ThreadIcon } from './ThreadIcons';
import { ToolActivity } from './ToolActivity';
import { WorkSteps } from './WorkSteps';
import { GroupTypingRow } from './TypingRow';
import { runButton, threadItems } from './model';
import { FloatingButton } from './ui/FloatingButton';
import { Glyph } from './ui/Glyph';
import { useRoomLines } from './usePotatoRooms';
import '../../../styles/cockpit-potato-thread.css';
import { t } from '../../../lib/i18n';

/** Closer than this to the bottom, a new line keeps the thread pinned to it. */
const STICK_PX = 120;
const MENU_WIDTH = 168;

export interface RoomThreadProps {
  room: RoomView;
  transport: RoomsTransport;
  /** Opened from the list's right-click menu: start this at once (the rename box, or the same confirm the menu below opens). */
  start?: 'rename' | 'delete' | 'erase' | null;
  /** Said once `start` was taken, so the page forgets it. */
  onStarted?: () => void;
  /** The bots' own calls: Stop, and the file cards' Open and Save. */
  potato: PotatoTransport;
  /** All the person's bots: the member list reads their state, Change bots offers them. */
  bots: PotatoBotView[];
  /** A helper that cannot join was asked to change its model. */
  onChangeModel?: (botId: string) => void;
  /** Each bot's face. A bot with none shows the default. */
  avatars?: ReadonlyMap<string, AvatarId>;
  /** The group was deleted from this thread. */
  onDeleted: () => void;
  /** "Delete group…": the group was removed for good from this thread (no Undo). Absent: same as `onGone`/`onDeleted`. */
  onErased?: () => void;
  /** The app says the group no longer exists (deleted elsewhere). Default: same as `onDeleted`. */
  onGone?: () => void;
  /** Said when a command fails and no strip is there to say it. */
  onNotify: (text: string) => void;
  /** Called after Stop, so the bots' state is read again at once. */
  onChanged?: () => void;
  /** Called once an unread line was marked read, so the group list drops its unread count (the app does not announce it). */
  onRead?: () => void;
  /** A Search chats result: the line to scroll to and mark (`n` makes the same line jump again). */
  jumpTo?: JumpTarget | null;
  /** The page is hidden under Settings or Spaces: new lines are not marked read until it shows again. */
  hidden?: boolean;
  /** The group panel: whether it is open, and the button that toggles it. Absent: no button. */
  panel?: { open: boolean; onToggle: () => void };
  /** Passed in so a test can pin the clock. */
  now?: number;
}

type Overlay = null | 'bots' | 'delete' | 'erase' | 'settings';

/** The room's lines as the thread's messages. The bot's id stays with the line (`senders`), because a file card needs it. */
function asMessages(lines: readonly RoomLine[]): { messages: PotatoMessage[]; senders: Map<string, RoomLine['from']> } {
  const senders = new Map<string, RoomLine['from']>();
  const messages = lines.map((line): PotatoMessage => {
    senders.set(line.id, line.from);
    const base = { id: line.id, at: line.at, text: line.text };
    if (line.hop === ROOM_NOTE_HOP) return { ...base, kind: 'note', from: { kind: 'note', name: line.from.name } };
    if (line.handoff) return { ...base, kind: 'note', from: { kind: 'note', name: line.from.name }, handoff: line.handoff };
    if (line.card?.view) return { ...base, kind: 'decision_card', from: { kind: 'bot', name: line.from.name }, requestId: line.card.id, card: line.card.view };
    if (line.from.kind === 'person') return { ...base, kind: 'text', from: { kind: 'you' } };
    return { ...base, kind: 'text', from: { kind: 'bot', name: line.from.name }, file: line.file ?? undefined };
  });
  return { messages, senders };
}

export function RoomThread({ room, transport, potato, bots, onChangeModel, start = null, onStarted, onDeleted, onErased, onGone, onNotify, onChanged, onRead, jumpTo = null, hidden = false, panel, now: clock = Date.now() }: RoomThreadProps) {
  const now = floorMinute(clock); // only the rows read it
  const { lines, gone, problem, reload } = useRoomLines(transport, room.id);
  const [follow, setFollow] = useState(0);
  const [overlay, setOverlay] = useState<Overlay>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [renameError, setRenameError] = useState<string | null>(null);
  const [stopping, setStopping] = useState(false);
  const scroller = useRef<HTMLDivElement>(null);
  const pinned = useRef(true);
  const [away, setAway] = useState(false);
  const awayBase = useRef(0); // how many lines there were when the person scrolled up

  useEffect(() => {
    if (!start) return;
    if (start === 'rename') {
      setRenameError(null);
      setRenaming(room.name);
    } else if (start === 'erase' && !transport.removeForever) {
      // nothing to confirm: the app cannot delete for good here
    } else setOverlay(start);
    onStarted?.();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [start]);

  // The group was deleted somewhere else: close gracefully.
  const goneHandled = useRef(false);
  useEffect(() => {
    goneHandled.current = false;
  }, [room.id]);
  useEffect(() => {
    if (!gone || goneHandled.current) return;
    goneHandled.current = true;
    (onGone ?? onDeleted)();
  }, [gone, onGone, onDeleted]);

  // Opening a group reads it; a line that arrives while it is open reads again.
  const markRead = (id: string, refresh = false) => {
    void transport.markRead(id).then(() => refresh && onRead?.(), () => {});
  };
  useEffect(() => {
    markRead(room.id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [room.id, transport]);
  useEffect(() => {
    if (room.unread > 0 && !hidden && (typeof document === 'undefined' || document.visibilityState !== 'hidden')) markRead(room.id, true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [room.unread, lines.length, hidden]);

  // A window that comes back to the front reads what arrived while it was hidden (no new line may follow to trigger the effect above).
  useEffect(() => {
    const onShow = () => {
      if (document.visibilityState === 'visible' && room.unread > 0 && !hidden) markRead(room.id, true);
    };
    document.addEventListener('visibilitychange', onShow);
    return () => document.removeEventListener('visibilitychange', onShow);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [room.id, room.unread, hidden]);

  const members = useMemo(() => room.bots.map((chip) => bots.find((b) => b.id === chip.id)), [room.bots, bots]);
  const running = useMemo(() => room.bots.filter((_, i) => members[i] && runButton(members[i]!.brainState) === 'stop'), [room.bots, members]);
  const memberIds = useMemo(() => room.bots.map((b) => b.id), [room.bots]);
  /** The class and colour of a bot's name; a bot that left the group keeps the plain grey. */
  const tint = (id: string): { className: string; style?: CSSProperties; 'data-bot'?: string } => {
    const hue = roomHue(memberIds, id);
    return hue === undefined ? { className: 'ck-potato-roomline-name' } : { className: 'ck-potato-roomline-name is-tinted', style: { '--rh': hue } as CSSProperties, 'data-bot': botColorIndex(id) };
  };
  // Who is typing, by bot id: two bots can share a name. An older answer without ids is matched by name.
  const idOfName = (name: string) => room.bots.find((b) => b.name === name)?.id ?? name;
  const typingIds = room.typingIds ?? room.typing.map(idOfName);
  const workId = (w: { bot: string; botId?: string }) => w.botId ?? idOfName(w.bot);

  const { messages, senders } = useMemo(() => asMessages(lines), [lines]);

  // How many lines were unread when the group was opened (opening reads them, so `room.unread` drops to 0 at once).
  // The "New" line stays above the first of them until the person sends something or opens another group.
  const [seen, setSeen] = useState<{ roomId: string; unread: number }>({ roomId: room.id, unread: room.unread });
  const unread = seen.roomId === room.id ? seen.unread : room.unread;
  useEffect(() => {
    setSeen((was) => (was.roomId === room.id ? was : { roomId: room.id, unread: room.unread }));
  }, [room.id, room.unread]);
  // A line that arrives while the person reads further up counts too.
  useEffect(() => {
    if (room.unread > 0 && !pinned.current) setSeen((was) => (was.roomId === room.id ? { roomId: room.id, unread: Math.max(was.unread, room.unread) } : was));
  }, [room.id, room.unread]);
  useEffect(() => {
    if (follow > 0) setSeen({ roomId: room.id, unread: 0 });
  }, [follow, room.id]);
  const unreadId = useMemo(() => firstUnreadId(messages, unread), [messages, unread]);
  const items = useMemo(() => threadItems(messages, { now, unreadId }), [messages, now, unreadId]);

  // ---- scrolling: follow the bottom while the person is at the bottom ------------------------------------------
  useEffect(() => {
    pinned.current = true;
    setAway(false);
  }, [room.id, follow]);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [messages, room.typing, follow]);
  useJumpTo(scroller, jumpTo, messages, () => {
    awayBase.current = lines.length;
    pinned.current = false;
    setAway(true);
  });
  const toBottom = () => {
    const el = scroller.current;
    if (!el) return;
    pinned.current = true;
    setAway(false);
    const smooth = typeof el.scrollTo === 'function' && !window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (smooth) el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' });
    else el.scrollTop = el.scrollHeight;
  };

  // ---- the menu ------------------------------------------------------------------------------------------------
  const menuRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!menu) return;
    menuRef.current?.querySelector<HTMLButtonElement>('[role="menuitem"]')?.focus();
    const onDown = (e: MouseEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setMenu(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setMenu(null);
    };
    document.addEventListener('mousedown', onDown, true);
    window.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('mousedown', onDown, true);
      window.removeEventListener('keydown', onKey, true);
    };
  }, [menu]);

  // ---- commands ------------------------------------------------------------------------------------------------
  const stop = async () => {
    if (stopping) return;
    setStopping(true);
    const results = await Promise.allSettled(running.map((chip) => potato.stopBot(chip.id)));
    const failed = results.findIndex((r) => r.status === 'rejected');
    if (failed >= 0) onNotify(plainError((results[failed] as PromiseRejectedResult).reason, t('Could not stop a bot.')));
    setStopping(false);
    onChanged?.();
  };

  const saveName = async () => {
    const name = renaming ?? '';
    const bad = roomProblem(name, room.bots.map((b) => b.id));
    if (bad) {
      setRenameError(bad);
      return;
    }
    try {
      await transport.rename(room.id, name);
      setRenaming(null);
      setRenameError(null);
    } catch (error) {
      setRenameError(roomErrorText(error, 'Could not rename the group.'));
    }
  };

  const send = async (text: string) => {
    try {
      return await transport.send(room.id, text);
    } catch (error) {
      throw new Error(roomErrorText(error, 'Could not send that.'));
    }
  };

  // The box needs a "bot" only to name its draft and its quotes: the group stands in for one.
  const roomBot = useMemo<PotatoBotView>(
    () => ({ id: `room:${room.id}`, name: room.name, talkPersona: 'fish', brainState: 'ready', lastError: null, typing: false, mood: null, provider: null, unread: 0, lastLine: null, lastAt: null, usedTodayNano: 0, limitCents: 0, openCards: 0 }),
    [room.id, room.name],
  );
  const mentions = useMemo(() => [{ id: ROOM_EVERYONE, name: ROOM_EVERYONE }, ...room.bots.map((b) => ({ id: b.id, name: b.name }))], [room.bots]);

  // ---- the rows --------------------------------------------------------------------------------------------------
  const rows: JSX.Element[] = [];
  let lastSender: string | null = null;
  for (const item of items) {
    switch (item.type) {
      case 'day':
        rows.push(<DaySeparator key={item.key} label={item.label} />);
        lastSender = null;
        break;
      case 'time':
        rows.push(<TimeSeparator key={item.key} label={item.label} />);
        lastSender = null;
        break;
      case 'unread':
        rows.push(<UnreadDivider key={item.key} />);
        lastSender = null;
        break;
      case 'activity':
        rows.push(<ToolActivity key={item.key} steps={item.steps} before={null} />);
        lastSender = null;
        break;
      default: {
        const from = senders.get(item.message.id);
        if (item.type === 'note') {
          rows.push(<MessageRow key={item.message.id} row={item} botId={from?.id ?? ''} botName={from?.name ?? ''} agentLabel="its agent" transport={potato} onChanged={() => {}} now={now} canSave={false} canReact={false} />);
          lastSender = null;
          break;
        }
        // Helper cards are not drawn in a group (version 1): the bot asks in its private chat. A question about a phone notification
        // the group watches is a line of the group, with its answer inside.
        if (item.type === 'decision' && from) {
          const answer = item.message.card?.answer;
          const row = answer ? { ...item, result: { ...item.message, card: item.message.card } } : item;
          rows.push(<MessageRow key={item.message.id} row={row} botId={from.id} botName={from.name} agentLabel="its agent" transport={potato} onChanged={reload} now={now} canSave={false} canReact={false} />);
          lastSender = null;
          break;
        }
        if (item.type === 'card' || item.type === 'decision' || !from) break;
        const isBot = item.side === 'bot';
        const fresh = lastSender !== from.id;
        lastSender = from.id;
        rows.push(
          <MessageRow
            key={item.message.id}
            row={item.type === 'bubble' && fresh ? { ...item, first: true } : item}
            botId={from.id}
            botName={from.name}
            agentLabel="its agent"
            transport={potato}
            onChanged={() => {}}
            now={now}
            canSave={false}
            canReact={false}
            quoteTarget={roomBot.id}
            mentions={room.bots}
            header={
              isBot && fresh ? (
                <div className="ck-potato-roomline-from">
                  <PotatoCharacter id={from.id} size={24} working={typingIds.includes(from.id)} />
                  <span {...tint(from.id)}>{from.name}</span>
                </div>
              ) : undefined
            }
          />,
        );
      }
    }
  }

  const stack = room.bots.slice(0, 3);
  // A bot with a live step list shows that instead of a typing line. The rest share one line.
  const plainTyping = typingIds.filter((id) => !(room.work ?? []).some((w) => workId(w) === id && w.run.steps.length > 0)).map((id) => ({ id, name: room.bots.find((b) => b.id === id)?.name ?? id }));
  const firstBotName = room.bots[0]?.name ?? '';
  const empty = lines.length === 0 && typingIds.length === 0 && !problem;

  return (
    <section className="ck-potato-thread ck-potato-thread--room" aria-label={t('Group chat {name}', { name: room.name })}>
      <header className="ck-potato-head">
        <div className="ck-potato-head-pill">
        <CharacterCluster ids={memberIds} size={24} row />
        <div className="ck-potato-head-main">
          {renaming === null ? (
            <h1 className="ck-potato-name">{room.name}</h1>
          ) : (
            <form
              className="ck-potato-roomrename"
              onSubmit={(e) => {
                e.preventDefault();
                void saveName();
              }}
            >
              <input
                className="ck-potato-adv-input"
                type="text"
                aria-label={ROOM_COPY.nameLabel}
                maxLength={60}
                value={renaming}
                autoFocus
                onChange={(e) => setRenaming(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Escape') {
                    setRenaming(null);
                    setRenameError(null);
                  }
                }}
              />
              <button type="submit" className="ck-btn ck-btn--secondary ck-btn--sm">
                {ROOM_COPY.save}
              </button>
              <button
                type="button"
                className="ck-btn ck-btn--plain ck-btn--sm"
                onClick={() => {
                  setRenaming(null);
                  setRenameError(null);
                }}
              >
                {ROOM_COPY.cancel}
              </button>
            </form>
          )}
          <p className="ck-sub ck-potato-brain">
            {ROOM_COPY.botsCount(room.bots.length)}
            {room.mode === 'mentions' ? ` · ${t('Mentions only')}` : ''}
            {(room.offBots ?? []).length > 0 ? ` · ${t('{n} off', { n: (room.offBots ?? []).length })}` : ''}
          </p>
          {renameError && (
            <p className="ck-sub ck-potato-starters-error" role="alert">
              {renameError}
            </p>
          )}
        </div>
        </div>
        <div className="ck-potato-head-tools">
        {running.length > 0 && (
          <button type="button" className="ck-btn ck-btn--secondary" title={ROOM_COPY.stopTitle} aria-label={ROOM_COPY.stopTitle} disabled={stopping} onClick={() => void stop()}>
            {ROOM_COPY.stop}
          </button>
        )}
        <button
          type="button"
          className="ck-potato-round ck-potato-roommenu"
          aria-label={ROOM_COPY.menu}
          aria-haspopup="menu"
          aria-expanded={menu !== null}
          onClick={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            setMenu(menu ? null : { x: Math.max(8, box.right - MENU_WIDTH), y: box.bottom + 4 });
          }}
        >
          <span aria-hidden="true">…</span>
        </button>
        {panel && (
          <FloatingButton className="ck-potato-panel-toggle" label={panel.open ? ROOM_COPY.panelHide : ROOM_COPY.panelShow} pressed={panel.open} onClick={panel.onToggle}>
            <Glyph name="monitor" />
          </FloatingButton>
        )}
        </div>
      </header>
      {menu && (
        <div ref={menuRef} className="ck-potato-menu" role="menu" aria-label={ROOM_COPY.menu} style={{ left: menu.x, top: menu.y }}>
          <button
            type="button"
            role="menuitem"
            className="ck-potato-menu-item"
            onClick={() => {
              setMenu(null);
              setOverlay('settings');
            }}
          >
            {ROOM_COPY.menuSettings}
          </button>
          <button
            type="button"
            role="menuitem"
            className="ck-potato-menu-item"
            onClick={() => {
              setMenu(null);
              setRenameError(null);
              setRenaming(room.name);
            }}
          >
            {ROOM_COPY.menuRename}
          </button>
          <button
            type="button"
            role="menuitem"
            className="ck-potato-menu-item"
            onClick={() => {
              setMenu(null);
              setOverlay('bots');
            }}
          >
            {ROOM_COPY.menuBots}
          </button>
          <button
            type="button"
            role="menuitem"
            className="ck-potato-menu-item"
            onClick={() => {
              setMenu(null);
              setOverlay('delete');
            }}
          >
            {ROOM_COPY.menuDelete}
          </button>
          {transport.removeForever && (
            <button
              type="button"
              role="menuitem"
              className="ck-potato-menu-item is-danger"
              onClick={() => {
                setMenu(null);
                setOverlay('erase');
              }}
            >
              {ROOM_COPY.menuDeleteForever}
            </button>
          )}
        </div>
      )}

      <div className="ck-potato-body-wrap">
        <div
          className="ck-scroll ck-potato-body"
          ref={scroller}
          onScroll={(e) => {
            const el = e.currentTarget;
            const near = el.scrollHeight - el.scrollTop - el.clientHeight < STICK_PX;
            if (!near && pinned.current) awayBase.current = lines.length;
            pinned.current = near;
            setAway(!near);
          }}
        >
          <ol className="ck-potato-rows" aria-label={THREAD_COPY.messages}>
            {rows}
          </ol>
          {(room.work ?? []).filter((w) => w.run.steps.length > 0).map((w) => (
            <WorkSteps key={workId(w)} run={w.run} owner={w.bot} />
          ))}
          {plainTyping.length > 0 && (
            <GroupTypingRow
              names={plainTyping.map((c) => c.name)}
              faces={
                <CharacterCluster ids={plainTyping.map((chip) => chip.id)} size={22} row working={typingIds} />
              }
            />
          )}
          {empty && (
            <div className="ck-potato-roomempty">
              <span className="ck-potato-roomempty-faces">
                {stack.map((chip) => (
                  <span key={chip.id} className="ck-potato-roomempty-bot">
                    <PotatoCharacter id={chip.id} size={48} />
                    <span {...tint(chip.id)}>{chip.name}</span>
                  </span>
                ))}
              </span>
              <p className="ck-sub">{ROOM_COPY.empty(firstBotName)}</p>
            </div>
          )}
          {problem && !gone && (
            <p className="ck-sub ck-potato-roomproblem" role="alert">
              {problem}
            </p>
          )}
        </div>
        {away && (
          <button type="button" className="ck-potato-jump" onClick={toBottom}>
            <ThreadIcon name="arrow-down" size={13} />
            <span>{lines.length > awayBase.current ? ROOM_COPY.jumpNew(lines.length - awayBase.current) : ROOM_COPY.jump}</span>
          </button>
        )}
      </div>

      <Composer
        bot={roomBot}
        transport={potato}
        onChanged={() => {}}
        onNotify={onNotify}
        onSent={() => setFollow((n) => n + 1)}
        bots={mentions}
        attach={null}
        placeholder={ROOM_COPY.placeholder}
        onSend={send}
      />

      {overlay === 'bots' && (
        <NewGroupSheet
          bots={bots.map((b) => ({ id: b.id, name: b.name, chatOnly: b.brainState === 'agents' || !!b.pcAgent }))}
          onChangeModel={onChangeModel}
          transport={transport}
          edit={room}
          onDone={() => setOverlay(null)}
          onCancel={() => setOverlay(null)}
        />
      )}
      {overlay === 'settings' && (
        <RoomSettings
          room={room}
          bots={bots.map((b) => ({ id: b.id, name: b.name }))}
          transport={transport}
          onDone={() => setOverlay(null)}
          onCancel={() => setOverlay(null)}
        />
      )}
      {overlay === 'erase' && transport.removeForever && (
        <DeleteForeverSheet
          name={room.name}
          body={FOREVER_COPY.room}
          failed={t('Could not delete the group.')}
          onCancel={() => setOverlay(null)}
          onConfirm={async () => {
            try {
              await transport.removeForever?.(room.id);
            } catch (error) {
              if (!isRoomGone(error)) throw new Error(roomErrorText(error, 'Could not delete the group.'));
            }
            setOverlay(null);
            (onErased ?? onDeleted)();
          }}
        />
      )}
      {overlay === 'delete' && (
        <DeleteSheet
          onCancel={() => setOverlay(null)}
          onConfirm={async () => {
            try {
              await transport.remove(room.id);
            } catch (error) {
              if (!isRoomGone(error)) throw new Error(roomErrorText(error, 'Could not delete the group.'));
            }
            setOverlay(null);
            onDeleted();
          }}
        />
      )}
    </section>
  );
}

function DeleteSheet({ onCancel, onConfirm }: { onCancel: () => void; onConfirm: () => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onCancel();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onCancel]);
  return (
    <div className="ck-potato-starters-overlay" role="presentation">
      <section className="ck-potato-starters" role="dialog" aria-modal="true" aria-label={ROOM_COPY.deleteTitle}>
        <header className="ck-potato-starters-head">
          <h2 className="ck-potato-starters-title">{ROOM_COPY.deleteTitle}</h2>
        </header>
        <p className="ck-sub ck-potato-starters-intro">{ROOM_COPY.deleteBody}</p>
        {error && (
          <p role="alert" className="ck-potato-starters-error">
            {error}
          </p>
        )}
        <footer className="ck-potato-starters-foot">
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onCancel}>
            {ROOM_COPY.cancel}
          </button>
          <button
            type="button"
            className="ck-btn ck-btn--secondary"
            disabled={busy}
            onClick={() => {
              setBusy(true);
              setError(null);
              onConfirm().catch((e: unknown) => {
                setError(plainError(e, t('Could not delete the group.')));
                setBusy(false);
              });
            }}
          >
            {ROOM_COPY.deleteConfirm}
          </button>
        </footer>
      </section>
    </div>
  );
}
