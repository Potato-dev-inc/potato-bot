// Colour themes and potato characters on the phone. The palettes (themes.css) and the character drawings (characters.js)
// are generated from the desktop's own files, so the phone looks like the PC. Plain JS, no build.
import { THEMES, isThemeId, isPaletteTheme, normalizeTheme, botShapeIndex, botColorIndex as hashColorIndex, POTATO_SHAPES, EYE_RX, EYE_RY, CLUSTER_MAX, PILES } from './characters.js';

export { THEMES, botShapeIndex };
/** Looks only the phone has. They bring their own surfaces (paper.css), so the PC's list (THEMES) does not offer them. */
export const PHONE_THEMES = [{ id: 'paper', name: 'Paper', dots: ['#fffdf8', '#f0a845', '#eedeba', '#d9e6d6', '#f6d8ca'] }];
const isPhoneTheme = (v) => PHONE_THEMES.some((th) => th.id === v);
const isPick = (v) => isThemeId(v) || isPhoneTheme(v);
// Bots in the order of the list take the six colours in turn, so neighbours differ (a hash gave two bots the same green too often).
// Until a list is known (a chat opened first), the id's own colour is used, as on the PC.
const ORDER = new Map();
export function setColorOrder(ids) { ORDER.clear(); ids.forEach((id, i) => ORDER.set(String(id), i)); }
export function botColorIndex(id) { return ORDER.has(String(id)) ? String((ORDER.get(String(id)) % 6) + 1) : hashColorIndex(id); }
/** The phone-only pick. "pc" (or nothing, or a name this build does not know) means follow the PC. */
export const THEME_KEY = 'potato.phone.theme';
/** The last theme the PC told us, so the page paints right away next time instead of flashing the default. */
export const PC_THEME_KEY = 'potato.phone.pctheme';
export const SAME_AS_PC = 'pc';

const SVG = 'http://www.w3.org/2000/svg';

export function savedChoice(storage) {
  try { const v = storage.getItem(THEME_KEY); return isPick(v) ? v : SAME_AS_PC; } catch { return SAME_AS_PC; }
}
export function saveChoice(storage, choice) {
  try { if (isPick(choice)) storage.setItem(THEME_KEY, choice); else storage.removeItem(THEME_KEY); } catch { /* ignore */ }
}
/** The theme to show: the phone's own pick, else the PC's, else Default. */
export function resolveTheme(choice, pcTheme) {
  return isPick(choice) ? choice : normalizeTheme(pcTheme);
}
/** Appearance: System (follow the phone, the default), Light or Dark. Kept on this phone only. */
export const SCHEME_KEY = 'potato.phone.scheme';
export const SCHEMES = ['system', 'light', 'dark'];
export function savedScheme(storage) {
  try { const v = storage.getItem(SCHEME_KEY); return SCHEMES.includes(v) ? v : 'system'; } catch { return 'system'; }
}
export function saveScheme(storage, pref) {
  try { if (pref === 'light' || pref === 'dark') storage.setItem(SCHEME_KEY, pref); else storage.removeItem(SCHEME_KEY); } catch { /* ignore */ }
}
/** "light" or "dark": the person's pick, else the PC's Light theme means light, else the phone's own setting. */
export function resolveScheme(pref, theme, systemDark) {
  if (pref === 'light' || pref === 'dark') return pref;
  if (theme === 'light') return 'light';
  return systemDark ? 'dark' : 'light';
}
/** Puts a theme and the light/dark look on the page. */
export function applyTheme(doc, id, pref = 'system', systemDark = false) {
  const root = doc.documentElement;
  const theme = isPhoneTheme(id) ? id : normalizeTheme(id);
  root.setAttribute('data-theme', theme);
  if (!isPhoneTheme(theme) && isPaletteTheme(theme)) root.setAttribute('data-palette', ''); else root.removeAttribute('data-palette');
  root.setAttribute('data-scheme', resolveScheme(pref, theme, systemDark));
}

function svg(doc, tag, attrs) {
  const el = doc.createElementNS(SVG, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  return el;
}

/** A bot as its potato character: the shape and the colour both come from its id, exactly as on the PC. Decorative (the name is next to it). */
export function characterEl(doc, id, size, opts = {}) {
  const index = botShapeIndex(id);
  const shape = POTATO_SHAPES[index];
  const color = botColorIndex(id);
  const el = svg(doc, 'svg', {
    class: opts.working ? 'pf is-working' : 'pf', 'data-shape': index, 'data-color': color, 'aria-hidden': 'true', focusable: 'false',
    width: size, height: size, viewBox: '0 0 48 48'
  });
  el.style.setProperty('--pf', `var(--bot-${color})`);
  el.style.setProperty('--pf-l', `var(--bot-${color}-l)`);
  if (opts.style) for (const [k, v] of Object.entries(opts.style)) el.style[k] = v;
  const path = (cls, d) => el.append(svg(doc, 'path', { class: cls, d }));
  if (shape.line) path('pf-line', shape.line);
  if (shape.extra) path('pf-extra', shape.extra);
  path('pf-body', shape.body);
  if (shape.spots) path('pf-spots', shape.spots);
  if (shape.seam) path('pf-seam', shape.seam);
  const eyes = svg(doc, 'g', { class: 'pf-eyes' });
  for (const [x, y] of shape.eyes) eyes.append(svg(doc, 'ellipse', { class: 'pf-eye', cx: x, cy: y, rx: EYE_RX, ry: EYE_RY }));
  for (const [x, y] of shape.eyes) eyes.append(svg(doc, 'circle', { class: 'pf-glint', cx: x - 0.8, cy: y - 1, r: 0.85 }));
  el.append(eyes);
  if (shape.mouth) path(shape.mouth.endsWith('Z') ? 'pf-mouth' : 'pf-mouth pf-mouth--line', shape.mouth);
  return el;
}

/** A group as a little pile of its first four bots (the PC's layout), or a row of overlapping ones. */
export function pileEl(doc, ids, size, opts = {}) {
  const shown = ids.slice(0, CLUSTER_MAX);
  const wrap = doc.createElement('span');
  wrap.setAttribute('aria-hidden', 'true');
  if (opts.row) {
    wrap.className = 'pf-row';
    wrap.style.setProperty('--pf-lap', `${-Math.round(size * 0.28)}px`);
    for (const id of shown) wrap.append(characterEl(doc, id, size));
    return wrap;
  }
  wrap.className = 'pf-pile';
  wrap.style.width = wrap.style.height = size + 'px';
  shown.forEach((id, i) => {
    const [left, top, scale] = PILES[shown.length][i];
    wrap.append(characterEl(doc, id, Math.round(size * scale), { style: { left: `${left * 100}%`, top: `${top * 100}%` } }));
  });
  return wrap;
}
