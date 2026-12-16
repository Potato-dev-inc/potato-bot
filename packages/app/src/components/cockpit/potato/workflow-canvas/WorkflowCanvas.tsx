// The drawing of one workflow (Labs: Workflows), opened from a row of the Workflows list. Rust is the only reader of workflow.md:
// this shows the graph it sends and sends an edited graph back. Every edit is dry-run checked in Rust (errors show on the step in
// words); Save is off while any error stands, needs the version you opened, and switches the workflow off until you switch it on.
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { plainError } from '../../../../lib/potato';
import { t } from '../../../../lib/i18n';
import type { Graph, GraphError, GraphView, PracticeResult, RunView, WorkflowsTransport } from '../../../../lib/potato-workflows';
import '../../../../styles/cockpit-workflow-canvas.css';
import { CanvasSvg, kindWords, type RunOverlay } from './CanvasSvg';
import { addNode, KINDS, removeNode } from './graph-edit';
import { NodePanel } from './NodePanel';

interface Props {
  bot: { id: string; name: string };
  folder: string;
  transport: WorkflowsTransport;
  /** Hands over to the Workflows list's own "Switch on" confirm. */
  onSwitchOn: (folder: string) => void;
  onClose: () => void;
  checkDelayMs?: number;
}

export function WorkflowCanvas({ bot, folder: start, transport, onSwitchOn, onClose, checkDelayMs = 400 }: Props) {
  const [path, setPath] = useState<string[]>([start]);
  const folder = path[path.length - 1];
  const [view, setView] = useState<GraphView | null>(null);
  const [graph, setGraph] = useState<Graph | null>(null);
  const [errors, setErrors] = useState<GraphError[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [dirty, setDirty] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [showText, setShowText] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [practice, setPractice] = useState<PracticeResult | null>(null);
  const [runs, setRuns] = useState<RunView[]>([]);
  const [runId, setRunId] = useState('');
  const [folders, setFolders] = useState<string[]>([]);
  const [deleting, setDeleting] = useState<string | null>(null);
  const stamp = useRef(0);
  const names = useRef<Record<string, string>>({});
  const [loads, setLoads] = useState(0);

  const load = useCallback(
    (f: string) => {
      stamp.current += 1;
      transport.graph(bot.id, f).then(
        (v) => {
          setView(v);
          setLoads((n) => n + 1);
          if (v.graph) names.current[f] = v.graph.front.name;
          setGraph(v.graph);
          setErrors(v.errors);
          setSelected(null);
          setDirty(false);
          setConfirm(false);
          setPractice(null);
        },
        (e) => setNote(plainError(e, t('That did not open. Try again.'))),
      );
    },
    [bot.id, transport],
  );
  useEffect(() => load(folder), [load, folder]);
  useEffect(() => {
    transport.runs(bot.id).then(setRuns, () => setRuns([]));
    transport.list(bot.id).then((r) => setFolders(r.map((x) => x.folder)), () => setFolders([]));
  }, [bot.id, transport, folder]);

  // Dry run after each edit, debounced; a slower old answer never replaces a newer one.
  useEffect(() => {
    if (!graph || !dirty) return;
    const mine = ++stamp.current;
    const id = setTimeout(() => {
      transport.checkGraph(bot.id, folder, graph).then((e) => { if (stamp.current === mine) setErrors(e); }, () => undefined);
    }, checkDelayMs);
    return () => clearTimeout(id);
  }, [graph, dirty, bot.id, folder, transport, checkDelayMs]);

  const edit = (g: Graph, sel?: string | null) => {
    setGraph(g);
    setDirty(true);
    setNote(null);
    if (sel !== undefined) setSelected(sel);
  };
  const openChild = (name: string) => {
    const child = graph?.nodes.find((n) => n.name === name)?.calls;
    if (!child || !view?.children.includes(child)) return setNote(t('That workflow is not in this bot yet.'));
    if (dirty) return setNote(t('Save or discard your changes before opening another workflow.'));
    setPath((p) => [...p, child]);
  };
  const save = () => {
    if (!graph || !view || busy) return;
    setBusy(true);
    transport.saveGraph(bot.id, folder, graph, view.hash).then(
      () => { setBusy(false); setNote(t('Saved. It is switched off until you switch it on.')); load(folder); },
      (e) => { setBusy(false); setConfirm(false); setNote(plainError(e, t('That did not save. Try again.'))); },
    );
  };

  const untried = useMemo(() => (practice ? new Set(practice.untried) : null), [practice]);
  const runView = runs.find((r) => r.id === runId && r.folder === folder) ?? null;
  const overlay: RunOverlay | null = runView ? {
    done: new Set(runView.steps.map((s) => s.node)),
    current: runView.current?.node ?? null,
    waiting: runView.current?.kind === 'wait',
    loops: new Map(runView.loops.map((l) => [l.node, { used: l.used, max: l.max }])),
  } : null;

  if (!view) return <div className="wfc" role="status">{note ?? t('Opening the drawing…')}</div>;
  const sum = view.summary;
  // The two checks follow the latest dry run, not the file as it was opened.
  const has = (needle: string) => errors.some((e) => e.msg.includes(needle));
  const noLoops = !has('closes a loop');
  const pathsEnd = !has('path to a done node') && !has('never be reached');
  const hasErrors = errors.length > 0;
  const folderRuns = runs.filter((r) => r.folder === folder);
  return (
    <div className="wfc" aria-label={t('Workflow canvas')}>
      <div className="wfc-bar">
        <button type="button" className="wfc-mini" onClick={() => (dirty ? setNote(t('Save or discard your changes first.')) : path.length > 1 ? setPath((p) => p.slice(0, -1)) : onClose())}>
          {path.length > 1 ? t('Back') : t('Workflows')}
        </button>
        <nav className="wfc-crumbs" aria-label={t('Where you are')}>{path.map((p, i) => <span key={`${p}-${i}`}>{i > 0 ? ' > ' : ''}{names.current[p] || p}</span>)}</nav>
        <span className="wfc-chips">
          {graph ? <span className="wfc-chip" data-ok={noLoops && !hasErrors || undefined}>{noLoops ? t('No endless loops') : t('Has a loop with no limit')}</span> : null}
          {(sum.sends ?? 0) > 0 ? <span className="wfc-chip">{t('{n} Send, gated', { n: String(sum.sends) })}</span> : null}
          {graph ? <span className="wfc-chip">{t('Sites: {n}', { n: String(sum.sites ?? 0) })}</span> : null}
          {graph?.front.aiCallsPerRun ? <span className="wfc-chip">{t('Cost cap: {n} AI calls a run', { n: String(graph.front.aiCallsPerRun) })}</span> : null}
          {graph ? <span className="wfc-chip">{pathsEnd ? t('Every path ends') : t('Some path never ends')}</span> : null}
          {untried ? <span className="wfc-chip">{t('{n} arrows not tried', { n: String(untried.size) })}</span> : null}
        </span>
        <span className="wfc-grow" />
        {folderRuns.length > 0 ? (
          <select aria-label={t('Show a run')} value={runId} onChange={(e) => setRunId(e.target.value)}>
            <option value="">{t('No run shown')}</option>
            {folderRuns.map((r) => <option key={r.id} value={r.id}>{`${r.state} · ${r.steps.length} ${t('steps')}`}</option>)}
          </select>
        ) : null}
        <button type="button" className="wfc-mini" aria-pressed={showText} onClick={() => setShowText((s) => !s)}>{t('Text')}</button>
        <button type="button" className="wfc-btn" disabled={busy || dirty || !graph || hasErrors} onClick={() => { setBusy(true); transport.practice(bot.id, folder).then((r) => { setBusy(false); setPractice(r); }, (e) => { setBusy(false); setNote(plainError(e, t('That did not work. Try again.'))); }); }}>{t('Practice run')}</button>
        {dirty ? <button type="button" className="wfc-mini" onClick={() => load(folder)}>{t('Discard changes')}</button> : null}
        <button type="button" className="wfc-btn" disabled={!dirty || hasErrors || busy || !graph} onClick={() => setConfirm(true)}>{t('Save')}</button>
        {!view.live ? <button type="button" className="wfc-btn wfc-primary" disabled={dirty || hasErrors || busy || !graph} onClick={() => onSwitchOn(folder)}>{t('Switch on')}</button> : null}
      </div>
      {note ? <p className="wfc-note" role="status">{note}</p> : null}
      {confirm ? (
        <div className="wfc-confirm" role="group" aria-label={t('Save changes?')}>
          <strong>{t('Save changes to {name}?', { name: graph?.front.name ?? folder })}</strong>
          <span>{t('It will be switched off until you switch it on again.')}{view.running > 0 ? ` ${t('This stops {n} running runs.', { n: String(view.running) })}` : ''}</span>
          {!view.canonical ? <span>{t('The file layout will be tidied. Your words do not change.')}</span> : null}
          <span className="wfc-row">
            <button type="button" className="wfc-btn wfc-primary" disabled={busy} onClick={save}>{t('Yes, save')}</button>
            <button type="button" className="wfc-mini" onClick={() => setConfirm(false)}>{t('Cancel')}</button>
          </span>
        </div>
      ) : null}
      {deleting ? (
        <div className="wfc-confirm" role="group" aria-label={t('Delete this step?')}>
          <strong>{t('Delete the step {name}?', { name: deleting })}</strong>
          <span>{t('Arrows that pointed at it stay and are flagged until you fix them.')}</span>
          <span className="wfc-row">
            <button type="button" className="wfc-btn" onClick={() => { if (graph) edit(removeNode(graph, deleting), null); setDeleting(null); }}>{t('Yes, delete')}</button>
            <button type="button" className="wfc-mini" onClick={() => setDeleting(null)}>{t('Keep it')}</button>
          </span>
        </div>
      ) : null}
      {!graph || showText ? (
        <div className="wfc-text">
          {!graph ? <p role="alert">{t('This file cannot be drawn yet. Fix these lines in the text:')}</p> : null}
          {errors.map((e, i) => <p key={i} className="wfc-problem">{e.line ? `${t('line {n}', { n: String(e.line) })}: ` : ''}{e.msg}</p>)}
          <pre aria-label={t('workflow.md text')}>{view.text}</pre>
        </div>
      ) : (
        <div className="wfc-main">
          <div className="wfc-palette" role="group" aria-label={t('Add a step')}>
            {KINDS.map((k) => (
              <button key={k} type="button" className="wfc-mini" onClick={() => { const r = addNode(graph, k, selected); edit(r.graph, r.name); }}>{`+ ${kindWords(k)}`}</button>
            ))}
          </div>
          <CanvasSvg graph={graph} errors={errors} selected={selected} untried={untried} run={overlay} onSelect={setSelected} onOpenChild={openChild} onDelete={(n) => { setSelected(n); setDeleting(n); }} />
          <aside className="wfc-panel" key={`${folder}-${loads}`} aria-label={t('Step details')}>
            <NodePanel graph={graph} selected={selected} errors={errors} children={[...new Set([...view.children, ...folders.filter((f) => f !== folder)])]} onChange={edit} onDelete={setDeleting} />
            {errors.filter((e) => !e.node).map((e, i) => <p key={i} className="wfc-problem" role="alert">{e.msg}</p>)}
            {selected && graph.nodes.find((n) => n.name === selected)?.kind === 'call' ? <button type="button" className="wfc-mini" onClick={() => openChild(selected)}>{t('Open this workflow')}</button> : null}
          </aside>
        </div>
      )}
    </div>
  );
}
