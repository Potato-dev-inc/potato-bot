// Memory of one bot: the notes it keeps (its journal, diary and notes), newest first. A row opens its text. Delete
// removes the note at once and shows "Note deleted. Undo" for 10 s; the note waits in Recently deleted for 7 days.
// The paths come from the list; the Rust side checks them again.
import { useEffect, useRef, useState } from 'react';
import { localized, t } from '../../../lib/i18n';
import { formatWhen, plainError } from '../../../lib/potato';
import { noteTitle, tauriMemoryTransport, type MemoryNote, type MemoryTransport } from '../../../lib/potato-memory';
import { tauriTrashTransport, type TrashTransport } from '../../../lib/potato-trash';
import { PanelSection } from './ui/PanelSection';
import { UndoToast } from './UndoToast';

export const MEMORY_COPY = localized({
  title: 'Memory',
  empty: 'Nothing remembered yet. Chat for a while and notes show up here.',
  loading: 'Loading…',
  loadFailed: 'Could not load the notes.',
  readFailed: 'Could not open this note.',
  deleteFailed: 'Could not delete this note.',
  undoFailed: 'Could not bring the note back.',
  delete: 'Delete',
  deleted: 'Note deleted.',
  forgetAll: 'Forget all',
  forgetAsk: (count: number) => t('Delete all {count} notes? They stay in Recently deleted for 7 days.', { count }),
  forgetYes: 'Yes, forget all',
  keep: 'Keep them',
  forgot: (count: number) => t('Forgot {count} notes. Find them in Recently deleted.', { count }),
  showMore: (count: number) => t('Show all {count}', { count }),
  kind: { journal: 'Journal', diary: 'Diary', nodes: 'Note' } as Record<string, string>,
});

/** The notes shown at first; "Show all" opens the rest. */
export const NOTES_SHOWN_AT_FIRST = 10;

/** `2 KB`, `120 B`: a short size for the row. */
export function noteSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  return `${Math.round(bytes / 1024)} KB`;
}

export interface MemoryListProps {
  botId: string;
  transport?: MemoryTransport;
  trash?: TrashTransport;
  /** False while the panel's tab is hidden. The tab stays mounted, so the list reads again when it shows. */
  active?: boolean;
}

export function MemoryList({ botId, transport = tauriMemoryTransport, trash = tauriTrashTransport, active = true }: MemoryListProps) {
  const [notes, setNotes] = useState<MemoryNote[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [openPath, setOpenPath] = useState<string | null>(null);
  const [text, setText] = useState<{ path: string; body: string } | null>(null);
  const [busy, setBusy] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const [undo, setUndo] = useState<{ trashId: string } | null>(null);
  const [asking, setAsking] = useState(false);
  const [forgot, setForgot] = useState<number | null>(null);

  useEffect(() => {
    let live = true;
    setNotes(null);
    setError(null);
    setOpenPath(null);
    setText(null);
    setShowAll(false);
    setUndo(null);
    setAsking(false);
    setForgot(null);
    transport
      .list(botId)
      .then((list) => live && setNotes(list))
      .catch((err) => live && setError(plainError(err, MEMORY_COPY.loadFailed)));
    return () => {
      live = false;
    };
  }, [botId, transport]);

  const wasActive = useRef(active);
  useEffect(() => {
    const shown = active && !wasActive.current;
    wasActive.current = active;
    if (shown) void transport.list(botId).then(setNotes, () => undefined);
  }, [active, botId, transport]);

  const open = async (path: string) => {
    if (openPath === path) {
      setOpenPath(null);
      return;
    }
    setOpenPath(path);
    setError(null);
    setText(null);
    try {
      setText({ path, body: await transport.read(botId, path) });
    } catch (err) {
      setError(plainError(err, MEMORY_COPY.readFailed));
    }
  };

  const remove = async (path: string) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      const trashId = await transport.remove(botId, path);
      setNotes((list) => (list ?? []).filter((n) => n.path !== path));
      setOpenPath(null);
      setText(null);
      setUndo({ trashId });
    } catch (err) {
      setError(plainError(err, MEMORY_COPY.deleteFailed));
    } finally {
      setBusy(false);
    }
  };

  // Every note goes to Recently deleted one by one (7 days), so nothing is lost for good by one click.
  const forgetAll = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    setAsking(false);
    let gone = 0;
    try {
      for (const note of notes ?? []) {
        await transport.remove(botId, note.path);
        gone += 1;
      }
    } catch (err) {
      setError(plainError(err, MEMORY_COPY.deleteFailed));
    }
    setNotes(await transport.list(botId).catch(() => []));
    setOpenPath(null);
    setText(null);
    setForgot(gone || null);
    setBusy(false);
  };

  const undoRemove = async () => {
    if (!undo) return;
    const { trashId } = undo;
    setUndo(null);
    try {
      await trash.restore(trashId);
      setNotes(await transport.list(botId));
    } catch (err) {
      setError(plainError(err, MEMORY_COPY.undoFailed));
    }
  };

  const all = notes ?? [];
  const shown = showAll ? all : all.slice(0, NOTES_SHOWN_AT_FIRST);

  return (
    <PanelSection id="ck-potato-memory" title={MEMORY_COPY.title}>
      {notes === null && !error && <p className="ck-loading ck-sub ck-potato-psec-hint">{MEMORY_COPY.loading}</p>}
      {notes !== null && all.length === 0 && <p className="ck-sub ck-potato-psec-hint">{MEMORY_COPY.empty}</p>}
      {shown.length > 0 && (
        <ul className="ck-potato-notes">
          {shown.map((note) => {
            const expanded = openPath === note.path;
            const folder = note.path.split('/')[0];
            return (
              <li key={note.path} className="ck-potato-note-row">
                <button
                  type="button"
                  className="ck-potato-memory-open"
                  aria-expanded={expanded}
                  onClick={() => void open(note.path)}
                >
                  <span className="ck-potato-memory-title" title={note.path}>{noteTitle(note.path)}</span>
                  <span className="ck-sub">
                    {t(MEMORY_COPY.kind[folder] ?? 'Note')} · {formatWhen(note.modifiedMs, Date.now())} · {noteSize(note.bytes)}
                  </span>
                </button>
                {expanded && (
                  <div className="ck-potato-note-body">
                    {text && text.path === note.path ? <pre className="ck-potato-note-text">{text.body}</pre> : <p className="ck-loading ck-sub">{MEMORY_COPY.loading}</p>}
                    <div className="ck-potato-note-actions">
                      <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => void remove(note.path)}>
                        {MEMORY_COPY.delete}
                      </button>
                    </div>
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {!showAll && all.length > NOTES_SHOWN_AT_FIRST && (
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm ck-potato-show-more" onClick={() => setShowAll(true)}>
          {MEMORY_COPY.showMore(all.length)}
        </button>
      )}
      {all.length > 0 && !asking && (
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm ck-potato-show-more" disabled={busy} onClick={() => setAsking(true)}>
          {MEMORY_COPY.forgetAll}
        </button>
      )}
      {asking && (
        <div className="ck-potato-note-actions" role="group" aria-label={MEMORY_COPY.forgetAll}>
          <p className="ck-sub">{MEMORY_COPY.forgetAsk(all.length)}</p>
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => void forgetAll()}>
            {MEMORY_COPY.forgetYes}
          </button>
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={() => setAsking(false)}>
            {MEMORY_COPY.keep}
          </button>
        </div>
      )}
      {forgot !== null && (
        <p className="ck-sub" role="status">
          {MEMORY_COPY.forgot(forgot)}
        </p>
      )}
      {undo && <UndoToast message={MEMORY_COPY.deleted} onUndo={() => void undoRemove()} onExpire={() => setUndo(null)} />}
      {error && (
        <p className="ck-sub ck-potato-psec-error" role="alert">
          {error}
        </p>
      )}
    </PanelSection>
  );
}
