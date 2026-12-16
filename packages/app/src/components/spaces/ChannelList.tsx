import type { SpaceChannel } from '../../lib/spaces';
import { t } from '../../lib/i18n';

export interface ChannelListProps {
  channels: SpaceChannel[];
  selected: string | null;
  isOwner: boolean;
  onSelect: (id: string) => void;
  onNew: () => void;
}

/** The channel column: active channels with unread counts. The owner gets `New channel`. */
export function ChannelList({ channels, selected, isOwner, onSelect, onNew }: ChannelListProps) {
  const active = channels.filter((c) => !c.archived);
  const full = active.length >= 20;
  return (
    <nav className="ck-spaces-channels" aria-label={t('Channels')}>
      <h2 className="ck-spaces-group-title">{t('Channels')}</h2>
      <ul>
        {active.map((c) => (
          <li key={c.id}>
            <button
              type="button"
              className={`ck-spaces-channel${c.id === selected ? ' is-active' : ''}${c.unread > 0 ? ' is-unread' : ''}`}
              aria-current={c.id === selected ? 'page' : undefined}
              onClick={() => onSelect(c.id)}
            >
              <span># {c.name}</span>
              {c.unread > 0 && (
                <span className="ck-spaces-badge" aria-label={t('{n} unread', { n: c.unread })}>
                  {c.unread}
                </span>
              )}
            </button>
          </li>
        ))}
      </ul>
      {isOwner && (
        <button
          type="button"
          className="ck-spaces-quiet"
          disabled={full}
          title={full ? t('This space has 20 channels. Archive one first.') : undefined}
          onClick={onNew}
        >
          {t('New channel')}
        </button>
      )}
    </nav>
  );
}
