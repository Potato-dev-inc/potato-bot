// One notebook section (To do, Dates, People, Notes): the lines, Edit / Remove, and a small add form.
// Every line shows its source in small grey; a guessed line wears a "guess" tag. Session `life-pc`.
import { useState, type FormEvent } from 'react';
import { t } from '../../../lib/i18n';
import type { LifeSection } from '../../../lib/potato-life';
import { sourceText } from '../../../lib/potato-life-screen';

export interface FieldDef {
  key: string;
  label: string;
  type?: 'date';
  /** The first field is the one a line is shown by and the add form needs. */
}
export interface LineItem {
  id: string;
  source?: string;
  guess?: boolean;
  done?: boolean;
  [k: string]: unknown;
}

export const SECTION_FIELDS: Record<'todos' | 'dates' | 'people' | 'notes', FieldDef[]> = {
  todos: [{ key: 'text', label: 'To-do' }, { key: 'due', label: 'Due', type: 'date' }],
  dates: [{ key: 'date', label: 'Date', type: 'date' }, { key: 'text', label: 'What' }],
  people: [{ key: 'name', label: 'Name' }, { key: 'note', label: 'Note' }, { key: 'waitingFor', label: 'Waiting for' }],
  notes: [{ key: 'text', label: 'Note' }],
};

function Form({ fields, initial, submit, cancel, busy }: { fields: FieldDef[]; initial: Record<string, unknown>; submit: (v: Record<string, string>) => void; cancel: () => void; busy: boolean }) {
  const [v, setV] = useState<Record<string, string>>(() => Object.fromEntries(fields.map((f) => [f.key, String(initial[f.key] ?? '')])));
  const required = fields.find((f) => f.type !== 'date') ?? fields[0];
  const go = (e: FormEvent) => {
    e.preventDefault();
    if (!v[required.key]?.trim() || busy) return;
    submit(v);
  };
  return (
    <form className="ck-life-form" onSubmit={go} onKeyDown={(e) => e.key === 'Escape' && cancel()}>
      {fields.map((f, i) => (
        <input key={f.key} className="ck-life-input" type={f.type ?? 'text'} maxLength={300} aria-label={t(f.label)} placeholder={f.type ? undefined : t(f.label)} autoFocus={i === 0} value={v[f.key]} onChange={(e) => setV({ ...v, [f.key]: e.target.value })} />
      ))}
      <span className="ck-life-actions">
        <button type="submit" className="ck-potato-routine-btn" disabled={busy || !v[required.key]?.trim()}>{t('Save')}</button>
        <button type="button" className="ck-potato-routine-btn" onClick={cancel}>{t('Cancel')}</button>
      </span>
    </form>
  );
}

export function LifeSectionView({ section, title, items, busy, onAdd, onEdit, onRemove, onTick }: {
  section: 'todos' | 'dates' | 'people' | 'notes';
  title: string;
  items: readonly { id: string }[];
  busy: boolean;
  onAdd: (section: LifeSection, fields: Record<string, string>) => void;
  onEdit: (section: LifeSection, id: string, fields: Record<string, string>) => void;
  onRemove: (section: LifeSection, id: string) => void;
  onTick?: (id: string, done: boolean) => void;
}) {
  const [editing, setEditing] = useState<string | 'new' | null>(null);
  const fields = SECTION_FIELDS[section];
  const headline = (it: LineItem) => String(it[section === 'people' ? 'name' : 'text'] ?? '');
  const extra = (it: LineItem) => {
    if (section === 'todos' && it.due) return t('due {date}', { date: String(it.due) });
    if (section === 'dates') return String(it.date ?? '');
    if (section === 'people') return [it.note, it.waitingFor ? t('Waiting for: {thing}', { thing: String(it.waitingFor) }) : ''].filter(Boolean).join(' · ');
    return '';
  };
  return (
    <section className="ck-life-section" aria-label={title}>
      <div className="ck-potato-routines-head">
        <span className="ck-potato-routines-title">{title}</span>
        {editing !== 'new' ? <button type="button" className="ck-potato-routine-btn" onClick={() => setEditing('new')}>{t('Add')}</button> : null}
      </div>
      {editing === 'new' ? <Form fields={fields} initial={{}} busy={busy} cancel={() => setEditing(null)} submit={(v) => { onAdd(section, v); setEditing(null); }} /> : null}
      {items.length === 0 && editing !== 'new' ? <p className="ck-sub">{t('Nothing here yet.')}</p> : null}
      <ul className="ck-life-list">
        {(items as readonly LineItem[]).map((it) => editing === it.id ? (
          <li key={it.id}><Form fields={fields} initial={it} busy={busy} cancel={() => setEditing(null)} submit={(v) => { onEdit(section, it.id, v); setEditing(null); }} /></li>
        ) : (
          <li key={it.id} className="ck-life-line" data-done={it.done ? 'true' : undefined}>
            {onTick ? <input type="checkbox" aria-label={headline(it)} checked={!!it.done} disabled={busy} onChange={(e) => onTick(it.id, e.target.checked)} /> : null}
            <span className="ck-life-body">
              <span className="ck-life-text">
                {headline(it)}
                {it.guess ? <span className="ck-life-guess" title={t("The bot guessed this. Edit or remove it if it's wrong.")}>{t('guess')}</span> : null}
              </span>
              {extra(it) ? <span className="ck-potato-routine-line">{extra(it)}</span> : null}
              {it.source ? <span className="ck-potato-routine-line">{t('From {source}', { source: sourceText(String(it.source)) })}</span> : null}
            </span>
            <span className="ck-life-actions">
              <button type="button" className="ck-potato-routine-btn" aria-label={`${t('Edit')} ${headline(it)}`} disabled={busy} onClick={() => setEditing(it.id)}>{t('Edit')}</button>
              <button type="button" className="ck-potato-routine-btn" aria-label={`${t('Remove')} ${headline(it)}`} disabled={busy} onClick={() => onRemove(section, it.id)}>{t('Remove')}</button>
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}
