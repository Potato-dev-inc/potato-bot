// Types for the tests (mobile-keyboard.js is plain JavaScript run in the viewer page). Not served to the browser.
export interface Pt { x: number; y: number }
export interface View { zoom: number; x: number; y: number }
export type GestureAction =
  | { type: 'move'; dx: number; dy: number }
  | { type: 'moveTo'; x: number; y: number }
  | { type: 'down' | 'up'; button: number }
  | { type: 'click'; button: number; count: number; at?: Pt }
  | { type: 'scroll'; dx: number; dy: number; at: Pt }
  | { type: 'zoom'; factor: number; cx: number; cy: number }
  | { type: 'pan'; dx: number; dy: number };
export const TOUCH: { slop: number; holdMs: number; doubleMs: number; twoTapMs: number; maxZoom: number };
export const MODIFIER_KEYS: Record<string, [number, string]>;
export const MOBILE_KEYS: Record<string, [number, string]>;
export const COMBO_KEYS: Record<string, { mods: string[]; key: [number, string] }>;
export function pickLanguage(tag: string): 'en' | 'zh';
export function label(key: string, language?: 'en' | 'zh'): string;
export function pointerGain(dx: number, dy: number, dtMs: number, sensitivity?: number): { dx: number; dy: number };
export function wheelDelta(dx: number, dy: number, gain?: number): { deltaX: number; deltaY: number };
export function domButton(mask: number): number;
export function toDispatchPoint(x: number, y: number, bounds: { left: number; top: number; width: number; height: number }, w: number, h: number): Pt;
export function clampToRect(x: number, y: number, rect: { left: number; top: number; right: number; bottom: number }): Pt;
export function clampView(view: View, width: number, height: number, maxZoom?: number): View;
export function zoomAbout(view: View, factor: number, cx: number, cy: number, width: number, height: number): View;
export function panView(view: View, dx: number, dy: number, width: number, height: number): View;
type Touches = { id: number; x: number; y: number }[];
export function createGestureEngine(options: { mode?: 'trackpad' | 'direct'; emit: (action: GestureAction) => void; getZoom?: () => number; config?: typeof TOUCH }): {
  start(touches: Touches, now: number): void;
  move(touches: Touches, now: number): void;
  end(touches: Touches, now: number): void;
  tick(now: number): void;
  cancel(): void;
  phase(): string;
};
export function createModifierLatch(): { toggle(name: string): boolean; has(name: string): boolean; active(): string[]; clear(): void };
export function tapSequence(modifiers: string[], keysym: number, code?: string): [number, string | undefined, boolean][];
export function attachTouchControl(rfb: any, options: any): () => void;
export function attachMobileKeyboard(rfb: any, options: any): () => void;
export function isTouchBrowser(navigatorLike?: any, windowLike?: any): boolean;
export function mobileInputChanges(oldValue: string, newValue: string, selectionStart?: number): { backspaces: number; text: string };
