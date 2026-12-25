// "Apps from your PC" (Labs `potato_lend_app_enabled`, Windows only): the person lends an app they have open to their
// bot. The names mirror the Rust serde shapes: WinInfo is snake_case (no rename), LentView is camelCase (rename_all).
// Every Tauri call for the lend feature goes through this file, so a field rename is a one-file change.
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { isTauri } from './cockpit-api';
import { t } from './i18n';

/** `visible` stays where it is with a border; `hidden` is see-through and click-through, and still draws. */
export type LendMode = 'visible' | 'hidden';

/** Who has the app: nobody, the bot, the person, or a bot that asked the person to step in. */
export type LendPhase = 'free' | 'bot' | 'you' | 'needs_you';

export interface LendRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** A window the person can lend (from `potato_lend_candidates`). */
export interface WinInfo {
  hwnd: number;
  pid: number;
  title: string;
  /** The file name, e.g. `LINE.exe`. */
  exe: string;
  /** The exe name without `.exe`, or the file description. */
  app_name: string;
  rect: LendRect;
  /** Runs as administrator: the app cannot be lent. */
  elevated: boolean;
  minimized: boolean;
}

/** A lent app (from `potato_lend_list` or `potato_lend_start`), camelCase as Rust serializes it. */
export interface LentView {
  id: string;
  hwnd: number;
  pid: number;
  appName: string;
  title: string;
  mode: LendMode;
  phase: LendPhase;
  /** The bot's reason on a "needs you" card (plain text). */
  reason?: string | null;
  /** False when the app's picture looks frozen (minimized or blank) even after it was made see-through. Missing means live. */
  pictureLive?: boolean;
}

/** Electron or WebView2: an app the bot can drive through its page (needs a restart of the app). Never an app's name. */
export type WebKind = 'electron' | 'webview2';

/** One page of the restarted app, for the checklist (snake_case, as Rust serializes it). */
export interface WebPage {
  id: string;
  title: string;
  url: string;
  /** False when the page can reach Node: it can only be lent as a picture. */
  ok: boolean;
  why?: string | null;
  /** The first page the app lists: the main window, ticked by default. */
  main: boolean;
}

export interface WebPrepared {
  hwnd: number;
  kind: WebKind;
  pages: WebPage[];
  /** False when the window could not be put back at its old place. */
  placed: boolean;
  foreground_changed: boolean;
}

/** Why the restart did not end in a web lend. `hwnd`: a window of the app that is still there, to lend as a picture. */
export interface WebFailure {
  code: string;
  message: string;
  hwnd?: number | null;
}

/** A web lend's extras, by lend id: its pages and what the bot did (never typed words). */
export interface WebView {
  id: string;
  kind: WebKind;
  pages: string[];
  journal: string[];
}

/** After Stop: the app was restarted for the bot, so ask whether to restart it as it was. */
export interface RestartOffer {
  id: string;
  app_name: string;
}

export interface WebLendTransport {
  /** Which of these process ids are apps that can be lent as a web app. */
  kinds(pids: number[]): Promise<Record<number, WebKind>>;
  /** Closes the app and opens it again with a door. Call it only after the person said yes. */
  restart(hwnd: number): Promise<WebPrepared>;
  start(hwnd: number, mode: LendMode, pageIds: string[]): Promise<LentView>;
  list(): Promise<WebView[]>;
  /** `restart: false` is "Later". */
  restartNow(id: string, restart: boolean): Promise<boolean>;
  /** Gave up after the restart: the offer to restart the app the plain way, or null when there is nothing to undo. */
  abandon(hwnd: number): Promise<RestartOffer | null>;
}

export interface LendTransport {
  candidates(): Promise<WinInfo[]>;
  start(hwnd: number, mode: LendMode): Promise<LentView>;
  list(): Promise<LentView[]>;
  /** Answers the "Restart <app> normally?" offer for an app that was restarted for the bot. */
  bringBack(id: string): Promise<RestartOffer | null | void>;
  setMode(id: string, mode: LendMode): Promise<void>;
  takeOver(id: string): Promise<void>;
  handBack(id: string): Promise<void>;
  /** A PNG as base64 (no `data:` prefix), at most 320 px wide. */
  thumbnail(hwnd: number): Promise<string>;
  /** Lending as a web app (Windows). Missing: only pictures. */
  web?: WebLendTransport;
  /** `potato://lend`: read the list again. */
  onChanged?(cb: () => void): Promise<UnlistenFn>;
}

export const LEND_FLAG = 'potato_lend_app_enabled';

export const tauriLendTransport: LendTransport = {
  candidates: () => invoke<WinInfo[]>('potato_lend_candidates'),
  start: (hwnd, mode) => invoke<LentView>('potato_lend_start', { hwnd, mode }),
  list: () => invoke<LentView[]>('potato_lend_list'),
  bringBack: (id) => invoke<RestartOffer | null>('potato_lend_bring_back', { id }),
  setMode: async (id, mode) => {
    await invoke('potato_lend_set_mode', { id, mode });
  },
  takeOver: async (id) => {
    await invoke('potato_lend_take_over', { id });
  },
  handBack: async (id) => {
    await invoke('potato_lend_hand_back', { id });
  },
  thumbnail: (hwnd) => invoke<string>('potato_lend_thumbnail', { hwnd }),
  web: {
    kinds: async (pids) =>
      (await invoke<Record<number, WebKind> | null>('potato_lend_web_kinds', {
        pids,
      })) ?? {},
    restart: (hwnd) => invoke<WebPrepared>('potato_lend_web_restart', { hwnd }),
    start: (hwnd, mode, pageIds) => invoke<LentView>('potato_lend_web_start', { hwnd, mode, pageIds }),
    list: async () => (await invoke<WebView[] | null>('potato_lend_web_list')) ?? [],
    restartNow: async (id, restart) => Boolean(await invoke('potato_lend_web_restart_now', { id, restart })),
    abandon: async (hwnd) => (await invoke<RestartOffer | null>('potato_lend_web_abandon', { hwnd })) ?? null,
  },
  onChanged: async (cb) => {
    if (!isTauri()) return (() => {}) as UnlistenFn;
    return listen('potato://lend', () => cb());
  },
};

/** The lend feature exists on Windows only. */
export function isWindowsRuntime(): boolean {
  return typeof navigator !== 'undefined' && navigator.userAgent.includes('Windows');
}

/** Plain words for a failed lend call. The Rust error text is matched loosely; anything else gets a generic line. */
export function lendErrorText(error: unknown): string {
  const text = error instanceof Error ? error.message : typeof error === 'string' ? error : '';
  const lower = text.toLowerCase();
  if (lower.includes('person has control') || lower.includes('lease_held')) return t('You have control of this app right now.');
  if (lower.includes('window is gone')) return t('That window is gone. Lend another app.');
  if (lower.includes('no such lent app')) return t('That app is no longer lent.');
  if (lower.includes('not supported')) return t('Lending apps works on Windows only.');
  if (lower.includes('elevated') || lower.includes('administrator')) return t("Runs as administrator, can't be lent");
  return t('That did not work. Try again.');
}

/** A restart failure as the page reads it (Rust sends `{ code, message, hwnd }`). Anything else is not one. */
export function asWebFailure(error: unknown): WebFailure | null {
  if (typeof error === 'object' && error !== null && 'code' in error && 'message' in error) return error as WebFailure;
  return null;
}
