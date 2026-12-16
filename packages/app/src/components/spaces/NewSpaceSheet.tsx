// Spaces (Labs `spaces_enabled`): the New space sheet. The name is the only field.
import { useId, useState } from 'react';
import { Sheet } from '../cockpit/Sheet';
import { t } from '../../lib/i18n';

export interface NewSpaceSheetProps {
  /** Returns the new space id, or null when it failed (the page shows `error`). */
  onCreate: (name: string) => Promise<string | null>;
  error: string | null;
  onClose: () => void;
}

export function NewSpaceSheet({ onCreate, error, onClose }: NewSpaceSheetProps) {
  const titleId = useId();
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const ready = !busy && name.trim() !== '';
  const create = async () => {
    setBusy(true);
    const id = await onCreate(name.trim());
    setBusy(false);
    if (id) onClose();
  };
  return (
    <Sheet labelledBy={titleId} role="dialog" onClose={busy ? undefined : onClose} className="ck-spaces-sheet">
      <h2 id={titleId} className="ck-spaces-sheet-title">
        {t('New space')}
      </h2>
      <div className="ck-spaces-sheet-scroll">
        <label className="ck-spaces-field">
          <span>{t('Name')}</span>
          <input value={name} maxLength={40} placeholder={t('Book club')} onChange={(e) => setName(e.target.value)} onKeyDown={(e) => { if (e.key === 'Enter' && ready) void create(); }} />
          <small className="ck-spaces-hint">{t('You can change it later.')}</small>
        </label>
      </div>
      {error && (
        <p className="ck-spaces-sheet-status is-error" role="alert">
          {error}
        </p>
      )}
      <div className="ck-sheet-actions">
        <button type="button" className="ck-btn ck-btn--secondary" onClick={onClose} disabled={busy}>
          {t('Cancel')}
        </button>
        <button
          type="button"
          className="ck-btn ck-btn--primary"
          disabled={!ready}
          onClick={() => void create()}
        >
          {t('Create')}
        </button>
      </div>
    </Sheet>
  );
}
