// The keyboard shortcuts of the Potato page, in one small sheet (Ctrl+/ or ?, or "Keyboard shortcuts" in Ctrl+K).
import { useId } from 'react';
import { t } from '../../../lib/i18n';
import { SHORTCUTS } from '../../../lib/potato-palette';
import { Sheet } from '../Sheet';

export function ShortcutsSheet({ onClose }: { onClose: () => void }) {
  const titleId = useId();
  return (
    <Sheet role="dialog" labelledBy={titleId} onClose={onClose} className="ck-potato-shortcuts">
      <h2 id={titleId} className="ck-potato-adv-sheet-title">
        {t('Keyboard shortcuts')}
      </h2>
      <dl className="ck-potato-shortcuts-list">
        {SHORTCUTS.map(([keys, what]) => (
          <div key={keys}>
            <dt>
              <kbd>{keys}</kbd>
            </dt>
            <dd>{t(what)}</dd>
          </div>
        ))}
      </dl>
      <div className="ck-potato-adv-actions">
        <button type="button" className="ck-btn ck-btn--secondary" onClick={onClose}>
          {t('Close')}
        </button>
      </div>
    </Sheet>
  );
}
