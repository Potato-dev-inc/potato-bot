// "Delete <name> forever?": one confirm sheet for a bot, a group, or an item in Recently deleted. Cancel or Delete. The
// delete itself is the caller's `onConfirm`; a failure is shown here and the sheet stays open.
import { useId, useState } from 'react';
import { t } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import { Sheet } from '../Sheet';

export const FOREVER_COPY = {
  title: (name: string) => t('Delete {name} forever?', { name }),
  bot: "Its chats, memory, routines, skills and files are removed. This can't be undone.",
  room: 'The group chat is removed. Its bots stay.',
  trash: "It is removed for good. This can't be undone.",
  cancel: 'Cancel',
  delete: 'Delete',
};

export function DeleteForeverSheet({ name, body, failed, onCancel, onConfirm }: { name: string; body: string; failed: string; onCancel: () => void; onConfirm: () => Promise<void> }) {
  const titleId = useId();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const confirm = () => {
    setBusy(true);
    setError(null);
    onConfirm().catch((e: unknown) => {
      setError(plainError(e, failed));
      setBusy(false);
    });
  };
  return (
    <Sheet labelledBy={titleId} onClose={busy ? undefined : onCancel}>
      <h2 id={titleId} className="ck-potato-adv-sheet-title">
        {FOREVER_COPY.title(name)}
      </h2>
      <p className="ck-sub">{t(body)}</p>
      {error && (
        <p className="ck-potato-adv-error" role="alert">
          {error}
        </p>
      )}
      <div className="ck-potato-adv-actions">
        <button type="button" className="ck-btn ck-btn--secondary" disabled={busy} onClick={onCancel}>
          {t(FOREVER_COPY.cancel)}
        </button>
        <button type="button" className="ck-btn ck-btn--primary" disabled={busy} onClick={confirm}>
          {t(FOREVER_COPY.delete)}
        </button>
      </div>
    </Sheet>
  );
}
