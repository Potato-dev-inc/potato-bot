// The drawing: lanes, arrows and one shape per step kind, in plain SVG. Pan by dragging empty space, zoom with the wheel or buttons.
// Every step is a focusable button; arrows and errors are also written as text (never colour only).
import { memo, useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { t } from '../../../../lib/i18n';
import type { Graph, GraphError } from '../../../../lib/potato-workflows';
import { layout, NODE_H, NODE_W, type Layout, type LNode } from './layout';

export interface RunOverlay {
  done: Set<string>;
  current: string | null;
  waiting: boolean;
  loops: Map<string, { used: number; max: number }>;
}

interface Props {
  graph: Graph;
  errors: GraphError[];
  selected: string | null;
  untried: Set<string> | null;
  run: RunOverlay | null;
  onSelect: (name: string | null) => void;
  onOpenChild: (name: string) => void;
  onDelete: (name: string) => void;
}

const PLAIN: Record<string, string> = { decide: 'Decide', job: 'Helper job', check: 'Check', ask: 'Ask you', wait: 'Wait', computer: 'Its computer', send: 'Send', call: 'Calls', done: 'Done' };
export const kindWords = (k: string) => t(PLAIN[k] ?? k);

function clip(s: string, n: number): string {
  return s.length > n ? `${s.slice(0, n - 1)}…` : s;
}

function subtitle(g: Graph, n: LNode): string {
  const node = g.nodes[n.index];
  if (node.kind === 'ask') return t('your answer');
  if (node.kind === 'send') return t('your tap');
  if (node.kind === 'call') return node.calls ?? '';
  if (node.kind === 'wait') return (node.until ?? '').split(',').pop()?.trim() ?? '';
  if (node.kind === 'done') return '';
  return (node.who ?? '').split(',').slice(1).join(',').trim() || node.who || '';
}

function Shape({ n, kind }: { n: LNode; kind: string }) {
  const { w, h } = n;
  if (kind === 'decide') return <polygon className="wfc-shape" points={`16,0 ${w - 16},0 ${w},${h / 2} ${w - 16},${h} 16,${h} 0,${h / 2}`} />;
  if (kind === 'done') return (<><rect className="wfc-shape" width={w} height={h} rx={5} /><rect className="wfc-shape wfc-inner" x={4} y={4} width={w - 8} height={h - 8} rx={3} /></>);
  if (kind === 'computer') return (<><rect className="wfc-shape" width={w} height={h} rx={4} /><rect className="wfc-bar" width={w} height={9} rx={4} /></>);
  if (kind === 'call') return (<><rect className="wfc-shape" width={w} height={h} rx={4} /><path className="wfc-fold" d={`M${w - 16},0 L${w},16 L${w - 16},16 Z`} /></>);
  const rx = kind === 'job' ? 12 : kind === 'check' ? 4 : 8;
  return <rect className="wfc-shape" width={w} height={h} rx={rx} data-dashed={kind === 'wait' || undefined} />;
}

interface ContentProps extends Omit<Props, 'onSelect'> {
  lay: Layout;
  onSelect: (name: string | null) => void;
}

/** Everything inside the pan/zoom transform. Memoised: panning changes only the transform, so none of this re-renders. */
const Content = memo(function Content({ graph, lay, errors, selected, untried, run, onSelect, onOpenChild, onDelete }: ContentProps) {
  const byName = useMemo(() => new Map(graph.nodes.map((n) => [n.name, n])), [graph]);
  const errByNode = useMemo(() => {
    const m = new Map<string, GraphError[]>();
    errors.forEach((e) => e.node && m.set(e.node, [...(m.get(e.node) ?? []), e]));
    return m;
  }, [errors]);
  const lanes = lay.lanes;
  const key = (e: KeyboardEvent, n: LNode) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      onSelect(n.name);
    } else if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      onDelete(n.name);
    }
  };
  return (
    <>
    {lanes.map((l, i) => (
      <g key={l.name} className="wfc-lane" data-odd={i % 2 || undefined}>
        <rect x={0} y={l.y} width={lay.width} height={l.h} />
        <text x={12} y={l.y + 20}>{l.name}</text>
      </g>
    ))}
    {lay.edges.map((e, i) => {
      const arrow = byName.get(e.from)?.arrows[e.arrowIndex];
      // Same words as the practice report's `untried` list (run.rs).
      const id = !arrow ? '' : e.kind === 'after' && arrow.limit ? `${e.from} -> ${arrow.label}: after ${arrow.limit.max} tries -> ${arrow.limit.then}` : `${e.from} -> ${arrow.label}: ${arrow.target}`;
      const notTried = untried?.has(id) ?? false;
      return (
        <g key={`${e.from}-${e.to}-${e.arrowIndex}-${e.kind}-${i}`} className="wfc-edge" data-kind={e.kind} data-faint={notTried || undefined}>
          <polyline points={e.points.map((p) => p.join(',')).join(' ')} markerEnd="url(#wfc-arr)" />
          {e.label ? (
            <g transform={`translate(${e.labelAt[0]} ${e.labelAt[1]})`}>
              <rect x={-(e.label.length * 3.2 + 5)} y={-8} width={e.label.length * 6.4 + 10} height={16} rx={4} />
              <text textAnchor="middle" y={4}>{e.label}</text>
            </g>
          ) : null}
        </g>
      );
    })}
    {lay.starts.map((s) => (
      <g key={s.text} className="wfc-start" transform={`translate(${s.x} ${s.y})`}>
        <rect width={s.w} height={s.h} rx={s.h / 2} />
        <text x={s.w / 2} y={s.h / 2 + 4} textAnchor="middle">{clip(s.text, 18)}</text>
      </g>
    ))}
    {lay.nodes.map((n) => {
      const node = graph.nodes[n.index];
      const errs = errByNode.get(n.name) ?? [];
      const loop = run?.loops.get(n.name);
      const label = `${kindWords(node.kind)}: ${n.name}, ${t('{n} arrows', { n: String(node.arrows.length) })}${errs.length ? `, ${t('Problem')}: ${errs[0].msg}` : ''}`;
      return (
        <g
          key={n.name}
          data-node={n.name}
          data-kind={node.kind}
          className="wfc-node"
          data-selected={selected === n.name || undefined}
          data-now={run?.current === n.name || undefined}
          data-error={errs.length > 0 || undefined}
          transform={`translate(${n.x} ${n.y})`}
          role="button"
          tabIndex={0}
          aria-label={label}
          aria-pressed={selected === n.name}
          onClick={() => onSelect(n.name)}
          onDoubleClick={() => node.kind === 'call' && onOpenChild(n.name)}
          onKeyDown={(e) => key(e, n)}
        >
          <title>{label}</title>
          <Shape n={n} kind={node.kind} />
          <text className="wfc-name" x={NODE_W / 2} y={node.kind === 'computer' ? 28 : 24} textAnchor="middle">{clip(n.name, 24)}</text>
          <text className="wfc-sub" x={NODE_W / 2} y={NODE_H - (node.kind === 'done' ? 14 : 12)} textAnchor="middle">{clip(subtitle(graph, n), 28)}</text>
          {node.kind === 'wait' ? <text className="wfc-ico" x={14} y={22}>◷</text> : null}
          {node.kind === 'check' ? <text className="wfc-ico" x={12} y={22}>✓</text> : null}
          {node.kind === 'send' || node.kind === 'ask' ? <circle className="wfc-tap" cx={NODE_W - 12} cy={12} r={4} /> : null}
          {run?.done.has(n.name) ? <g className="wfc-tick"><circle cx={0} cy={0} r={9} /><text y={4} textAnchor="middle">✓</text></g> : null}
          {run?.current === n.name ? <g className="wfc-here"><circle cx={0} cy={0} r={10} /><text y={4} textAnchor="middle">{run.waiting ? '◷' : '•'}</text></g> : null}
          {loop ? <text className="wfc-loopn" x={NODE_W - 6} y={-4} textAnchor="end">{t('{used} of {max}', { used: String(loop.used), max: String(loop.max) })}</text> : null}
          {errs.length > 0 ? (
            <g className="wfc-err" transform={`translate(0 ${NODE_H + 12})`}>
              <text>{`! ${clip(errs[0].msg, 34)}`}</text>
            </g>
          ) : null}
        </g>
      );
    })}
    </>
  );
});

export function CanvasSvg({ graph, errors, selected, untried, run, onSelect, onOpenChild, onDelete }: Props) {
  const lay = useMemo(() => layout(graph), [graph]);
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ x: 8, y: 8, k: 1 });
  const drag = useRef<{ x: number; y: number } | null>(null);
  const latest = useRef({ onSelect, onOpenChild, onDelete });
  latest.current = { onSelect, onOpenChild, onDelete };
  const stable = useMemo(() => ({ select: (n: string | null) => latest.current.onSelect(n), open: (n: string) => latest.current.onOpenChild(n), del: (n: string) => latest.current.onDelete(n) }), []);

  const fit = () => {
    const r = box.current?.getBoundingClientRect();
    if (!r || !r.width || !r.height) return;
    const k = Math.min(r.width / (lay.width + 24), r.height / (lay.height + 24), 1);
    setView({ k, x: (r.width - lay.width * k) / 2, y: 8 });
  };
  const firstFit = useRef(true);
  useEffect(() => {
    if (firstFit.current) {
      firstFit.current = false;
      fit();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  // Non-passive, so zooming does not also scroll the page.
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => { e.preventDefault(); const r = el.getBoundingClientRect(); zoom(e.deltaY < 0 ? 1.1 : 0.9, e.clientX - r.left, e.clientY - r.top); };
    el.addEventListener('wheel', wheel, { passive: false });
    return () => el.removeEventListener('wheel', wheel);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const zoom = (f: number, cx?: number, cy?: number) =>
    setView((v) => {
      const k = Math.max(0.2, Math.min(3, v.k * f));
      const px = cx ?? (box.current?.clientWidth ?? 0) / 2;
      const py = cy ?? (box.current?.clientHeight ?? 0) / 2;
      return { k, x: px - ((px - v.x) / v.k) * k, y: py - ((py - v.y) / v.k) * k };
    });

  const lanes = lay.lanes;
  return (
    <div className="wfc-stage" ref={box}>
      <div className="wfc-zoom" role="group" aria-label={t('Zoom')}>
        <button type="button" className="wfc-mini" onClick={fit}>{t('Fit')}</button>
        <button type="button" className="wfc-mini" onClick={() => setView({ k: 1, x: 8, y: 8 })}>100%</button>
        <button type="button" className="wfc-mini" aria-label={t('Zoom in')} onClick={() => zoom(1.25)}>+</button>
        <button type="button" className="wfc-mini" aria-label={t('Zoom out')} onClick={() => zoom(0.8)}>−</button>
        <span className="wfc-count">{t('{n} steps, {m} lanes', { n: String(graph.nodes.length), m: String(lanes.length) })}</span>
      </div>
      <svg
        className="wfc-svg"
        role="group"
        aria-label={t('Workflow drawing')}
        onMouseDown={(e) => { if ((e.target as Element).closest('[data-node]')) return; drag.current = { x: e.clientX, y: e.clientY }; }}
        onMouseMove={(e) => { const d = drag.current; if (!d) return; const dx = e.clientX - d.x; const dy = e.clientY - d.y; drag.current = { x: e.clientX, y: e.clientY }; setView((v) => ({ ...v, x: v.x + dx, y: v.y + dy })); }}
        onMouseUp={() => { if (drag.current) drag.current = null; }}
        onMouseLeave={() => { drag.current = null; }}
        onClick={(e) => { if (!(e.target as Element).closest('[data-node]')) onSelect(null); }}
      >
        <defs>
          <marker id="wfc-arr" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="currentColor" /></marker>
        </defs>
        <g transform={`translate(${view.x} ${view.y}) scale(${view.k})`}>
          <Content graph={graph} lay={lay} errors={errors} selected={selected} untried={untried} run={run} onSelect={stable.select} onOpenChild={stable.open} onDelete={stable.del} />
        </g>
      </svg>
    </div>
  );
}
