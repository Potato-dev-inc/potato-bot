import type { SpaceSummary } from '../../lib/spaces';
import { t } from '../../lib/i18n';

export interface SpaceListProps {
  spaces: SpaceSummary[];
  selected: string | null;
  onSelect: (id: string) => void;
  onNew: () => void;
  onJoin: () => void;
}

/** The rail, in the Potato list's shape: one row per space (name, one status line, unread count), the two ways in kept quiet below. */
export function SpaceList({ spaces, selected, onSelect, onNew, onJoin }: SpaceListProps) {
  return (
    <nav className="ck-spaces-rail" aria-label={t('Spaces')}>
      <ul>
        {spaces.map((s) => (
          <li key={s.id}>
            <button
              type="button"
              className={`ck-spaces-rail-item${s.id === selected ? ' is-active' : ''}${s.unread > 0 ? ' is-unread' : ''}`}
              aria-current={s.id === selected ? 'page' : undefined}
              onClick={() => onSelect(s.id)}
            >
              <span className="ck-spaces-rail-name">{s.name}</span>
              {s.unread > 0 && (
                <span className="ck-spaces-badge" aria-label={t('{n} unread', { n: s.unread })}>
                  {s.unread}
                </span>
              )}
              <span className="ck-spaces-rail-sub">{s.online > 0 ? t('{n} online', { n: s.online }) : t('No one online')}</span>
            </button>
          </li>
        ))}
      </ul>
      <div className="ck-spaces-rail-actions">
        <button type="button" className="ck-spaces-quiet" onClick={onNew}>
          {t('New space')}
        </button>
        <button type="button" className="ck-spaces-quiet" onClick={onJoin}>
          {t('Join a space')}
        </button>
      </div>
    </nav>
  );
}
