// One viewer of the bot's sandbox screen: the link for a mode, its renewal, the status the viewer posts and the lease
// keep-alive. The preview card (view mode) and the full-window overlay (view or control mode) both use it, one at a
// time. The iframe address carries the screen password in its fragment; it goes to the iframe and nowhere else (never
// shown, logged or put in the page). Status is believed only from the iframe's own window and origin.
import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { plainError } from '../../../lib/potato';
import { t } from '../../../lib/i18n';
import { originOf, parseClipboardMessage, parseViewerMessage, PASTE_MESSAGE_TYPE, viewerNote, type ScreenLink, type ScreenMode, type ScreenTransport, type ViewerMessage } from '../../../lib/potatoScreen';

/** While the person works in the control view, the lease is kept alive this often (it lasts 15 minutes). */
export const KEEP_EVERY_MS = 30_000;
/** A link is renewed this long before it runs out. */
export const RENEW_BEFORE_MS = 60_000;
/** A waiting new link replaces the old one this long before the old one ends, typing or not. */
export const SWAP_BEFORE_END_MS = 3_000;
/** The viewer says it failed after 15 s; if it says nothing at all, the panel says so after this long. */
export const SILENT_VIEWER_MS = 20_000;
/** Still not connected after this long: the line says it is still working, so it does not look stuck. */
export const SLOW_CONNECT_MS = 6_000;

export interface ScreenLinkOptions {
  transport: ScreenTransport;
  botId: string;
  mode: ScreenMode;
  /** No link is made (and none is kept) while this is false. */
  active: boolean;
  /** Keep the lease while the person works in the frame (the control view). */
  keepLease?: boolean;
  /** Computer mode: the viewer runs its fast settings (`&fast=1` after the password in the address fragment). */
  fast?: boolean;
}

export interface ScreenLinkView {
  frame: RefObject<HTMLIFrameElement>;
  link: ScreenLink | null;
  viewer: ViewerMessage;
  /** The line over the screen while it is not showing, or null. */
  note: string | null;
  failed: boolean;
  /** The title of the window the bot is on, when the viewer says it. */
  title: string | null;
  /** The link failed because the person does not hold the screen (take over first). */
  needTakeOver: boolean;
  /** Makes a new link. */
  retry: () => void;
  /** Text the computer copied while the person had control, held until they press Copy. Null: nothing waiting. */
  remoteClipboard: string | null;
  /** Puts text into the computer's clipboard and pastes it (control view only). False: no frame to send to. */
  pasteIntoComputer: (text: string) => boolean;
  /** Bumped on each retry; used as part of the iframe key. */
  attempt: number;
  /** The iframes to draw (see ScreenFrames): the shown one, and while a renewed link loads, the one waiting behind it. */
  frames: { key: string; src: string; staged: boolean }[];
  stagedFrame: RefObject<HTMLIFrameElement>;
}

export function useScreenLink({ transport, botId, mode, active, keepLease = false, fast = false }: ScreenLinkOptions): ScreenLinkView {
  const [link, setLink] = useState<ScreenLink | null>(null);
  const [linkProblem, setLinkProblem] = useState<string | null>(null);
  const [needTakeOver, setNeedTakeOver] = useState(false);
  const [viewer, setViewer] = useState<ViewerMessage>({ status: 'loading', reason: null });
  const [title, setTitle] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  // A renewed link replaces the old one while the picture is up: the "Connecting…" line stays hidden unless it fails.
  const [renewing, setRenewing] = useState(false);
  const [remoteClipboard, setRemoteClipboard] = useState<string | null>(null);
  const frame = useRef<HTMLIFrameElement>(null);
  // A renewed link loads in a second frame behind the shown one and takes its place once it is connected: no blink.
  const [staged, setStaged] = useState<ScreenLink | null>(null);
  const [stagedReady, setStagedReady] = useState(false);
  const [gen, setGen] = useState(0);
  const stagedFrame = useRef<HTMLIFrameElement>(null);
  // The person was typing in the old frame when it was swapped out: the keyboard moves to the new one.
  const refocus = useRef(false);

  // The link: one per mode, made while active. A new mode or Retry makes a new one.
  useEffect(() => {
    if (!active) {
      setLink(null);
      setStaged(null);
      setLinkProblem(null);
      setNeedTakeOver(false);
      return;
    }
    let current = true;
    setLink(null);
    setStaged(null);
    setStagedReady(false);
    setLinkProblem(null);
    setNeedTakeOver(false);
    setTitle(null);
    setRenewing(false);
    setRemoteClipboard(null);
    setViewer({ status: 'loading', reason: null });
    transport.link(botId, mode).then(
      (made) => {
        if (current) setLink(made);
      },
      (error) => {
        if (!current) return;
        setLinkProblem(plainError(error, t('Could not open the screen.')));
        setNeedTakeOver(/SCREEN_(NEED_TAKE_OVER|LEASE_LOST)/.test(error instanceof Error ? error.message : String(error)));
      },
    );
    return () => {
      current = false;
    };
  }, [active, mode, botId, transport, attempt]);

  // A link is renewed a minute before it runs out, but an open session closes at the expiry (the server re-checks every second).
  // The new link loads in a hidden second frame; it replaces the old one once it is connected and the person is not typing in
  // the frame, or (whatever state it is in) just before the old one ends.
  useEffect(() => {
    if (!link || !active) return;
    let gone = false;
    const timer = setTimeout(() => {
      transport.link(botId, mode).then(
        (next) => {
          if (gone) return;
          setStagedReady(false);
          setStaged(next);
        },
        () => undefined, // the old link still works until its end; then the panel shows Retry
      );
    }, Math.max(1000, link.expiresMs - Date.now() - RENEW_BEFORE_MS));
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [link, active, botId, mode, transport]);
  useEffect(() => {
    if (!link || !staged) return;
    const tick = () => {
      const near = Date.now() >= link.expiresMs - SWAP_BEFORE_END_MS;
      if (!near && !(stagedReady && document.activeElement !== frame.current)) return;
      clearInterval(poll);
      refocus.current = document.activeElement === frame.current;
      setViewer(stagedReady ? { status: 'connected', reason: null } : { status: 'loading', reason: null });
      setRenewing(true);
      setGen((n) => n + 1);
      setLink(staged);
      setStaged(null);
      setStagedReady(false);
    };
    const poll = setInterval(tick, 500);
    return () => clearInterval(poll);
  }, [link, staged, stagedReady]);
  useEffect(() => {
    if (!refocus.current) return;
    refocus.current = false;
    frame.current?.focus();
  }, [gen]);

  // A viewer that never reports (its page did not load, or the allowed origins did not match) is called failed.
  const waiting = !!link && (viewer.status === 'loading' || viewer.status === 'connecting');
  useEffect(() => {
    if (!waiting) return;
    const timer = setTimeout(() => setViewer({ status: 'failed', reason: 'timeout' }), SILENT_VIEWER_MS);
    return () => clearTimeout(timer);
  }, [waiting, link]);

  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!active || (link && !waiting)) {
      setSlow(false);
      return;
    }
    const timer = setTimeout(() => setSlow(true), SLOW_CONNECT_MS);
    return () => clearTimeout(timer);
  }, [active, link, waiting]);

  // The viewer's status. Only the iframe's own window, from the origin of the address we gave it, is believed.
  const expected = link ? originOf(link.src) : null;
  const expectedStaged = staged ? originOf(staged.src) : null;
  useEffect(() => {
    if (!expected) return;
    const onMessage = (event: MessageEvent) => {
      // The waiting frame only says when it is connected.
      if (expectedStaged && event.origin === expectedStaged && stagedFrame.current && event.source === stagedFrame.current.contentWindow) {
        if (parseViewerMessage(event.data)?.status === 'connected') setStagedReady(true);
        return;
      }
      if (event.origin !== expected || !frame.current || event.source !== frame.current.contentWindow) return;
      // The computer's clipboard crosses only in the control view. It is kept, never written anywhere until the person presses Copy.
      if (link?.mode === 'control') {
        const copied = parseClipboardMessage(event.data);
        if (copied !== null) {
          setRemoteClipboard(copied);
          return;
        }
      }
      const message = parseViewerMessage(event.data);
      if (!message) return;
      setViewer({ status: message.status, reason: message.reason });
      if (message.title) setTitle(message.title);
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  }, [expected, expectedStaged, link?.mode]);

  const pasteIntoComputer = useCallback(
    (text: string) => {
      const target = frame.current?.contentWindow;
      if (!target || !expected || link?.mode !== 'control' || text === '') return false;
      target.postMessage({ type: PASTE_MESSAGE_TYPE, text }, expected);
      return true;
    },
    [expected, link?.mode],
  );

  // While the person is working in the screen (the iframe has the keyboard), the lease is kept.
  const keeping = keepLease && active && link?.mode === 'control';
  useEffect(() => {
    if (!keeping) return;
    const timer = setInterval(() => {
      if (document.activeElement === frame.current) void transport.keep().catch(() => undefined);
    }, KEEP_EVERY_MS);
    return () => clearInterval(timer);
  }, [keeping, transport]);

  const retry = useCallback(() => setAttempt((n) => n + 1), []);
  const quiet = renewing && (viewer.status === 'loading' || viewer.status === 'connecting');
  const connecting = slow ? t('Still connecting… this can take a few seconds.') : t('Connecting…');
  const waitingWord = (viewer.status === 'loading' || viewer.status === 'connecting') && !quiet ? connecting : null;
  const note = linkProblem ?? (link ? (quiet ? null : (waitingWord ?? viewerNote(viewer.status, viewer.reason))) : active ? connecting : null);
  const failed = linkProblem !== null || viewer.status === 'failed' || viewer.status === 'disconnected';
  // The fragment keeps the password first; "&fast=1" goes after it (the viewer reads it before it takes the password out).
  const shown = useMemo(() => (link && fast ? { ...link, src: `${link.src}&fast=1` } : link), [link, fast]);
  const frames = useMemo(() => {
    if (!shown || !link) return [];
    const key = `${link.mode}-${attempt}-`;
    const list = [{ key: key + gen, src: shown.src, staged: false }];
    if (staged) list.push({ key: key + (gen + 1), src: fast ? `${staged.src}&fast=1` : staged.src, staged: true });
    return list;
  }, [shown, link, staged, attempt, gen, fast]);
  return { frames, stagedFrame, frame, link: shown, viewer, note, failed, needTakeOver, title, retry, attempt, remoteClipboard, pasteIntoComputer };
}
