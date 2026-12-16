// The bot list on the left of the Potato Bot page (spec section 4). Top: the Bots | Activity switch, the search box (a
// round button until it is used) and New bot. Bots: "Needs you" pinned on top, the rest by recent; each row has its
// face, name, time, last message, a status line and the mood word. Activity: recent things across the bots. The row menu
// (Pause or Resume, Mark read) appears only when the page gives the list its actions. "New helper" opens the companion
// sheet; a companion that is not a bot yet can be turned into one with one click. Its width comes from the page (the
// `--potato-list-w` variable); in the strip mode (`mini`) only the faces are left, with a dot for a bot that needs you.
// With `favourites` the first few bots and the groups are drawn as large face tiles above the rows. The bottom row is
// the person's: Artifacts, the Settings button (gear and word, first, so it is always seen), Spaces, the strip button and whatever the page adds.
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { AvatarId, CompanionView } from '../../../lib/companion';
import { COPY, floorMinute, type PotatoBotView } from '../../../lib/potato';
import { activityEvents, botMenuItems, holdOrder, listSections, LIST_COPY, type BotMenuAction } from '../../../lib/potato-list';
import { ARTIFACT_COPY } from '../../../lib/potato-artifacts';
import { ROOM_COPY, roomMenuItems, type RoomMenuAction, type RoomView } from '../../../lib/potato-rooms';
import { IconPlus } from '../Icons';
import { ActivityList } from './ActivityList';
import { BotContextMenu } from './BotContextMenu';
import { useDuet } from './HelperAvatar';
import { BotListRow } from './BotListRow';
import { BotListSearch } from './BotListSearch';
import { GroupRow } from './GroupRow';
import { jumpKeysBlocked } from './potato-keys';
import { Glyph } from './ui/Glyph';
import '../../../styles/cockpit-potato-list.css';
import { t } from '../../../lib/i18n';

/** What the row menu can do. Only the ones the page passes appear in the menu. */
export interface BotListActions {
  pause?: (botId: string) => void;
  resume?: (botId: string) => void;
  markRead?: (botId: string) => void;
  archive?: (botId: string) => void;
  restore?: (botId: string) => void;
  /** "Delete bot…": the page asks first, then deletes for good. */
  delete?: (botId: string) => void;
}

export interface BotListProps {
  bots: PotatoBotView[];
  /** The face of each bot (it is a companion). A bot without a face gets the first one. */
  avatars: ReadonlyMap<string, AvatarId>;
  openId: string | null;
  onOpen: (botId: string) => void;
  onNew: () => void;
  /** Companions that are not bots yet. */
  candidates: CompanionView[];
  onUseCompanion: (companionId: string) => void;
  /** Removes a candidate for good, so it stops counting toward the three-companion limit. */
  onDeleteCompanion?: (companionId: string) => void;
  /** The strip: faces only. */
  mini?: boolean;
  /** Makes the list a strip, or opens it again. Absent: no button. */
  onToggleMini?: () => void;
  /** The row menu's actions. Absent (or empty): no "..." button and no right-click menu. */
  actions?: BotListActions;
  /** Opens the Artifacts page (its button sits in the bottom row). Absent: no button. */
  onArtifacts?: () => void;
  /** Drawn above the bottom row (the computer mode switch). */
  headExtra?: ReactNode;
  artifactsOpen?: boolean;
  /** How many bots are drawn as large tiles on top (the page asks for 3). 0: rows only. */
  favourites?: number;
  /** The bottom row's grid button: opens Settings. Absent: no button. */
  onSettings?: () => void;
  /** More buttons for the bottom row (Spaces). */
  footExtra?: ReactNode;
  /** Bot groups (Labs). Off: no Groups block at all. */
  groupsOn?: boolean;
  /** A group's right-click menu: Open, Rename, Remove, Delete. Absent: groups have no app menu. */
  onRoomAction?: (roomId: string, action: RoomMenuAction) => void;
  /** The menu offers Delete team… (the app can delete a group for good). */
  roomErase?: boolean;
  rooms?: RoomView[];
  /** The group whose thread is open, if any (the page sets it; a bot's row is not highlighted then). */
  openRoomId?: string | null;
  onOpenRoom?: (roomId: string) => void;
  onNewGroup?: () => void;
  /** Passed in so a test can pin the clock. */
  now?: number;
}

type View = 'bots' | 'activity';
const VIEWS: View[] = ['bots', 'activity'];
const ALL_ACTIONS: readonly BotMenuAction[] = ['pause', 'resume', 'markRead', 'archive', 'restore', 'delete'];

export function BotList({ bots: allBots, avatars, openId, onOpen, onNew, candidates, onUseCompanion, onDeleteCompanion, mini = false, onToggleMini, actions, onArtifacts, headExtra, artifactsOpen = false, favourites = 0, onSettings, footExtra, groupsOn = false, onRoomAction, roomErase = false, rooms = [], openRoomId = null, onOpenRoom, onNewGroup, now = Date.now() }: BotListProps) {
  const duetHead = useDuet() && !mini;
  const [view, setView] = useState<View>('bots');
  const [archivedOpen, setArchivedOpen] = useState(false);
  // Archived chats leave the list and sit under Archived; the strip never shows them.
  const bots = useMemo(() => allBots.filter((b) => !b.archived), [allBots]);
  const archivedBots = useMemo(() => allBots.filter((b) => b.archived), [allBots]);
  const [query, setQuery] = useState('');
  const [menu, setMenu] = useState<{ botId: string; x: number; y: number } | null>(null);
  const [roomMenu, setRoomMenu] = useState<{ roomId: string; x: number; y: number } | null>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  const available = ALL_ACTIONS.filter((action) => typeof actions?.[action] === 'function');
  const menuOn = available.length > 0;
  // The strip never filters: it shows every bot, the ones that need you first.
  const sections = useMemo(() => listSections(bots, mini ? '' : query), [bots, query, mini]);
  const events = useMemo(() => (view === 'activity' && !mini ? activityEvents(bots, query) : []), [bots, query, view, mini]);
  const menuBot = menu ? allBots.find((b) => b.id === menu.botId) : undefined;
  const menuItems = menuBot ? botMenuItems(menuBot, available) : [];

  // The tiles: only in the full Bots view with no search (a search shows plain rows, so nothing is filtered unseen).
  // shortcut: the favourites are the first bots in storage order (there is no pin yet); add a real pin when asked.
  // A bot that needs you stays in its tile (marked), so the tiles never swap places under the pointer.
  const tiles = favourites > 0 && !mini && view === 'bots' && query.trim() === '';
  const favs = useMemo(() => (tiles ? bots.slice(0, favourites) : []), [tiles, bots, favourites]);
  // A search narrows the groups by name too, or they would stay on screen next to "No match".
  const q = query.trim().toLowerCase();
  const shownRooms = q === '' ? rooms : rooms.filter((room) => room.name.toLowerCase().includes(q));
  // While the pointer is over the list the rows keep their places: a reply must not slide another bot under the click.
  const [hovering, setHovering] = useState(false);
  const held = useRef<string[] | null>(null);
  if (!hovering) held.current = null;
  else held.current ??= [...sections.needs, ...sections.rest].map((b) => b.id);
  const needsRows = holdOrder(sections.needs, held.current).filter((b) => !favs.includes(b));
  const restAll = holdOrder(sections.rest, held.current);
  const rest = favs.length > 0 ? restAll.filter((b) => !favs.includes(b)) : restAll;
  // The order the person sees, top to bottom: Ctrl+1..9 open these, Enter in the search opens the first one.
  const order = [...favs, ...needsRows, ...rest];
  const orderRef = useRef(order);
  orderRef.current = order;
  const onOpenRef = useRef(onOpen);
  onOpenRef.current = onOpen;
  // Stable handlers: with them (and a bot object that did not change) a row is not drawn again when another bot moves.
  const openBot = useCallback((id: string) => onOpenRef.current(id), []);
  const openMenu = useCallback((id: string, x: number, y: number) => setMenu({ botId: id, x, y }), []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.altKey || e.shiftKey || !(e.ctrlKey || e.metaKey) || e.key < '1' || e.key > '9' || jumpKeysBlocked(e.target)) return;
      const bot = orderRef.current[Number(e.key) - 1];
      if (!bot) return;
      e.preventDefault();
      onOpenRef.current(bot.id);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  // A bot opened by a key, the palette or "Make this bot" may sit below the fold (a new bot has no message yet, so it is last).
  const shownId = useRef(openId);
  useEffect(() => {
    if (shownId.current === openId) return;
    shownId.current = openId;
    listRef.current?.querySelector('[aria-current="true"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [openId]);
  const focusRow = (step: number, from: Element | null) => {
    const rows = [...(listRef.current?.querySelectorAll<HTMLElement>('button.ck-potato-conv') ?? [])];
    const i = from ? rows.indexOf(from as HTMLElement) : -1;
    const next = rows[from ? i + step : 0];
    if (next) next.focus();
  };

  const rowNow = floorMinute(now);
  const renderRow = (bot: PotatoBotView, tile = false) => (
    <li key={bot.id}>
      <BotListRow
        bot={bot}
        avatar={avatars.get(bot.id) ?? 'mochi'}
        active={bot.id === openId}
        mini={mini}
        tile={tile}
        now={rowNow}
        menu={menuOn}
        menuOpen={menu?.botId === bot.id}
        onOpen={openBot}
        onMenu={openMenu}
      />
    </li>
  );

  const section = (title: string | undefined, rows: PotatoBotView[]) => (
    <section className="ck-potato-section" key={title ?? 'all'}>
      {title && <h2 className="ck-potato-section-title">{title}</h2>}
      <ul className="ck-potato-group" aria-label={title ?? LIST_COPY.bots}>
        {rows.map((bot) => renderRow(bot))}
      </ul>
    </section>
  );

  const noRows = mini ? sections.needs.length + sections.rest.length === 0 : view === 'bots' && sections.needs.length + sections.rest.length === 0;

  return (
    <nav className={`ck-potato-list${mini ? ' is-mini' : ''}`} aria-label={t('Conversations')}>
      <div className="ck-potato-list-head">
        {duetHead && (
          <div className="ck-potato-duet-top">
            {onToggleMini && (
              <button type="button" className="ck-potato-headbtn ck-potato-duet-hide" aria-label={LIST_COPY.hide} title={t('{label} (Ctrl+B)', { label: LIST_COPY.hide })} onClick={onToggleMini}>
                <Glyph name="list" />
              </button>
            )}
            <span className="ck-potato-duet-brand">
              <PotatoMark />
              {t('Potato')}
            </span>
            <button type="button" className="ck-potato-headbtn ck-potato-new" title={t('New helper (Ctrl+N)')} onClick={onNew}>
              <Glyph name="plus" />
              <span className="ck-potato-sr">{t('New helper')}</span>
            </button>
          </div>
        )}
        {!mini && (
          <div className="ck-seg ck-seg--sm ck-potato-views" role="group" aria-label={LIST_COPY.viewLabel}>
            {VIEWS.map((option) => (
              <button key={option} type="button" className="ck-seg-btn" aria-pressed={view === option} onClick={() => setView(option)}>
                {LIST_COPY[option]}
              </button>
            ))}
          </div>
        )}
        {!mini && <BotListSearch value={query} onChange={setQuery} inputRef={inputRef} onEnter={() => order[0] && onOpen(order[0].id)} onDown={() => focusRow(1, null)} />}
        {!duetHead && <button type="button" className="ck-potato-headbtn ck-potato-new" aria-label={mini ? t('New helper') : undefined} title={t('New helper (Ctrl+N)')} onClick={onNew}>
          <Glyph name="plus" />
          {!mini && <span className="ck-potato-sr">{t('New helper')}</span>}
        </button>}
      </div>
      <div
        ref={listRef}
        className="ck-potato-list-scroll"
        onMouseEnter={() => setHovering(true)}
        onMouseLeave={() => setHovering(false)}
        onKeyDown={(e) => {
          if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
          if (!(e.target as HTMLElement).matches?.('button.ck-potato-conv')) return;
          e.preventDefault();
          focusRow(e.key === 'ArrowDown' ? 1 : -1, e.target as HTMLElement);
        }}
      >
        {bots.length === 0 && !mini && <p className="ck-sub ck-potato-empty">{COPY.emptyList}</p>}
        {bots.length > 0 && noRows && view === 'bots' && !(groupsOn && shownRooms.length > 0) && (
          <div className="ck-potato-empty">
            <p className="ck-sub">{LIST_COPY.noMatch(query.trim())}</p>
            <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={() => setQuery('')}>
              {LIST_COPY.clearSearch}
            </button>
          </div>
        )}
        {mini && <ul className="ck-potato-group">{[...needsRows, ...rest].map((bot) => renderRow(bot))}</ul>}
        {favs.length > 0 && (
          <ul className="ck-potato-tiles" aria-label={LIST_COPY.favourites}>
            {favs.map((bot) => renderRow(bot, true))}
          </ul>
        )}
        {!mini && view === 'bots' && (
          <>
            {groupsOn && (
              <section className="ck-potato-section" aria-label={ROOM_COPY.listHeader}>
                {!tiles && (
                  <div className="ck-potato-section-head">
                    <h2 className="ck-potato-section-title">{ROOM_COPY.listHeader}</h2>
                    <button type="button" className="ck-btn ck-btn--plain ck-btn--sm ck-potato-newgroup-open" onClick={onNewGroup}>
                      {ROOM_COPY.newGroup}
                    </button>
                  </div>
                )}
                {tiles && <h2 className="ck-potato-sr">{ROOM_COPY.listHeader}</h2>}
                <ul className={tiles ? 'ck-potato-tiles' : 'ck-potato-group'} aria-label={ROOM_COPY.listHeader}>
                  {shownRooms.map((room) => (
                    <li key={room.id}>
                      <GroupRow room={room} active={room.id === openRoomId} onOpen={() => onOpenRoom?.(room.id)} avatars={tiles ? avatars : undefined} onMenu={onRoomAction ? (x, y) => setRoomMenu({ roomId: room.id, x, y }) : undefined} />
                    </li>
                  ))}
                  {tiles && (
                    <li>
                      <button type="button" className="ck-potato-tile ck-potato-newgroup-open" onClick={onNewGroup}>
                        <span className="ck-potato-tile-face ck-potato-tile-face--plus" aria-hidden="true">
                          <Glyph name="plus" size={20} />
                        </span>
                        <span className="ck-potato-tile-name">{ROOM_COPY.newGroup}</span>
                      </button>
                    </li>
                  )}
                </ul>
              </section>
            )}
            {groupsOn && !tiles && !noRows && <h2 className="ck-potato-section-title ck-potato-bots-title">{ROOM_COPY.botsHeader}</h2>}
            {needsRows.length > 0 && section(LIST_COPY.needsYou, needsRows)}
            {rest.length > 0 && section(needsRows.length > 0 ? LIST_COPY.recent : undefined, rest)}
          </>
        )}
        {!mini && view === 'activity' && <ActivityList events={events} now={now} onOpen={onOpen} />}
      </div>
      {!mini && archivedBots.length > 0 && (
        <section className="ck-potato-section ck-potato-archived" aria-label={LIST_COPY.archivedTitle(archivedBots.length)}>
          <div className="ck-potato-section-head">
            <button type="button" className="ck-btn ck-btn--plain ck-btn--sm ck-potato-archived-toggle" aria-expanded={archivedOpen} onClick={() => setArchivedOpen((open) => !open)}>
              {LIST_COPY.archivedTitle(archivedBots.length)}
            </button>
          </div>
          {archivedOpen && <ul className="ck-potato-group">{archivedBots.map((bot) => renderRow(bot))}</ul>}
        </section>
      )}
      {menu && menuBot && menuItems.length > 0 && (
        <BotContextMenu
          x={menu.x}
          y={menu.y}
          items={menuItems}
          onPick={(action) => {
            setMenu(null);
            actions?.[action]?.(menuBot.id);
          }}
          onClose={() => setMenu(null)}
        />
      )}
      {roomMenu && onRoomAction && (
        <BotContextMenu
          x={roomMenu.x}
          y={roomMenu.y}
          items={roomMenuItems(roomErase)}
          onPick={(action) => {
            setRoomMenu(null);
            onRoomAction(roomMenu.roomId, action);
          }}
          onClose={() => setRoomMenu(null)}
        />
      )}
      <div className="ck-potato-list-foot">
        {candidates.map((companion) => (
          <div key={companion.id} className="ck-potato-make-row">
            <button
              type="button"
              className="ck-row ck-potato-make"
              aria-label={mini ? t('Make {name} a helper', { name: companion.name }) : undefined}
              title={mini ? t('Make {name} a helper', { name: companion.name }) : undefined}
              onClick={() => onUseCompanion(companion.id)}
            >
              <span className="ck-row-glyph">
                <IconPlus />
              </span>
              {!mini && (
                <span className="ck-row-main">
                  <span className="ck-row-title">{t('Make {name} a helper', { name: companion.name })}</span>
                </span>
              )}
            </button>
            {!mini && onDeleteCompanion && (
              <button
                type="button"
                className="ck-icon-btn ck-potato-make-delete"
                aria-label={t('Delete {name}', { name: companion.name })}
                title={t('Delete {name}', { name: companion.name })}
                onClick={() => onDeleteCompanion(companion.id)}
              >
                <Glyph name="close" size={14} />
              </button>
            )}
          </div>
        ))}
        {headExtra}
        <div className="ck-potato-me">
          {onSettings && (
            <button type="button" className="ck-potato-me-settings" aria-label={mini ? LIST_COPY.settings : undefined} title={t('{label} (Ctrl+,)', { label: LIST_COPY.settings })} onClick={onSettings}>
              <Glyph name="gear" size={18} />
              {!mini && <span className="ck-potato-me-name">{LIST_COPY.settings}</span>}
            </button>
          )}
          {footExtra}
          {onArtifacts && (
            <button
              type="button"
              className={`ck-icon-btn ck-potato-artifacts-open${artifactsOpen ? ' is-on' : ''}`}
              aria-label={ARTIFACT_COPY.title}
              aria-pressed={artifactsOpen}
              title={ARTIFACT_COPY.title}
              onClick={onArtifacts}
            >
              <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d="M5.5 4.5L2.5 8l3 3.5M10.5 4.5l3 3.5-3 3.5M9 3l-2 10" />
              </svg>
            </button>
          )}
          {onToggleMini && (
            <button
              type="button"
              className="ck-icon-btn ck-potato-list-toggle"
              aria-label={mini ? LIST_COPY.show : LIST_COPY.hide}
              title={t('{label} (Ctrl+B)', { label: mini ? LIST_COPY.show : LIST_COPY.hide })}
              onClick={onToggleMini}
            >
              <Glyph name="list" />
            </button>
          )}
        </div>
      </div>
    </nav>
  );
}

/** The potato mark beside the name at the top of the list in the "New look". */
function PotatoMark() {
  return (
    <svg className="ck-potato-duet-mark" width="22" height="22" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
      <path d="M12.4 3c4.4 0 7.8 3.5 7.8 8.2 0 5.2-3.5 9.8-8.4 9.8C7.2 21 3.8 17.2 3.8 12.3 3.8 7.2 7.6 3 12.4 3z" fill="currentColor" />
      <circle cx="9.6" cy="11" r="1.1" fill="#2a2118" />
      <circle cx="14.6" cy="11" r="1.1" fill="#2a2118" />
      <path d="M10.3 14.4c1.1.9 2.6.9 3.7 0" stroke="#2a2118" strokeWidth="1.1" fill="none" strokeLinecap="round" />
    </svg>
  );
}
