// Computer mode: the app window is the bot's computer. The live screen fills the window (control view, fast), a slim top
// bar names the computer and has Send files and Exit computer mode. Files dropped on the window, or picked with Send
// files, go to the computer's Uploads folder through `potato_computer_send_files` (built by the app side; if it is
// missing the error is shown as it is). Exit turns the switch off: the screen goes back to the bot.
import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { isTauri } from '../../../lib/cockpit-api';
import { plainError } from '../../../lib/potato';
import { headerWords, tauriScreenTransport, type ScreenState, type ScreenTransport } from '../../../lib/potatoScreen';
import { t } from '../../../lib/i18n';
import { tauriSandboxTransport, type SandboxTransport, type SandboxView } from '../../../lib/potato-sandbox';
import { DotSpinner } from '../DotSpinner';
import { useComputerMode } from '../../../hooks/useComputerMode';
import { useNoSleep } from '../../../hooks/useNoSleep';
import { ScreenFrames } from './ScreenFrames';
import { KEEP_EVERY_MS, useScreenLink } from './useScreenLink';
import { ConnectAgent } from './ConnectAgent';
import { StatusPill } from './ui/StatusPill';
import '../../../styles/cockpit-computer-mode.css';

/** Payload of `potato://computer-send-progress`. */
export const SEND_PROGRESS_EVENT = 'potato://computer-send-progress';

interface SendResult {
  sent: { name: string; sandboxPath: string; bytes: number }[];
  failed: { name: string; reason: string }[];
}

interface SendProgress {
  name: string;
  sent: number;
  total: number;
}

/** How long a screen link that fails right after the computer came up is retried quietly before the error shows. */
export const LINK_GRACE_MS = 45_000;
const LINK_RETRY_MS = 3_000;
const STATUS_POLL_MS = 2_000;

export interface ComputerModeProps {
  bot: { id: string; name: string };
  transport?: ScreenTransport;
  /** The computer's own start/status (tests pass a fake). */
  sandbox?: SandboxTransport;
  /** Opens the app's Settings over computer mode (the screen stays connected). */
  onOpenSettings?: () => void;
}

/** The folder name of a path inside the computer ("/home/pm/Uploads/a.txt" -> "Uploads"). */
function folderOf(path: string): string {
  const parts = path.split('/').filter(Boolean);
  return parts.length >= 2 ? parts[parts.length - 2] : '';
}

/** The computer's state: read at once, on the status event, and every 2 s until it runs. */
function useComputerState(sandbox: SandboxTransport) {
  const [state, setState] = useState<SandboxView | null>(null);
  // The status call itself failing must not leave "Starting…" up for ever.
  const [statusError, setStatusError] = useState<string | null>(null);
  const refresh = useCallback(
    () =>
      sandbox.status().then(
        (next) => {
          setState(next);
          setStatusError(null);
        },
        (error) => setStatusError(plainError(error, t('Could not read the computer.'))),
      ),
    [sandbox],
  );
  useEffect(() => {
    void refresh();
    let off: (() => void) | undefined;
    let gone = false;
    void sandbox.onChanged?.(() => void refresh()).then((unlisten) => (gone ? unlisten() : (off = unlisten)));
    return () => {
      gone = true;
      off?.();
    };
  }, [sandbox, refresh]);
  const running = state?.state === 'running';
  useEffect(() => {
    if (running) return;
    const timer = setInterval(() => void refresh(), STATUS_POLL_MS);
    return () => clearInterval(timer);
  }, [running, refresh]);
  return { state, refresh, statusError };
}

export function ComputerMode({ bot, transport = tauriScreenTransport, sandbox = tauriSandboxTransport, onOpenSettings }: ComputerModeProps) {
  const computer = useComputerMode();
  const { state: box, refresh, statusError } = useComputerState(sandbox);
  const running = box?.state === 'running';
  const [startBusy, setStartBusy] = useState(false);
  const [startError, setStartError] = useState<string | null>(null);
  // Who holds the screen: the control link needs the person's lease.
  const [screen, setScreen] = useState<ScreenState | null>(null);
  useEffect(() => {
    let live = true;
    let off: (() => void) | undefined;
    const reload = () => void transport.state().then((next) => live && setScreen(next), () => undefined);
    reload();
    void transport.onChanged?.(reload).then((unlisten) => (live ? (off = unlisten) : unlisten()));
    return () => {
      live = false;
      off?.();
    };
  }, [transport]);
  const mine = screen?.phase === 'you';
  const [takeBusy, setTakeBusy] = useState(false);
  const takeOver = async () => {
    setTakeBusy(true);
    try {
      setScreen(await transport.takeOver());
      view.retry();
    } catch (error) {
      setNote(plainError(error, t('Could not take over.')));
    } finally {
      setTakeBusy(false);
    }
  };
  // The person holds the screen: the control link. The bot holds it (or asked for help): a view-only link, so the person
  // watches the bot work and Take over is one click away. Nobody holds it yet: no link (the automatic take-over comes first).
  const watching = !mine && screen !== null && screen.phase !== 'free';
  const view = useScreenLink({ transport, botId: bot.id, mode: mine ? 'control' : 'view', active: running && (mine || watching), fast: true });
  // Nobody holds the screen: the person chose computer mode, so take it. A running bot is never taken from without the click.
  const autoTook = useRef(false);
  useEffect(() => {
    if (!running || screen?.phase !== 'free' || autoTook.current) return;
    autoTook.current = true;
    void takeOver();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [running, screen?.phase]);
  // The lease is kept while computer mode is open (15 minutes, renewed even when the screen does not have the keyboard).
  useEffect(() => {
    if (!running || !mine) return;
    const timer = setInterval(() => void transport.keep().catch(() => undefined), KEEP_EVERY_MS);
    return () => clearInterval(timer);
  }, [running, mine, transport]);
  // Free after the automatic take-over was already used (the lease ran out): say so and offer Take over, not a blank screen.
  const notInControl = running && screen !== null && (!mine ? screen.phase !== 'free' || (autoTook.current && !takeBusy) : view.needTakeOver);
  const upSince = useRef(0);
  if (!running) upSince.current = 0;
  else if (upSince.current === 0) upSince.current = Date.now();
  // Just came up and the screen link or the viewer is not ready yet: keep saying "Starting…" and ask again quietly.
  const settling = running && mine && !view.needTakeOver && !!view.note && Date.now() - upSince.current < LINK_GRACE_MS;
  useEffect(() => {
    if (!settling || !view.failed) return;
    const timer = setTimeout(view.retry, LINK_RETRY_MS);
    return () => clearTimeout(timer);
  }, [settling, view.failed, view.retry, view.attempt]);
  const startComputer = async () => {
    setStartBusy(true);
    setStartError(null);
    void refresh();
    try {
      await sandbox.start();
    } catch (error) {
      setStartError(plainError(error, t('Could not start the computer.')));
    } finally {
      setStartBusy(false);
      void refresh();
    }
  };
  const starting = startBusy || (box === null && statusError === null) || box?.state === 'starting';
  const failedWord = startError ?? (box === null ? statusError : null) ?? (box?.state === 'failed' ? box.reason ?? t('Could not start the computer.') : null);
  const [sending, setSending] = useState(false);
  const [progress, setProgress] = useState<SendProgress | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [dragging, setDragging] = useState(false);
  const [exiting, setExiting] = useState(false);
  const busyRef = useRef(false);
  const screenArea = useRef<HTMLDivElement>(null);

  // The keyboard goes to the screen as soon as it is there.
  useEffect(() => {
    view.frame.current?.focus();
  }, [view.link?.src, view.frame]);
  // Back from Settings (the screen was hidden, zero size): the keyboard returns to the screen too.
  useEffect(() => {
    const box = screenArea.current;
    if (!box || typeof ResizeObserver === 'undefined') return;
    let was = box.clientWidth > 0;
    const watch = new ResizeObserver(() => {
      const now = box.clientWidth > 0;
      if (now && !was) view.frame.current?.focus();
      was = now;
    });
    watch.observe(box);
    return () => watch.disconnect();
  }, [view.frame]);
  // Does the screen have the keyboard? Another button or the window frame taking focus means typing goes nowhere.
  const [typing, setTyping] = useState(true);
  useEffect(() => {
    const sync = () => setTimeout(() => setTyping(document.activeElement === view.frame.current), 0);
    window.addEventListener('blur', sync);
    window.addEventListener('focus', sync);
    document.addEventListener('focusin', sync);
    return () => {
      window.removeEventListener('blur', sync);
      window.removeEventListener('focus', sync);
      document.removeEventListener('focusin', sync);
    };
  }, [view.frame]);

  const sendFiles = async (paths: string[]) => {
    if (paths.length === 0 || busyRef.current) return;
    busyRef.current = true;
    setSending(true);
    setNote(null);
    setProgress(null);
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<SendProgress>(SEND_PROGRESS_EVENT, (event) => setProgress(event.payload));
      const result = await invoke<SendResult>('potato_computer_send_files', { paths });
      const folder = result.sent[0] ? folderOf(result.sent[0].sandboxPath) : '';
      const parts: string[] = [];
      if (result.sent.length === 1) parts.push(t("Sent 1 file to {folder}", { folder: folder || "—" }));
      else if (result.sent.length > 1) parts.push(t("Sent {count} files to {folder}", { count: result.sent.length, folder: folder || "—" }));
      if (result.failed.length > 0) {
        parts.push(t('{count} did not send: {names}', { count: result.failed.length, names: result.failed.map((f) => `${f.name} (${f.reason})`).join(', ') }));
      }
      setNote(parts.join('. ') || t('No files were sent.'));
    } catch (error) {
      setNote(plainError(error, t('Could not send the files.')));
    } finally {
      unlisten?.();
      busyRef.current = false;
      setSending(false);
      setProgress(null);
    }
  };

  // Files dropped on the window (Tauri gives their paths).
  useEffect(() => {
    if (!isTauri()) return;
    let off: (() => void) | undefined;
    let gone = false;
    // Hidden (e.g. Settings is open) means a zero-size box, so nothing counts as over it.
    const over = (p: { x: number; y: number }) => {
      const r = screenArea.current?.getBoundingClientRect();
      const k = window.devicePixelRatio || 1;
      return !!r && r.width > 0 && r.height > 0 && p.x / k >= r.left && p.x / k <= r.right && p.y / k >= r.top && p.y / k <= r.bottom;
    };
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const e = event.payload;
        if (e.type === 'leave') setDragging(false);
        else if (e.type === 'drop') {
          setDragging(false);
          if (over(e.position)) void sendFiles(e.paths);
        } else setDragging(over(e.position));
      })
      .then((unlisten) => {
        if (gone) unlisten();
        else off = unlisten;
      });
    return () => {
      gone = true;
      off?.();
    };
    // sendFiles reads only refs and setters, so one listener for the window's life is right.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const noSleep = useNoSleep();

  const pickFiles = async () => {
    const picked = await open({ multiple: true, directory: false });
    if (picked === null) return;
    await sendFiles(Array.isArray(picked) ? picked : [picked]);
  };

  const exit = async () => {
    setExiting(true);
    setNote(null);
    try {
      await computer.set(false);
    } catch (error) {
      setNote(plainError(error, t('Could not leave computer mode.')));
    } finally {
      setExiting(false);
    }
  };

  return (
    <section className={`ck-computer-mode${dragging ? ' is-dragging' : ''}`} aria-label={t('Computer mode')}>
      <header className="ck-computer-mode-bar">
        <h2 className="ck-computer-mode-name">{t("{name}'s computer", { name: bot.name })}</h2>
        {view.title && <span className="ck-sub ck-computer-mode-window">{view.title}</span>}
        {running && screen && (
          <StatusPill tone={notInControl ? 'strong' : 'quiet'}>{notInControl && !mine ? headerWords(screen, bot.id, bot.name) : t('You have control')}</StatusPill>
        )}
        <span className="ck-computer-mode-gap" />
        <ConnectAgent />
        <button
          type="button"
          className={`ck-btn ck-btn--secondary${noSleep.inComputerMode ? ' is-on' : ''}`}
          aria-pressed={noSleep.inComputerMode}
          disabled={!noSleep.ready}
          title={t("Keeps this PC and the bot's computer awake.")}
          onClick={() => void noSleep.set({ inComputerMode: !noSleep.inComputerMode }).catch((error) => setNote(plainError(error, t('Could not change no sleep here.'))))}
        >
          {t('No sleep')}
        </button>
        <button type="button" className="ck-btn ck-btn--secondary" disabled={sending} onClick={() => void pickFiles()}>
          {sending ? t('Sending…') : t('Send files')}
        </button>
        {onOpenSettings && (
          <button type="button" className="ck-btn ck-btn--secondary" title={t('Open Settings without leaving computer mode')} onClick={onOpenSettings}>
            {t('Settings')}
          </button>
        )}
        <button type="button" className="ck-btn ck-btn--secondary" disabled={exiting || computer.busy} onClick={() => void exit()}>
          {t('Exit computer mode')}
        </button>
      </header>
      <div className="ck-computer-mode-screen" ref={screenArea}>
        {!running && (
          <div className="ck-computer-mode-note" role="status">
            {starting ? (
              <>
                <DotSpinner status="running" size={5} />
                <span>{t('Starting your computer…')}</span>
              </>
            ) : box && ['not_installed', 'installing', 'incomplete'].includes(box.state) ? (
              <span>{t('This computer is not set up yet. Set it up in Settings.')}</span>
            ) : failedWord ? (
              <>
                <span>{failedWord}</span>
                <button type="button" className="ck-btn ck-btn--secondary" onClick={() => void startComputer()}>
                  {t('Try again')}
                </button>
              </>
            ) : (
              <button type="button" className="ck-btn ck-btn--primary" onClick={() => void startComputer()}>
                {t('Start computer')}
              </button>
            )}
          </div>
        )}
        {running && <ScreenFrames view={view} className="ck-computer-mode-frame" title={t("{name}'s computer", { name: bot.name })} onLoad={() => view.frame.current?.focus()} />}
        {notInControl && (
          <div className={`ck-computer-mode-note${view.link ? ' is-bar' : ''}`} role="status">
            <span>{t("You're not in control.")}</span>
            <button type="button" className="ck-btn ck-btn--primary" disabled={takeBusy} onClick={() => void takeOver()}>
              {t('Take over')}
            </button>
          </div>
        )}
        {running && mine && !notInControl && view.note && (
          <div className="ck-computer-mode-note" role="status">
            {settling && <DotSpinner status="running" size={5} />}
            <span>{settling ? t('Starting your computer…') : view.note}</span>
            {view.failed && !settling && (
              <button type="button" className="ck-btn ck-btn--secondary" onClick={view.retry}>
                {t('Try again')}
              </button>
            )}
          </div>
        )}
        {running && mine && !notInControl && !view.note && !typing && (
          <div className="ck-computer-mode-hint" aria-hidden="true">
            {t('Click the screen to type')}
          </div>
        )}
        {dragging && <div className="ck-computer-mode-drop">{t('Drop files here to send them to the computer')}</div>}
      </div>
      {(sending || note) && (
        <p className="ck-computer-mode-status" role="status">
          {sending ? t('Sending {name}', { name: progress?.name ?? '…' }) + (progress ? ` (${progress.sent}/${progress.total})` : '') : note}
        </p>
      )}
    </section>
  );
}
