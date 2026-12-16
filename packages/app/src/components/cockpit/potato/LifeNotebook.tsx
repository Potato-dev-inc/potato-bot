// One notebook: what matters now first (summary, to-dos, dates), then people and notes. Every change goes to the bot's
// file at once; "Undo last change" takes back the last one. Session `life-pc`.
import { useEffect, useState } from 'react';
import { plainError } from '../../../lib/potato';
import { t } from '../../../lib/i18n';
import type { LifeNotebook as Notebook, LifeSection } from '../../../lib/potato-life';
import { onLifeChanged, type LifeTransport } from '../../../lib/potato-life-screen';
import { LifeSectionView } from './LifeSections';

export function LifeNotebookView({ bot, id, transport, onBack, onArchived }: { bot: string; id: string; transport: LifeTransport; onBack: () => void; onArchived: (id: string) => void }) {
  const [nb, setNb] = useState<Notebook | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [canUndo, setCanUndo] = useState(true); // the last change may be the bot's, made in chat
  const [renaming, setRenaming] = useState(false);
  const [editSummary, setEditSummary] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    setNb(null);
    setError(null);
    setCanUndo(true);
    const read = () => transport.get(bot, id).then((n) => live && setNb(n), (e: unknown) => live && setError(plainError(e, t("Couldn't open this notebook."))));
    void read();
    const off = onLifeChanged(transport, bot, () => void read());
    return () => { live = false; off(); };
  }, [bot, id, transport]);

  const send = (call: () => Promise<Notebook>) => {
    setBusy(true);
    setError(null);
    return call().then(
      (n) => { setNb(n); setCanUndo(true); setBusy(false); return n; },
      (e: unknown) => { if (String(e).includes('NOTHING_TO_UNDO')) setCanUndo(false); setError(plainError(e, t("Couldn't save that change."))); setBusy(false); return null; },
    );
  };
  const apply = (op: Parameters<LifeTransport['apply']>[2]) => send(() => transport.apply(bot, id, op));
  const add = (section: LifeSection, f: Record<string, string>) => {
    void apply({ op: 'add', section, fields: f }); // the app itself writes the source and a note's day
  };

  if (!nb) {
    return (
      <div className="ck-life-view">
        <button type="button" className="ck-life-back" onClick={onBack}>{t('← All notebooks')}</button>
        {error ? <p role="alert" className="ck-potato-routine-error">{error}</p> : <p className="ck-loading ck-sub">{t('Opening notebook…')}</p>}
      </div>
    );
  }
  const archived = nb.status === 'archived';
  return (
    <div className="ck-life-view">
      <button type="button" className="ck-life-back" onClick={onBack}>{t('← All notebooks')}</button>
      {renaming ? (
        <form className="ck-life-form" onSubmit={(e) => { e.preventDefault(); const v = new FormData(e.currentTarget).get('title') as string; if (v.trim()) void apply({ op: 'set_title', fields: { text: v.trim() } }); setRenaming(false); }} onKeyDown={(e) => e.key === 'Escape' && setRenaming(false)}>
          <input name="title" className="ck-life-input" aria-label={t('Title')} defaultValue={nb.title} autoFocus />
          <button type="submit" className="ck-potato-routine-btn">{t('Save')}</button>
        </form>
      ) : (
        <h3 className="ck-life-title"><button type="button" className="ck-life-titlebtn" title={t('Click to rename')} onClick={() => setRenaming(true)}>{nb.title}</button></h3>
      )}
      {error ? <p role="alert" className="ck-potato-routine-error">{error}</p> : null}
      <section className="ck-life-section" aria-label={t('Summary')}>
        <div className="ck-potato-routines-head">
          <span className="ck-potato-routines-title">{t('Summary')}</span>
          {editSummary === null ? <button type="button" className="ck-potato-routine-btn" onClick={() => setEditSummary(nb.summary)}>{t('Edit')}</button> : null}
        </div>
        {editSummary === null ? (
          <p className="ck-sub">{nb.summary || t('No summary yet.')}</p>
        ) : (
          <form className="ck-life-form" onSubmit={(e) => { e.preventDefault(); void apply({ op: 'set_summary', fields: { text: editSummary } }); setEditSummary(null); }} onKeyDown={(e) => e.key === 'Escape' && setEditSummary(null)}>
            <textarea className="ck-life-input" rows={3} aria-label={t('Summary')} value={editSummary} autoFocus onChange={(e) => setEditSummary(e.target.value)} />
            <span className="ck-life-actions">
              <button type="submit" className="ck-potato-routine-btn">{t('Save')}</button>
              <button type="button" className="ck-potato-routine-btn" onClick={() => setEditSummary(null)}>{t('Cancel')}</button>
            </span>
          </form>
        )}
      </section>
      <LifeSectionView section="todos" title={t('To do')} items={nb.todos} busy={busy} onAdd={add} onEdit={(s, i, f) => void apply({ op: 'edit', section: s, id: i, fields: f })} onRemove={(s, i) => void apply({ op: 'remove', section: s, id: i })} onTick={(i, done) => void apply({ op: 'set_done', id: i, fields: { done } })} />
      <LifeSectionView section="dates" title={t('Dates')} items={nb.dates} busy={busy} onAdd={add} onEdit={(s, i, f) => void apply({ op: 'edit', section: s, id: i, fields: f })} onRemove={(s, i) => void apply({ op: 'remove', section: s, id: i })} />
      <LifeSectionView section="people" title={t('People')} items={nb.people} busy={busy} onAdd={add} onEdit={(s, i, f) => void apply({ op: 'edit', section: s, id: i, fields: f })} onRemove={(s, i) => void apply({ op: 'remove', section: s, id: i })} />
      <LifeSectionView section="notes" title={t('Other notes')} items={nb.notes} busy={busy} onAdd={add} onEdit={(s, i, f) => void apply({ op: 'edit', section: s, id: i, fields: f })} onRemove={(s, i) => void apply({ op: 'remove', section: s, id: i })} />
      <div className="ck-life-foot">
        <button type="button" className="ck-potato-routine-btn" disabled={busy || !canUndo} onClick={() => void send(() => transport.undo(bot, id))}>{t('Undo last change')}</button>
        {archived ? (
          <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => void apply({ op: 'restore' })}>{t('Bring back')}</button>
        ) : (
          <button type="button" className="ck-potato-routine-btn" disabled={busy} onClick={() => void send(() => transport.apply(bot, id, { op: 'archive' })).then((n) => n && onArchived(id))}>{t('Archive')}</button>
        )}
      </div>
    </div>
  );
}
