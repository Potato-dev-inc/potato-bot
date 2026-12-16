// The side panel: edits one step (or, with nothing selected, the front of the file). It only edits the graph; Rust checks it.
import { useState } from 'react';
import { t } from '../../../../lib/i18n';
import type { Graph, GraphArrow, GraphError, GraphNode } from '../../../../lib/potato-workflows';
import { kindWords } from './CanvasSvg';
import { KINDS, removeArrow, renameNode, setArrow, setFront, setNode } from './graph-edit';

interface Props {
  graph: Graph;
  selected: string | null;
  errors: GraphError[];
  children: string[];
  onChange: (g: Graph, selected?: string | null) => void;
  onDelete: (name: string) => void;
}

const words = (v: string) => v.split(';').map((s) => s.trim()).filter(Boolean);

/** A list typed as text with ';' between items. It keeps what was typed (a trailing space or ';' stays) and sends the items on. */
function ListField({ label, value, onItems }: { label: string; value: string[]; onItems: (v: string[]) => void }) {
  const [raw, setRaw] = useState(value.join('; '));
  return <label className="wfc-field">{label}<input value={raw} onChange={(e) => { setRaw(e.target.value); onItems(words(e.target.value)); }} /></label>;
}
const num = (v: string) => (v.trim() === '' ? null : Math.max(0, Math.floor(Number(v)) || 0));

function ArrowRow({ g, node, index, a, onChange }: { g: Graph; node: GraphNode; index: number; a: GraphArrow; onChange: Props['onChange'] }) {
  const set = (patch: Partial<GraphArrow>) => onChange(setArrow(g, node.name, index, { ...a, ...patch }));
  return (
    <li className="wfc-arrow-row">
      <input aria-label={t('Arrow label')} value={a.label} onChange={(e) => set({ label: e.target.value })} />
      <span aria-hidden="true">→</span>
      <select aria-label={t('Arrow goes to')} value={a.target} onChange={(e) => set({ target: e.target.value })}>
        {!g.nodes.some((n) => n.name === a.target) ? <option value={a.target}>{a.target}</option> : null}
        {g.nodes.map((n) => <option key={n.name} value={n.name}>{n.name}</option>)}
      </select>
      <label className="wfc-check">
        <input type="checkbox" checked={!!a.limit} onChange={(e) => set({ limit: e.target.checked ? { max: 2, then: g.nodes.find((n) => n.name !== a.target && n.name !== node.name)?.name ?? a.target } : null })} />
        {t('at most')}
      </label>
      {a.limit ? (
        <>
          <input className="wfc-num" type="number" min={1} max={10} aria-label={t('At most how many times')} value={a.limit.max} onChange={(e) => set({ limit: { ...a.limit!, max: Math.max(1, Math.min(10, Number(e.target.value) || 1)) } })} />
          <span>{t('then')}</span>
          <select aria-label={t('Then go to')} value={a.limit.then} onChange={(e) => set({ limit: { ...a.limit!, then: e.target.value } })}>
            {g.nodes.map((n) => <option key={n.name} value={n.name}>{n.name}</option>)}
          </select>
        </>
      ) : null}
      <button type="button" className="wfc-mini" onClick={() => onChange(removeArrow(g, node.name, index))}>{t('Remove arrow')}</button>
    </li>
  );
}

function FrontPanel({ graph: g, onChange }: Pick<Props, 'graph' | 'onChange'>) {
  const f = g.front;
  const lim = (label: string, key: 'runsPerDay' | 'nodesPerRun' | 'aiCallsPerRun' | 'computerMinutesPerRun' | 'centsPerRun') => (
    <label className="wfc-field">{label}<input type="number" min={0} value={f[key] ?? ''} onChange={(e) => onChange(setFront(g, { [key]: num(e.target.value) }))} /></label>
  );
  return (
    <div className="wfc-panel-body">
      <h3>{t('The whole workflow')}</h3>
      <label className="wfc-field">{t('Name')}<input value={f.name} onChange={(e) => onChange(setFront(g, { name: e.target.value }))} /></label>
      <ListField label={t('Starts (separate with ;)')} value={f.starts} onItems={(v) => onChange(setFront(g, { starts: v }))} />
      <ListField label={t('Sites it may open (separate with ;)')} value={f.sites} onItems={(v) => onChange(setFront(g, { sites: v }))} />
      {lim(t('Runs a day'), 'runsPerDay')}
      {lim(t('Steps a run'), 'nodesPerRun')}
      {lim(t('AI calls a run'), 'aiCallsPerRun')}
      {lim(t('Computer minutes a run'), 'computerMinutesPerRun')}
      {lim(t('Cents a run (optional)'), 'centsPerRun')}
      <label className="wfc-check"><input type="checkbox" checked={f.skippedCheckFails} onChange={(e) => onChange(setFront(g, { skippedCheckFails: e.target.checked }))} />{t('A skipped check is never a pass')}</label>
      <label className="wfc-check"><input type="checkbox" checked={f.postOnce} onChange={(e) => onChange(setFront(g, { postOnce: e.target.checked }))} />{t('Post once')}</label>
    </div>
  );
}

export function NodePanel({ graph: g, selected, errors, children, onChange, onDelete }: Props) {
  const [taken, setTaken] = useState(false);
  const node = g.nodes.find((n) => n.name === selected);
  if (!node) return <FrontPanel graph={g} onChange={onChange} />;
  const patch = (p: Partial<GraphNode>) => onChange(setNode(g, node.name, p));
  const mine = errors.filter((e) => e.node === node.name);
  const addArrow = () => {
    let label = 'New arrow';
    for (let i = 2; node.arrows.some((a) => a.label === label); i += 1) label = `New arrow ${i}`;
    onChange(setArrow(g, node.name, node.arrows.length, { label, target: g.nodes[0].name }));
  };
  return (
    <div className="wfc-panel-body" key={node.name}>
      <h3>{kindWords(node.kind)}</h3>
      {mine.map((e, i) => <p key={i} className="wfc-problem" role="alert">{e.msg}</p>)}
      <label className="wfc-field">{t('Name')}
        <input
          defaultValue={node.name}
          aria-invalid={taken}
          onBlur={(e) => {
            const r = renameNode(g, node.name, e.target.value);
            setTaken(r === null);
            if (r) onChange(r, e.target.value);
            else e.target.value = node.name;
          }}
        />
      </label>
      {taken ? <p className="wfc-problem" role="alert">{t('That name is empty or already used.')}</p> : null}
      <label className="wfc-field">{t('Kind')}
        <select value={node.kind} onChange={(e) => { const kind = e.target.value; patch({ kind, until: kind === 'wait' ? node.until ?? 'something happens, at most 1 hour' : null, calls: kind === 'call' ? node.calls : null, who: node.who ?? (['decide', 'job', 'check', 'computer'].includes(kind) ? 'Helper' : null) }); }}>{KINDS.map((k) => <option key={k} value={k}>{kindWords(k)}</option>)}</select>
      </label>
      <label className="wfc-field">{t('Who does it')}<input value={node.who ?? ''} placeholder={t('Mochi, small model')} onChange={(e) => patch({ who: e.target.value || null })} /></label>
      {node.kind === 'wait' ? <label className="wfc-field">{t('Wait until')}<input value={node.until ?? ''} onChange={(e) => patch({ until: e.target.value || null })} /></label> : null}
      {node.kind === 'call' ? (
        <label className="wfc-field">{t('Calls workflow')}
          <select value={node.calls ?? ''} onChange={(e) => patch({ calls: e.target.value || null })}>
            <option value="">{t('Pick one')}</option>
            {node.calls && !children.includes(node.calls) ? <option value={node.calls}>{node.calls}</option> : null}
            {children.map((c) => <option key={c} value={c}>{c}</option>)}
          </select>
        </label>
      ) : null}
      <ListField label={t('Reads (separate with ;)')} value={node.reads} onItems={(v) => patch({ reads: v })} />
      <ListField label={t('Fills (separate with ;)')} value={node.fills} onItems={(v) => patch({ fills: v })} />
      <label className="wfc-field">{t('Hint for the helper. It cannot change steps, sites or limits.')}
        <textarea rows={4} value={node.hint} onChange={(e) => patch({ hint: e.target.value })} />
      </label>
      <h4>{t('Arrows')}</h4>
      <ul className="wfc-arrows">
        {node.arrows.map((a, i) => <ArrowRow key={i} g={g} node={node} index={i} a={a} onChange={onChange} />)}
      </ul>
      <div className="wfc-row">
        <button type="button" className="wfc-mini" onClick={addArrow}>{t('Add arrow')}</button>
        <button type="button" className="wfc-mini" onClick={() => onDelete(node.name)}>{t('Delete step')}</button>
      </div>
    </div>
  );
}
