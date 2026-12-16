// One group in the bot list (plan 12, slice G9): a little pile of up to four of its bots' characters, the name, how many bots,
// and a dot for unread lines. It uses the bot rows' classes so it looks like them. Opening it is the page's job (G10
// builds the thread).
import type { MouseEvent } from 'react';
import type { AvatarId } from '../../../lib/companion';
import type { RoomView } from '../../../lib/potato-rooms';
import { CharacterCluster } from './PotatoCharacter';
import { ROOM_COPY } from '../../../lib/potato-rooms';
import { t } from '../../../lib/i18n';

export interface GroupRowProps {
  room: RoomView;
  active: boolean;
  onOpen: () => void;
  /** Given: the group is a large tile with its bots' characters and the name under them. Absent: a row. */
  avatars?: ReadonlyMap<string, AvatarId>;
  /** Right-click (or the menu key): the page opens the group's menu here. Absent: no app menu. */
  onMenu?: (x: number, y: number) => void;
}

export function GroupRow({ room, active, onOpen, avatars, onMenu }: GroupRowProps) {
  const onContextMenu = onMenu
    ? (e: MouseEvent<HTMLButtonElement>) => {
        e.preventDefault();
        onMenu(e.clientX, e.clientY);
      }
    : undefined;
  const ids = room.bots.map((bot) => bot.id);
  const classes = ['ck-row', 'ck-potato-conv', 'ck-potato-grouprow', active && 'is-active', room.unread > 0 && 'is-unread'];
  if (avatars) {
    return (
      <button type="button" className={`ck-potato-tile ck-potato-conv ck-potato-grouprow${active ? ' is-active' : ''}`} aria-pressed={active} title={room.name} onClick={onOpen} onContextMenu={onContextMenu} data-room-id={room.id}>
        <span className="ck-potato-tile-face ck-potato-tile-face--group" aria-hidden="true">
          <CharacterCluster ids={ids} size={50} />
          {room.unread > 0 && <span className="ck-potato-dot ck-potato-dot--corner" />}
        </span>
        <span className="ck-potato-tile-name ck-row-title">{room.name}</span>
        {room.unread > 0 && <span className="ck-potato-sr">{t('{n} unread', { n: room.unread })}</span>}
      </button>
    );
  }
  return (
    <button type="button" className={classes.filter(Boolean).join(' ')} aria-pressed={active} onClick={onOpen} onContextMenu={onContextMenu} data-room-id={room.id}>
      <span className="ck-potato-conv-face ck-potato-grouprow-faces" aria-hidden="true">
        <CharacterCluster ids={ids} size={36} />
      </span>
      <span className="ck-potato-conv-main">
        <span className="ck-potato-conv-top">
          <span className="ck-row-title">{room.name}</span>
        </span>
        <span className="ck-potato-conv-bottom">
          <span className="ck-potato-last">{ROOM_COPY.botsCount(room.bots.length)}</span>
          {room.unread > 0 && <span className="ck-potato-dot" role="img" aria-label={t('{n} unread', { n: room.unread })} />}
        </span>
      </span>
    </button>
  );
}
