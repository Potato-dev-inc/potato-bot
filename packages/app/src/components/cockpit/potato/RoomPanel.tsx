// The right panel of a group chat: the faces of its bots, its name, and two quiet tabs. Details says how the group
// listens and what you wrote for it; Members lists its bots, and a click opens that bot's own chat. It only shows:
// changing the group stays in the "..." menu of the group's header.
import { useState } from 'react';
import type { AvatarId } from '../../../lib/companion';
import { ROOM_COPY, type RoomView } from '../../../lib/potato-rooms';
import { CharacterCluster, PotatoCharacter } from './PotatoCharacter';
import { SegTabs } from '../SegTabs';
import { Glyph } from './ui/Glyph';
import '../../../styles/cockpit-potato-panel.css';
import { t } from '../../../lib/i18n';

export interface RoomPanelProps {
  room: RoomView;
  avatars: ReadonlyMap<string, AvatarId>;
  onClose: () => void;
  onOpenBot: (botId: string) => void;
}

type Tab = 'details' | 'members';
const TABS: Tab[] = ['details', 'members'];

export function RoomPanel({ room, onClose, onOpenBot }: RoomPanelProps) {
  const [tab, setTab] = useState<Tab>('details');
  const off = room.offBots ?? [];
  return (
    <div className="ck-potato-botpanel ck-potato-roompanel">
      <header className="ck-potato-panel-head">
        <span className="ck-potato-tile-face ck-potato-tile-face--group" aria-hidden="true">
          <CharacterCluster ids={room.bots.map((bot) => bot.id)} size={62} />
        </span>
        <h2 className="ck-potato-panel-title">{room.name}</h2>
        <button type="button" className="ck-icon-btn" aria-label={ROOM_COPY.panelClose} title={ROOM_COPY.panelClose} onClick={onClose}>
          <Glyph name="close" />
        </button>
      </header>
      <div className="ck-potato-panel-tabs">
        <SegTabs options={TABS.map((id) => ({ id, label: ROOM_COPY[id] }))} value={tab} onChange={setTab} label={room.name} small />
      </div>
      <div className="ck-scroll ck-potato-panel-body">
        {tab === 'details' ? (
          <div className="ck-potato-tabpanel" role="tabpanel" aria-label={ROOM_COPY.details}>
            <p className="ck-sub ck-potato-roompanel-note">
              {ROOM_COPY.botsCount(room.bots.length)}. {room.mode === 'mentions' ? ROOM_COPY.modeMentions : ROOM_COPY.modeListen}
            </p>
            <p className="ck-sub ck-potato-roompanel-label">{ROOM_COPY.instructions}</p>
            {room.instructions ? (
              <p className="ck-potato-roompanel-card">{room.instructions}</p>
            ) : (
              <p className="ck-sub ck-potato-panel-empty">{ROOM_COPY.noInstructions}</p>
            )}
            {room.folderPath && (
              <>
                <p className="ck-sub ck-potato-roompanel-label">{ROOM_COPY.folder}</p>
                <p className="ck-sub ck-potato-roompanel-card">{room.folderPath}</p>
              </>
            )}
          </div>
        ) : (
          <ul className="ck-potato-tabpanel ck-potato-roompanel-members" role="tabpanel" aria-label={ROOM_COPY.members}>
            {room.bots.length === 0 && <li className="ck-sub ck-potato-panel-empty">{ROOM_COPY.noBots}</li>}
            {room.bots.map((bot) => (
              <li key={bot.id}>
                <button type="button" className="ck-row ck-potato-roompanel-member" onClick={() => onOpenBot(bot.id)}>
                  <span className="ck-potato-conv-face">
                    <PotatoCharacter id={bot.id} size={34} />
                  </span>
                  <span className="ck-row-title">{bot.name}</span>
                  {off.includes(bot.id) && <span className="ck-potato-tag">{t('Off')}</span>}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}
