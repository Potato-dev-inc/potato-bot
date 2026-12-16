// The sidebar's Spaces row (Labs `spaces_enabled`). Rendered only when the flag is on; off, it is not in the page at all.
import { t } from '../../lib/i18n';

export function PeopleIcon({ size = 16 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <circle cx="5.5" cy="6" r="2.25" />
      <circle cx="11" cy="6.75" r="1.75" />
      <path d="M1.75 13c.4-2 1.9-3 3.75-3s3.35 1 3.75 3M10.5 10.25c1.9-.2 3.3.75 3.75 2.75" />
    </svg>
  );
}

export function SpacesRow({ enabled, open, onOpen }: { enabled: boolean; open: boolean; onOpen: () => void }) {
  if (!enabled) return null;
  return (
    <button
      type="button"
      className={`ck-row ck-row--flat${open ? ' is-active' : ''}`}
      aria-current={open ? 'page' : undefined}
      onClick={onOpen}
    >
      <span className="ck-row-glyph ck-row-glyph--icon" aria-hidden="true"><PeopleIcon /></span>
      <span className="ck-row-main">
        <span className="ck-row-title">{t('Spaces')}</span>
      </span>
    </button>
  );
}
