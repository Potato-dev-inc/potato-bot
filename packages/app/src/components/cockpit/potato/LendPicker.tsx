// The picker behind "Lend an open app": the open windows on this PC with a thumbnail each, a Show it / Keep it out of my
// way choice, and Lend / Cancel. Known chat apps are listed first, the rest under "Other apps". Elevated windows cannot
// be picked and sit behind a "Show N more" button. The list is read again every 2 s while the picker is open. Esc closes
// it. Nothing here takes focus from the app the person is using; the thumbnails are read on their own, one row at a time.
import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { LEND_COPY } from '../../../lib/potato-computer';
import {
  asWebFailure,
  lendErrorText,
  type LendMode,
  type LendTransport,
  type WebFailure,
  type WebKind,
  type WebPrepared,
  type WinInfo,
} from '../../../lib/potatoLend';

/** How often the candidate list is read again while the picker is open. */
export const PICKER_REFRESH_MS = 2000;

/** Apps people chat in: listed first. Matched against the app name, case-insensitive. */
const CHAT_APPS = ['line', 'whatsapp', 'telegram', 'messenger', 'discord', 'signal', 'wechat', 'slack'];

export function isChatApp(win: WinInfo): boolean {
  const name = win.app_name.toLowerCase();
  return CHAT_APPS.some((word) => name.includes(word));
}

export interface LendPickerProps {
  botName: string;
  transport: LendTransport;
  onClose: () => void;
  /** The app is lent: the caller reads the list again. */
  onLent: () => void;
}

export function LendPicker({ botName, transport, onClose, onLent }: LendPickerProps) {
  const [windows, setWindows] = useState<WinInfo[] | null>(null);
  const [picked, setPicked] = useState<number | null>(null);
  const [mode, setMode] = useState<LendMode>('visible');
  const [showElevated, setShowElevated] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Lending as a web app: which windows can be (by process id), and where the person is in the steps.
  const [kinds, setKinds] = useState<Record<number, WebKind>>({});
  const asked = useRef(new Set<number>());
  const [step, setStep] = useState<Step>({ at: 'choose' });
  // The picked app's name, kept for the steps: its window is a new one after the restart.
  const [stepName, setStepName] = useState('');

  // Read the list now, then every PICKER_REFRESH_MS. The timer stops when the picker closes (it unmounts).
  useEffect(() => {
    let live = true;
    let inFlight = false;
    const load = () => {
      if (inFlight) return;
      inFlight = true;
      transport
        .candidates()
        .then(
          (list) => {
            if (!live) return;
            setWindows(list);
            // Which of them are web apps: asked once per process, so the 2 s refresh costs nothing.
            const fresh = list.filter((w) => !w.elevated && !asked.current.has(w.pid)).map((w) => w.pid);
            if (fresh.length > 0 && transport.web) {
              fresh.forEach((pid) => asked.current.add(pid));
              transport.web.kinds(fresh).then(
                (found) => live && setKinds((prev) => ({ ...prev, ...found })),
                () => undefined,
              );
            }
            // A picked window that closed, or turned elevated, is no longer picked.
            setPicked((p) => (p !== null && list.some((w) => w.hwnd === p && !w.elevated) ? p : null));
          },
          (e: unknown) => {
            if (!live) return;
            setWindows((prev) => prev ?? []);
            setError(lendErrorText(e));
          },
        )
        .finally(() => {
          inFlight = false;
        });
    };
    load();
    const timer = setInterval(load, PICKER_REFRESH_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [transport]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onClose]);

  const pickedWin = (windows ?? []).find((w) => w.hwnd === picked) ?? null;
  const pickedKind = pickedWin ? kinds[pickedWin.pid] : undefined;

  const lendAsPicture = async (hwnd: number) => {
    setBusy(true);
    setError(null);
    try {
      await transport.start(hwnd, mode);
      onLent();
    } catch (e) {
      setError(lendErrorText(e));
      setBusy(false);
    }
  };

  const lend = async () => {
    if (picked === null || busy) return;
    // A web app is restarted only after the person said yes in the card.
    if (pickedKind && transport.web) {
      setStepName((pickedKind && pickedWin?.title) || pickedWin?.app_name || '');
      return setStep({ at: 'confirm', hwnd: picked });
    }
    await lendAsPicture(picked);
  };

  // The person said yes: close the app, open it again with its door, and read its pages.
  const restart = async (hwnd: number) => {
    if (!transport.web) return;
    setBusy(true);
    setError(null);
    setStep({ at: 'restarting', hwnd });
    try {
      const prepared = await transport.web.restart(hwnd);
      setStep({
        at: 'pages',
        prepared,
        ticked: new Set(prepared.pages.filter((p) => p.main && p.ok).map((p) => p.id)),
      });
    } catch (e) {
      setStep({
        at: 'failed',
        hwnd,
        failure: asWebFailure(e) ?? {
          code: 'FAILED',
          message: lendErrorText(e),
        },
      });
    }
    setBusy(false);
  };

  // Gave up after the restart: the app is closed and opened again the plain way, as it was.
  const restartNormally = async (hwnd: number) => {
    if (!transport.web) return;
    setBusy(true);
    try {
      const offer = await transport.web.abandon(hwnd);
      if (offer) await transport.web.restartNow(offer.id, true);
      onClose();
    } catch (e) {
      setError(lendErrorText(e));
      setBusy(false);
    }
  };

  const lendPages = async (prepared: WebPrepared, ticked: Set<string>) => {
    if (!transport.web) return;
    if (ticked.size === 0) return setError(LEND_COPY.needPage);
    setBusy(true);
    setError(null);
    try {
      await transport.web.start(prepared.hwnd, mode, [...ticked]);
      onLent();
    } catch (e) {
      setError(lendErrorText(e));
      setBusy(false);
    }
  };

  const all = windows ?? [];
  const pickedName = (pickedKind && pickedWin?.title) || pickedWin?.app_name || null;
  const elevated = all.filter((w) => w.elevated);
  const chat = all.filter((w) => !w.elevated && isChatApp(w));
  const others = [...all.filter((w) => !w.elevated && !isChatApp(w)), ...(showElevated ? elevated : [])];

  const choice = (win: WinInfo) => (
    <li key={win.hwnd}>
      <label className={`ck-potato-lend-choice${win.elevated ? ' is-disabled' : ''}`}>
        <input
          type="radio"
          name="ck-potato-lend-app"
          value={win.hwnd}
          disabled={win.elevated}
          checked={picked === win.hwnd}
          onChange={() => setPicked(win.hwnd)}
        />
        <LendThumb hwnd={win.hwnd} transport={transport} alt={win.app_name} />
        <span className="ck-potato-lend-choice-text">
          <span className="ck-potato-lend-name">{kinds[win.pid] && win.title ? win.title : win.app_name}</span>
          <span className="ck-sub">{win.elevated ? LEND_COPY.elevated : win.title}</span>
          {!win.elevated && kinds[win.pid] && <span className="ck-potato-lend-badge">{LEND_COPY.webBadge}</span>}
        </span>
      </label>
    </li>
  );

  const card =
    step.at === 'choose' ? null : (
      <WebSteps
        botName={botName}
        step={step}
        appName={stepName}
        busy={busy}
        error={error}
        onRestart={(hwnd) => void restart(hwnd)}
        onPicture={(hwnd) => void lendAsPicture(hwnd)}
        onTick={(ticked) => step.at === 'pages' && setStep({ ...step, ticked })}
        onLend={(prepared, ticked) => void lendPages(prepared, ticked)}
        onNormal={(hwnd) => void restartNormally(hwnd)}
        onBack={() => {
          setError(null);
          setStep({ at: 'choose' });
        }}
      />
    );

  return createPortal(
    <div className="ck-potato-lend-overlay" onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <div className="ck-potato-lend-dialog" role="dialog" aria-modal="true" aria-labelledby="ck-potato-lend-picker-title">
        <h3 id="ck-potato-lend-picker-title" className="ck-potato-lend-title">
          {LEND_COPY.pickerTitle}
        </h3>
        {card}
        {step.at !== 'choose' && step.at !== 'pages' && error && (
          <p role="alert" className="ck-potato-lend-error">
            {error}
          </p>
        )}
        {step.at === 'choose' && (
          <>
            <p className="ck-sub ck-potato-lend-intro">{LEND_COPY.pickerIntro}</p>
            {windows === null && <p className="ck-loading ck-sub">{LEND_COPY.loading}</p>}
            {windows !== null && all.length === 0 && !error && <p className="ck-sub">{LEND_COPY.noWindows}</p>}
            <ul className="ck-potato-lend-choices" role="radiogroup" aria-label={LEND_COPY.pickerTitle}>
              {chat.map(choice)}
              {others.length > 0 && (
                <li role="presentation" className="ck-potato-lend-group">
                  <span className="ck-sub">{LEND_COPY.otherApps}</span>
                </li>
              )}
              {others.map(choice)}
              {!showElevated && elevated.length > 0 && (
                <li>
                  <button type="button" className="ck-btn ck-btn--plain" onClick={() => setShowElevated(true)}>
                    {LEND_COPY.showElevated(elevated.length)}
                  </button>
                </li>
              )}
            </ul>
            <fieldset className="ck-potato-lend-modes">
              <legend className="ck-sub">{LEND_COPY.modeLabel}</legend>
              <label className="ck-potato-lend-mode">
                <input type="radio" name="ck-potato-lend-mode" checked={mode === 'visible'} onChange={() => setMode('visible')} />
                <span>{LEND_COPY.visible}</span>
                <span className="ck-sub">{LEND_COPY.visibleHint}</span>
              </label>
              <label className="ck-potato-lend-mode">
                <input type="radio" name="ck-potato-lend-mode" checked={mode === 'hidden'} onChange={() => setMode('hidden')} />
                <span>{LEND_COPY.hidden}</span>
                <span className="ck-sub">{LEND_COPY.hiddenHint}</span>
              </label>
            </fieldset>
            <p className="ck-sub ck-potato-lend-willuse">{LEND_COPY.willUse(botName, pickedName)}</p>
            {error && (
              <p role="alert" className="ck-potato-lend-error">
                {error}
              </p>
            )}
            <div className="ck-potato-maint-buttons">
              <button type="button" className="ck-btn ck-btn--primary" disabled={picked === null || busy} onClick={() => void lend()}>
                {LEND_COPY.lend(pickedName)}
              </button>
              <button type="button" className="ck-btn ck-btn--plain" onClick={onClose}>
                {LEND_COPY.cancel}
              </button>
            </div>
          </>
        )}
      </div>
    </div>,
    document.querySelector('.cockpit') ?? document.body,
  );
}

type Step =
  | { at: 'choose' }
  | { at: 'confirm'; hwnd: number }
  | { at: 'restarting'; hwnd: number }
  | { at: 'pages'; prepared: WebPrepared; ticked: Set<string> }
  | { at: 'failed'; hwnd: number; failure: WebFailure };

/** The steps after "Lend" on a web app: the restart card, the wait, the page checklist, and the way back to a picture. */
function WebSteps({
  botName,
  step,
  appName,
  busy,
  error,
  onRestart,
  onPicture,
  onTick,
  onLend,
  onNormal,
  onBack,
}: {
  botName: string;
  step: Exclude<Step, { at: 'choose' }>;
  appName: string;
  busy: boolean;
  error: string | null;
  onRestart: (hwnd: number) => void;
  onPicture: (hwnd: number) => void;
  onTick: (ticked: Set<string>) => void;
  onLend: (prepared: WebPrepared, ticked: Set<string>) => void;
  onNormal: (hwnd: number) => void;
  onBack: () => void;
}) {
  if (step.at === 'confirm') {
    return (
      <div className="ck-potato-lend-step" role="group" aria-label={LEND_COPY.restartTitle(appName)}>
        <p className="ck-potato-lend-name">{LEND_COPY.restartTitle(appName)}</p>
        <p className="ck-sub">{LEND_COPY.restartBody(appName)}</p>
        <p className="ck-sub">{LEND_COPY.webReach}</p>
        <div className="ck-potato-maint-buttons">
          <button type="button" className="ck-btn ck-btn--primary" disabled={busy} onClick={() => onRestart(step.hwnd)}>
            {LEND_COPY.restartAndLend}
          </button>
          <button type="button" className="ck-btn ck-btn--secondary" disabled={busy} onClick={() => onPicture(step.hwnd)}>
            {LEND_COPY.lendAsPicture}
          </button>
          <button type="button" className="ck-btn ck-btn--plain" onClick={onBack}>
            {LEND_COPY.cancel}
          </button>
        </div>
      </div>
    );
  }
  if (step.at === 'restarting') {
    return (
      <p className="ck-loading ck-sub" role="status">
        {LEND_COPY.restarting(appName)}
      </p>
    );
  }
  if (step.at === 'failed') {
    const { failure } = step;
    const detail =
      failure.code === 'NODE_ACCESS' ? LEND_COPY.webFailedNode : failure.code === 'CLOSE_FAILED' ? LEND_COPY.webFailedCloseFailed : null;
    return (
      <div className="ck-potato-lend-step" role="alert">
        <p className="ck-potato-lend-name">{LEND_COPY.webFailed(appName)}</p>
        {detail && <p className="ck-sub">{detail}</p>}
        {failure.hwnd ? (
          <>
            <p className="ck-sub">{LEND_COPY.pictureInstead(appName)}</p>
            <div className="ck-potato-maint-buttons">
              <button type="button" className="ck-btn ck-btn--primary" disabled={busy} onClick={() => onPicture(failure.hwnd as number)}>
                {LEND_COPY.lendAsPicture}
              </button>
              {failure.code === 'NODE_ACCESS' && (
                <button type="button" className="ck-btn ck-btn--secondary" disabled={busy} onClick={() => onNormal(failure.hwnd as number)}>
                  {LEND_COPY.restartNormally}
                </button>
              )}
              <button type="button" className="ck-btn ck-btn--plain" onClick={onBack}>
                {LEND_COPY.cancel}
              </button>
            </div>
          </>
        ) : (
          <div className="ck-potato-maint-buttons">
            <button type="button" className="ck-btn ck-btn--plain" onClick={onBack}>
              {LEND_COPY.cancel}
            </button>
          </div>
        )}
      </div>
    );
  }
  const { prepared, ticked } = step;
  return (
    <div className="ck-potato-lend-step" role="group" aria-label={LEND_COPY.pagesTitle}>
      <p className="ck-potato-lend-name">{LEND_COPY.pagesTitle}</p>
      <p className="ck-sub">{LEND_COPY.pagesHint(botName)}</p>
      {!prepared.placed && <p className="ck-sub">{LEND_COPY.notPlaced}</p>}
      <ul className="ck-potato-lend-choices">
        {prepared.pages.map((page) => (
          <li key={page.id}>
            <label className={`ck-potato-lend-choice${page.ok ? '' : ' is-disabled'}`}>
              <input
                type="checkbox"
                disabled={!page.ok}
                checked={ticked.has(page.id)}
                onChange={(event) => {
                  const next = new Set(ticked);
                  if (event.target.checked) next.add(page.id);
                  else next.delete(page.id);
                  onTick(next);
                }}
              />
              <span className="ck-potato-lend-choice-text">
                <span className="ck-potato-lend-name">{page.title || page.url}</span>
                <span className="ck-sub">{page.ok ? (page.main ? LEND_COPY.mainWindow : page.url) : LEND_COPY.pageBlocked}</span>
              </span>
            </label>
          </li>
        ))}
      </ul>
      {error && (
        <p role="alert" className="ck-potato-lend-error">
          {error}
        </p>
      )}
      <div className="ck-potato-maint-buttons">
        <button type="button" className="ck-btn ck-btn--primary" disabled={busy} onClick={() => onLend(prepared, ticked)}>
          {LEND_COPY.lend(appName)}
        </button>
        <button type="button" className="ck-btn ck-btn--secondary" disabled={busy} onClick={() => onNormal(prepared.hwnd)}>
          {LEND_COPY.restartNormally}
        </button>
        <button type="button" className="ck-btn ck-btn--plain" onClick={onBack}>
          {LEND_COPY.cancel}
        </button>
      </div>
    </div>
  );
}

/** One window's thumbnail, read when its row first comes into view (at once where the browser has no observer). */
function LendThumb({ hwnd, transport, alt }: { hwnd: number; transport: LendTransport; alt: string }) {
  const [src, setSrc] = useState<string | null>(null);
  const [node, setNode] = useState<HTMLSpanElement | null>(null);
  useEffect(() => {
    if (!node) return;
    let live = true;
    const load = () => {
      transport.thumbnail(hwnd).then(
        (png) => {
          if (live) setSrc(`data:image/png;base64,${png}`);
        },
        () => undefined,
      );
    };
    if (typeof IntersectionObserver === 'undefined') {
      load();
      return () => {
        live = false;
      };
    }
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        observer.disconnect();
        load();
      }
    });
    observer.observe(node);
    return () => {
      live = false;
      observer.disconnect();
    };
  }, [hwnd, transport, node]);
  return (
    <span className="ck-potato-lend-thumb" ref={setNode}>
      {src ? <img src={src} alt={alt} /> : null}
    </span>
  );
}
