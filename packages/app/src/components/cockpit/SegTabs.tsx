import { useLayoutEffect, useRef, useState } from 'react';

export interface SegOption<T extends string> {
  id: T;
  label: string;
}

/** Segmented control with a sliding active pill (CSS transition only). */
export function SegTabs<T extends string>({
  options,
  value,
  onChange,
  label,
  small,
  idPrefix,
}: {
  options: SegOption<T>[];
  value: T;
  onChange: (id: T) => void;
  label: string;
  small?: boolean;
  /** Set when each tab has a panel with the id `${idPrefix}-panel-${id}`: links tab and panel for a screen reader. */
  idPrefix?: string;
}) {
  const rootRef = useRef<HTMLDivElement>(null);
  const [pill, setPill] = useState<{ left: number; width: number } | null>(null);

  useLayoutEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const measure = () => {
      const el = root.querySelector<HTMLElement>('[aria-selected="true"]');
      if (el) setPill({ left: el.offsetLeft, width: el.offsetWidth });
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(root);
    return () => ro.disconnect();
  }, [value, options.length]);

  // Arrow keys, Home and End move between tabs, and only the chosen tab is a Tab stop (the ARIA tabs pattern).
  const onKeyDown = (e: React.KeyboardEvent) => {
    const at = options.findIndex((o) => o.id === value);
    const to = e.key === 'ArrowRight' ? (at + 1) % options.length : e.key === 'ArrowLeft' ? (at - 1 + options.length) % options.length : e.key === 'Home' ? 0 : e.key === 'End' ? options.length - 1 : -1;
    if (to < 0) return;
    e.preventDefault();
    onChange(options[to].id);
    rootRef.current?.querySelectorAll<HTMLElement>('[role="tab"]')[to]?.focus();
  };

  return (
    <div ref={rootRef} className={`ck-seg${small ? ' ck-seg--sm' : ''}`} role="tablist" aria-label={label} onKeyDown={onKeyDown}>
      {pill && <span className="ck-seg-pill" style={{ transform: `translateX(${pill.left}px)`, width: pill.width }} />}
      {options.map((o) => (
        <button
          key={o.id}
          type="button"
          role="tab"
          id={idPrefix ? `${idPrefix}-tab-${o.id}` : undefined}
          aria-controls={idPrefix ? `${idPrefix}-panel-${o.id}` : undefined}
          aria-selected={o.id === value}
          tabIndex={o.id === value ? 0 : -1}
          className="ck-seg-btn"
          onClick={() => onChange(o.id)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
