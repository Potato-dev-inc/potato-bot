// A short state word in a pill. No colour: "strong" is the inverted fill (it needs you, it is running), "quiet" is an
// outline (done, you have control) and "dim" is a faint outline (skipped). Section 4.0 of the UI map.
import type { ReactNode } from 'react';
import '../../../../styles/cockpit-potato-ui.css';

export type PillTone = 'strong' | 'quiet' | 'dim';

/** `st` names the state for the colour themes (they colour the pill by it); Default ignores it. */
export function StatusPill({ tone = 'quiet', st, children }: { tone?: PillTone; st?: 'wait' | 'error' | 'asleep'; children: ReactNode }) {
  return <span className={`ck-potato-pill ck-potato-pill--${tone}`} data-st={st}>{children}</span>;
}
