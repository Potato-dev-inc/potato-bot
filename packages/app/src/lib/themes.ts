// The themes. Default and Light live in theme.css / cockpit.css / settings.css; the colour palettes (a palette on the same black base)
// live in styles/themes.css. This list names them and holds the dots the Settings preview card paints.
import { THEME_IDS } from '@puppet-master/shared';

export type ThemeId = (typeof THEME_IDS)[number];
export const DEFAULT_THEME: ThemeId = 'dark';

export interface ThemeInfo {
  id: ThemeId;
  /** English name, run through t() on screen. */
  name: string;
  /** Preview card, on the black base: the accent, then five of the six bot colours. Same hex as themes.css (themes.css.test.ts checks). */
  dots: readonly string[];
}

export const THEMES: readonly ThemeInfo[] = [
  { id: 'dark', name: 'Default', dots: ['#f29a3c', '#d6d6d6', '#c4c4c4', '#b4b4b4', '#a4a4a4', '#9a9a9a'] },
  { id: 'light', name: 'Light', dots: [] },
  { id: 'pastel', name: 'Pastel', dots: ['#f29a3c', '#8ff0c4', '#7cc4ff', '#ff8a7a', '#a995ff', '#ffe08a'] },
  { id: 'ocean', name: 'Ocean', dots: ['#5cb8ff', '#4fa8ff', '#2fd4c8', '#a6f3ff', '#7f8cff', '#8fe3b8'] },
  { id: 'neon', name: 'Neon', dots: ['#22e6ff', '#22e6ff', '#ff4fd8', '#b6ff3b', '#a875ff', '#fff04d'] },
  { id: 'sunset', name: 'Sunset', dots: ['#ff7f6b', '#ff7a66', '#ffb899', '#ffd23d', '#ff8fb5', '#c97bd0'] },
  { id: 'forest', name: 'Forest', dots: ['#6ee7b7', '#6ee7b7', '#9bbf45', '#cfe4c9', '#3fb8a5', '#f0e2b0'] },
];

/** The colour themes: the palette rules in themes.css run only for these (applyTheme sets data-palette). */
export const isPaletteTheme = (id: ThemeId): boolean => !['dark', 'light'].includes(id);

/** Each bot has one of six colours, picked from its id so it stays the same everywhere and across restarts. Returns "1".."6" for data-bot. */
export function botColorIndex(id: string): string {
  let h = 0;
  for (let i = 0; i < id.length; i++) h = (Math.imul(h, 31) + id.charCodeAt(i)) >>> 0;
  return String((h % 6) + 1);
}

export function isThemeId(value: unknown): value is ThemeId {
  return typeof value === 'string' && (THEME_IDS as readonly string[]).includes(value);
}

/** A saved value we do not know (a newer app wrote it, or the file was edited) shows the default look. */
export function normalizeTheme(value: unknown): ThemeId {
  return isThemeId(value) ? value : DEFAULT_THEME;
}

/** Window event fired when the theme is applied, so a cockpit in this same window follows a pick made in Settings at once. */
export const THEME_EVENT = 'pm-theme';
