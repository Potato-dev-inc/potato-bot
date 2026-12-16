// The command palette (Ctrl+K on the Potato page): one list of places to jump to, filtered by what the person types.
// Pure: the page builds the items (each with the action it runs); this only filters them.

import { localized } from './i18n';

export interface PaletteItem {
  id: string;
  /** What the row says: a bot's name, a group's name, or a page's name. */
  label: string;
  /** A short grey word after the label: "Bot", "Group", "Page". */
  hint: string;
  /** The shortcut that does the same, shown at the right: "Ctrl+N". */
  keys?: string;
  run: () => void;
}

export const PALETTE_COPY = localized({
  title: 'Jump to',
  placeholder: 'Helper, team or page',
  empty: 'Nothing matches',
  close: 'Close',
} as const);

/** The items whose label or hint contains the query (case-insensitive). An empty query keeps them all, in order. */
export function filterPalette(items: readonly PaletteItem[], query: string): PaletteItem[] {
  const q = query.trim().toLowerCase();
  if (q === '') return [...items];
  return items.filter((item) => `${item.label} ${item.hint}`.toLowerCase().includes(q));
}

/** The row the highlight moves to: wraps around at both ends. -1 when there is nothing to pick. */
export function nextPaletteIndex(current: number, count: number, step: 1 | -1): number {
  if (count <= 0) return -1;
  if (current < 0) return step === 1 ? 0 : count - 1;
  return (current + step + count) % count;
}

/** The Potato page's shortcuts: keys, then what they do (English; the sheet and the palette translate it). */
export const SHORTCUTS: readonly (readonly [string, string])[] = [
  ['Ctrl+K', 'Jump to a helper, team or page'],
  ['Ctrl+N', 'New helper'],
  ['Ctrl+,', 'Open Settings'],
  ['Ctrl+1 to 9', 'Open the helper in that place in the list'],
  ['Ctrl+B', 'Show or hide the helper list'],
  ['Ctrl+Shift+B', 'Show or hide the helper panel'],
  ['Ctrl+/ or ?', 'Show these shortcuts'],
  ['Enter', 'Send the message'],
  ['Shift+Enter', 'New line in the message'],
  ['↑', 'Edit your last message (empty box)'],
  ['Esc', 'Close what is open'],
];
