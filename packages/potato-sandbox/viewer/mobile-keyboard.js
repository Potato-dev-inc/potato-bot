/*
Ported from Rakazo (https://github.com/elie222/rakazo), commit f48fa5c7, file infra/sandboxes/computer/mobile-keyboard.js.
Copyright 2026 Rakazo contributors. Licensed under the Apache License, Version 2.0;
see packages/potato-sandbox/LICENSE-APACHE-2.0. Changed by Puppet Master: window hook renamed
__rakazoNativeKeys -> __pmSbxNativeKeys and rakazoComputerKeyboard -> pmSbxComputerKeyboard.
Changed by Puppet Master (phone take-over): the relative trackpad is replaced by attachTouchControl (whole-screen trackpad with a
cursor, direct touch with pinch zoom, two-finger scroll, right click, hold-drag, remembered per device) built on a pure gesture
engine; the key bar gains sticky Ctrl/Alt/Shift/Win, Enter, Del, Home/End, PgUp/PgDn, F1-F12 and Ctrl+C/V/Z/A combos, scrolls
sideways, and ignores a swipe as a key press; button labels follow the phone language (en, zh-TW).
*/

const DEFAULT_INPUT_LENGTH = 100;

/** Return the remote key changes represented by a mobile input event. */
export function mobileInputChanges(oldValue, newValue, selectionStart = newValue.length) {
  const newLength = Math.max(selectionStart ?? newValue.length, newValue.length);
  const oldLength = oldValue.length;
  let inputCount = newLength - oldLength;
  let backspaces = inputCount < 0 ? -inputCount : 0;

  for (let index = 0; index < Math.min(oldLength, newLength); index += 1) {
    if (newValue.charAt(index) !== oldValue.charAt(index)) {
      inputCount = newLength - index;
      backspaces = oldLength - index;
      break;
    }
  }

  return {
    backspaces,
    text: newValue.slice(newLength - inputCount, newLength),
  };
}

/** True for browsers that can present a touch keyboard. */
export function isTouchBrowser(navigatorLike = globalThis.navigator, windowLike = globalThis) {
  return Boolean(navigatorLike?.maxTouchPoints > 0 || "ontouchstart" in windowLike);
}

// ---- language ---------------------------------------------------------------------------------------------------
// Same rule as the phone app (resources/phone/i18n.js): any zh-* locale gets Traditional Chinese, everything else English.
const LABELS = {
  en: {
    "keyboard.show": "Show keyboard",
    "keyboard.hide": "Hide keyboard",
    "trackpad.use": "Use trackpad",
    "trackpad.leave": "Use direct touch",
    "zoom.reset": "Reset zoom",
  },
  zh: {
    "keyboard.show": "顯示鍵盤",
    "keyboard.hide": "隱藏鍵盤",
    "trackpad.use": "改用觸控板",
    "trackpad.leave": "改用直接觸控",
    "zoom.reset": "還原縮放",
  },
};

export function pickLanguage(tag) {
  return /^zh(\b|[-_])/i.test(String(tag || "")) ? "zh" : "en";
}

export function label(key, language = pickLanguage(globalThis.navigator?.language)) {
  return LABELS[language]?.[key] ?? LABELS.en[key] ?? key;
}

// ---- pure touch maths (no DOM; unit tested) -----------------------------------------------------------------------

export const TOUCH = {
  slop: 8, // px a finger may wander and still be a tap
  holdMs: 450, // press and hold: right click (direct) or button held for a drag (trackpad)
  doubleMs: 350, // two taps this close are a double click
  twoTapMs: 400, // a two-finger tap must be over this fast
  maxZoom: 4,
};

/** The pointer step for a finger step: faster swipes travel further (acceleration), slow ones stay precise. */
export function pointerGain(dx, dy, dtMs, sensitivity = 1.4) {
  const speed = Math.hypot(dx, dy) / Math.max(dtMs, 1);
  const gain = sensitivity * Math.min(1 + speed * 0.9, 3);
  return { dx: dx * gain, dy: dy * gain };
}

/** noVNC turns wheel pixels into button 4/5 (up/down) and 6/7 (left/right) clicks. Natural scrolling: content follows the fingers. */
export function wheelDelta(fingerDx, fingerDy, gain = 3) {
  return { deltaX: -fingerDx * gain, deltaY: -fingerDy * gain };
}

/** RFB button mask bit -> DOM MouseEvent.button. */
export function domButton(mask) {
  return mask === 2 ? 2 : mask === 4 ? 1 : 0;
}

/**
 * noVNC reads the position as (clientX - canvas rect left) in canvas pixels. When the view is zoomed with a CSS
 * transform the rect is bigger than the canvas layout size, so the point is pulled back to the unzoomed rect.
 */
export function toDispatchPoint(x, y, bounds, layoutWidth, layoutHeight) {
  const rx = bounds.width > 0 && layoutWidth > 0 ? layoutWidth / bounds.width : 1;
  const ry = bounds.height > 0 && layoutHeight > 0 ? layoutHeight / bounds.height : 1;
  return { x: bounds.left + (x - bounds.left) * rx, y: bounds.top + (y - bounds.top) * ry };
}

export function clampToRect(x, y, rect) {
  return {
    x: Math.max(rect.left, Math.min(rect.right - 1, x)),
    y: Math.max(rect.top, Math.min(rect.bottom - 1, y)),
  };
}

/** Keep a zoomed view covering the whole surface (view = {zoom, x, y}, x/y are the translate in px). */
export function clampView(view, width, height, maxZoom = TOUCH.maxZoom) {
  const zoom = Math.max(1, Math.min(maxZoom, view.zoom));
  if (zoom <= 1.02) return { zoom: 1, x: 0, y: 0 }; // near fit counts as fit, so no sliver of pan is left behind
  return {
    zoom,
    x: Math.min(0, Math.max(width - width * zoom, view.x)),
    y: Math.min(0, Math.max(height - height * zoom, view.y)),
  };
}

/** Zoom by `factor` keeping the point (cx, cy), in surface pixels, where it is. */
export function zoomAbout(view, factor, cx, cy, width, height) {
  const zoom = Math.max(1, Math.min(TOUCH.maxZoom, view.zoom * factor));
  const ratio = zoom / view.zoom;
  return clampView({ zoom, x: cx - (cx - view.x) * ratio, y: cy - (cy - view.y) * ratio }, width, height);
}

export function panView(view, dx, dy, width, height) {
  return clampView({ zoom: view.zoom, x: view.x + dx, y: view.y + dy }, width, height);
}

const centroidOf = (touches) => ({
  x: touches.reduce((sum, t) => sum + t.x, 0) / touches.length,
  y: touches.reduce((sum, t) => sum + t.y, 0) / touches.length,
});
const gap = (a, b) => Math.hypot(a.x - b.x, a.y - b.y);

/**
 * The gesture state machine. It knows nothing about the DOM: it is fed touches ({id, x, y}, all fingers down) with a
 * clock, and calls `emit` with plain actions:
 *   {type:'move', dx, dy}              trackpad: move the pointer by this much
 *   {type:'moveTo', x, y}              direct: pointer goes to this spot
 *   {type:'down'|'up', button}         button 1 = left, 2 = right
 *   {type:'click', button, count, at?} a full press; `at` only in direct mode; count 2 = second tap of a double tap
 *   {type:'scroll', dx, dy, at}        finger movement of a two-finger drag
 *   {type:'zoom', factor, cx, cy} / {type:'pan', dx, dy}   the view only, never sent to the remote
 * mode 'trackpad': drag moves, tap clicks, hold then drag drags, two-finger tap right-clicks.
 * mode 'direct': tap clicks there, hold right-clicks, drag drags (or pans when zoomed), pinch zooms.
 */
export function createGestureEngine({ mode = "direct", emit, getZoom = () => 1, config = TOUCH }) {
  let state = { phase: "idle" };
  let lastTap = { t: -Infinity, count: 0, at: { x: 0, y: 0 } };

  const reset = () => {
    state = { phase: "idle" };
  };
  const start = (touches, now) => {
    if (touches.length === 1 && state.phase === "idle") {
      const p = { x: touches[0].x, y: touches[0].y };
      state = { phase: "one", t0: now, start: p, last: p, lastT: now, moved: false, held: false, dragging: false, consumed: false };
      return;
    }
    if (touches.length >= 2 && (state.phase === "idle" || state.phase === "one")) {
      // A held or dragging finger keeps its job; extra fingers are ignored.
      if (state.phase === "one" && (state.dragging || state.consumed)) return;
      const c = centroidOf(touches);
      const d = gap(touches[0], touches[1]);
      state = { phase: "two", t0: now, c0: c, last: c, d0: d, lastD: d, moved: false, kind: null };
    }
  };
  const move = (touches, now) => {
    if (state.phase === "one") {
      const p = touches[0];
      if (!p || state.consumed) return;
      if (!state.moved && gap(p, state.start) > config.slop) {
        state.moved = true;
        if (mode === "direct" && getZoom() <= 1) {
          emit({ type: "moveTo", x: state.start.x, y: state.start.y });
          emit({ type: "down", button: 1 });
          state.dragging = true;
        }
      }
      if (state.moved) {
        if (mode === "trackpad") {
          emit({ type: "move", ...pointerGain(p.x - state.last.x, p.y - state.last.y, now - state.lastT) });
        } else if (state.dragging) {
          emit({ type: "moveTo", x: p.x, y: p.y });
        } else {
          emit({ type: "pan", dx: p.x - state.last.x, dy: p.y - state.last.y });
        }
        state.last = { x: p.x, y: p.y };
        state.lastT = now;
      }
      return;
    }
    if (state.phase === "two" && touches.length >= 2) {
      const c = centroidOf(touches);
      const d = gap(touches[0], touches[1]);
      if (!state.moved) {
        const travel = gap(c, state.c0);
        const spread = Math.abs(d - state.d0);
        if (travel <= config.slop && spread <= config.slop * 1.5) return;
        state.moved = true;
        state.kind = spread > travel ? "pinch" : "scroll";
      }
      if (state.kind === "pinch") {
        if (state.lastD > 0) emit({ type: "zoom", factor: d / state.lastD, cx: c.x, cy: c.y });
        emit({ type: "pan", dx: c.x - state.last.x, dy: c.y - state.last.y });
      } else {
        emit({ type: "scroll", dx: c.x - state.last.x, dy: c.y - state.last.y, at: c });
      }
      state.last = c;
      state.lastD = d;
    }
  };
  const end = (touches, now) => {
    if (state.phase === "one" && touches.length === 0) {
      if (state.dragging) {
        emit({ type: "up", button: 1 });
      } else if (!state.moved && !state.consumed) {
        const near = mode === "trackpad" || gap(lastTap.at, state.start) < 40;
        const count = now - lastTap.t < config.doubleMs && near ? lastTap.count + 1 : 1;
        // The remote only sees presses, so a double tap must land on the same pixel as the first tap to count as a double click.
        const at = count > 1 ? lastTap.at : state.start;
        lastTap = { t: now, count, at };
        emit({ type: "click", button: 1, count, ...(mode === "direct" ? { at } : {}) });
      }
      reset();
      return;
    }
    if (state.phase === "two") {
      // Judged when the first finger lifts, so two fingers leaving a few ms apart still make a tap.
      if (!state.moved && now - state.t0 < config.twoTapMs) {
        emit({ type: "click", button: 2, count: 1, ...(mode === "direct" ? { at: state.c0 } : {}) });
      }
      state = touches.length === 0 ? { phase: "idle" } : { phase: "ignore" };
      return;
    }
    if (state.phase === "ignore" && touches.length === 0) reset();
  };
  return {
    start,
    move,
    end,
    /** Call from a timer: a finger that stayed still long enough becomes a hold. */
    tick(now) {
      if (state.phase !== "one" || state.moved || state.held || now - state.t0 < config.holdMs) return;
      state.held = true;
      if (mode === "direct") {
        state.consumed = true;
        emit({ type: "click", button: 2, count: 1, at: state.start });
      } else {
        state.dragging = true;
        emit({ type: "down", button: 1 });
      }
    },
    /** The system took the touches away: let go of anything held. */
    cancel() {
      if (state.phase === "one" && state.dragging) emit({ type: "up", button: 1 });
      reset();
    },
    phase: () => state.phase,
  };
}

const TRACKPAD_STORAGE_KEY = "pm-sbx-trackpad";

/**
 * Whole-screen touch control for phones, driving noVNC's mouse canvas with synthetic mouse and wheel events.
 *
 * Trackpad mode (remembered per device): the whole screen is a trackpad with a visible cursor. Direct mode: touches
 * act where the finger is, and a pinch zooms the view (a CSS transform on noVNC's screen element; never sent on).
 * Every touch on the surface is consumed here so noVNC's own touch gestures (whose pinch would reach the remote as
 * Ctrl+wheel) and iOS compatibility mouse events never run. Nothing is sent while `rfb.viewOnly` is set.
 */
export function attachTouchControl(
  rfb,
  {
    button,
    zoomButton,
    cursor,
    surface,
    documentTarget = globalThis.document,
    windowTarget = documentTarget?.defaultView ?? globalThis,
    storage,
  },
) {
  if (!button || !surface || !documentTarget || rfb.viewOnly) return () => {};
  const live = () => !rfb.viewOnly;
  const clock = () => (windowTarget?.performance ?? globalThis.performance).now();
  const remembered = () => {
    try {
      return (storage ?? windowTarget.localStorage).getItem(TRACKPAD_STORAGE_KEY) === "1";
    } catch {
      return false;
    }
  };
  const remember = (on) => {
    try {
      (storage ?? windowTarget.localStorage).setItem(TRACKPAD_STORAGE_KEY, on ? "1" : "0");
    } catch {
      // Storage can be blocked in a frame; the choice then lasts until the page closes.
    }
  };

  let trackpad = false;
  let engine = null;
  let pos = null; // the pointer, in client pixels
  let buttons = 0; // RFB button mask held right now
  let view = { zoom: 1, x: 0, y: 0 };
  let holdTimer = null;

  const canvas = () => surface.querySelector("canvas");
  const inner = () => surface.firstElementChild;
  const visibleRect = () => {
    const c = canvas()?.getBoundingClientRect();
    const s = surface.getBoundingClientRect();
    if (!c) return null;
    return {
      left: Math.max(c.left, s.left),
      top: Math.max(c.top, s.top),
      right: Math.min(c.right, s.right),
      bottom: Math.min(c.bottom, s.bottom),
    };
  };
  // While a button is down noVNC covers the page with a capture overlay and only releases it when a mouseup reaches
  // that overlay (the canvas handler stops propagation), so a synthetic mouseup goes to the overlay.
  const captureOverlay = () => {
    const overlay = documentTarget.getElementById?.("noVNC_mouse_capture_elem");
    return overlay && overlay.style?.display !== "none" ? overlay : null;
  };
  const sendMouse = (type, mask) => {
    const target = canvas();
    if (!live() || !target || !pos) return;
    const bounds = target.getBoundingClientRect();
    const at = toDispatchPoint(pos.x, pos.y, bounds, target.offsetWidth, target.offsetHeight);
    const down = type === "mousedown";
    (type === "mouseup" && captureOverlay() ? captureOverlay() : target).dispatchEvent(
      new MouseEvent(type, {
        bubbles: true,
        cancelable: true,
        clientX: at.x,
        clientY: at.y,
        button: domButton(mask || buttons),
        buttons: down ? mask : type === "mouseup" ? 0 : buttons,
      }),
    );
  };
  const sendWheel = (fingerDx, fingerDy, at) => {
    const target = canvas();
    if (!live() || !target) return;
    const where = trackpad ? pos : at;
    if (!where) return;
    const bounds = target.getBoundingClientRect();
    const p = toDispatchPoint(where.x, where.y, bounds, target.offsetWidth, target.offsetHeight);
    target.dispatchEvent(
      new WheelEvent("wheel", { bubbles: true, cancelable: true, clientX: p.x, clientY: p.y, deltaMode: 0, ...wheelDelta(fingerDx, fingerDy) }),
    );
  };
  const paintCursor = () => {
    if (!cursor) return;
    cursor.hidden = !trackpad || !pos;
    cursor.classList.toggle("down", buttons !== 0);
    if (pos) cursor.style.transform = `translate(${pos.x}px, ${pos.y}px)`;
  };
  const place = (x, y) => {
    const rect = visibleRect();
    pos = rect ? clampToRect(x, y, rect) : { x, y };
  };
  const paintView = () => {
    const el = inner();
    if (el) {
      el.style.transformOrigin = "0 0";
      el.style.transform = view.zoom === 1 ? "" : `translate(${view.x}px, ${view.y}px) scale(${view.zoom})`;
    }
    if (zoomButton) zoomButton.hidden = view.zoom === 1;
  };
  const surfaceBox = () => surface.getBoundingClientRect();
  // The pointer belongs to a spot on the picture, not to a spot on the glass. When the view zooms or pans the picture
  // moves under the finger, so the cursor moves with it (and is pulled back into view if it would leave). The guest
  // is told the new spot, so the cursor the person sees is always the one that clicks.
  const keepPointerOnPicture = (change) => {
    const before = trackpad && pos ? canvas()?.getBoundingClientRect() : null;
    const u = before?.width > 0 ? (pos.x - before.left) / before.width : null;
    const v = before?.height > 0 ? (pos.y - before.top) / before.height : null;
    change();
    if (u === null || v === null) return;
    const after = canvas().getBoundingClientRect();
    place(after.left + u * after.width, after.top + v * after.height);
    sendMouse("mousemove", 0);
    paintCursor();
  };
  // The view size changes (key bar, keyboard, rotation, noVNC resize) while x/y/zoom stay: pull them back into range.
  // noVNC skips its own rescale when clientWidth/Height look unchanged, and can keep a scale made for a bigger frame (the
  // picture is then wider than the phone at zoom 1); re-setting scaleViewport makes it measure the container again.
  const refit = () => {
    rfb.scaleViewport = rfb.scaleViewport;
    if (view.zoom === 1 && view.x === 0 && view.y === 0) return;
    const box = surfaceBox();
    keepPointerOnPicture(() => {
      view = clampView(view, box.width, box.height);
      paintView();
    });
  };
  const press = (mask) => {
    buttons = mask;
    sendMouse("mousedown", mask);
    paintCursor();
  };
  const release = () => {
    if (!buttons) return;
    sendMouse("mouseup", 0);
    buttons = 0;
    paintCursor();
  };

  const onAction = (action) => {
    if (!live()) return;
    const box = surfaceBox();
    switch (action.type) {
      case "move": {
        pos ??= { x: box.left + box.width / 2, y: box.top + box.height / 2 };
        place(pos.x + action.dx, pos.y + action.dy);
        sendMouse("mousemove", 0);
        paintCursor();
        break;
      }
      case "moveTo":
        place(action.x, action.y);
        sendMouse("mousemove", 0);
        break;
      case "down":
        press(action.button === 2 ? 2 : 1);
        break;
      case "up":
        release();
        break;
      case "click": {
        if (action.at) place(action.at.x, action.at.y);
        if (!pos) place(box.left + box.width / 2, box.top + box.height / 2);
        const mask = action.button === 2 ? 2 : 1;
        sendMouse("mousemove", 0);
        press(mask);
        release();
        break;
      }
      case "scroll":
        sendWheel(action.dx, action.dy, action.at);
        break;
      case "zoom":
        keepPointerOnPicture(() => {
          view = zoomAbout(view, action.factor, action.cx - box.left, action.cy - box.top, box.width, box.height);
          paintView();
        });
        break;
      case "pan":
        keepPointerOnPicture(() => {
          view = panView(view, action.dx, action.dy, box.width, box.height);
          paintView();
        });
        break;
      default:
    }
  };

  const setMode = (next, save = true) => {
    release();
    engine?.cancel();
    trackpad = next;
    engine = createGestureEngine({ mode: trackpad ? "trackpad" : "direct", emit: onAction, getZoom: () => view.zoom });
    const text = label(trackpad ? "trackpad.leave" : "trackpad.use");
    button.setAttribute("aria-pressed", String(trackpad));
    button.setAttribute("aria-label", text);
    button.setAttribute("title", text);
    button.classList.toggle("active", trackpad);
    surface.classList.toggle("trackpad-active", trackpad);
    if (trackpad && !pos) {
      const box = surfaceBox();
      place(box.left + box.width / 2, box.top + box.height / 2);
    }
    paintCursor();
    if (save) remember(trackpad);
  };

  const consume = (event) => {
    event.preventDefault();
    event.stopPropagation();
  };
  // Touches are caught on the whole page, not only on noVNC's box, so no layer over or beside the picture can swallow
  // them. The phone's own controls (buttons, key bar, typing field) keep their touches.
  const ownControl = (target) => Boolean(target?.closest?.("#mobile-controls, #mobile-key-bar, #mobile-keyboard-input"));
  const fingers = (event) =>
    Array.from(event.touches ?? [])
      .filter((t) => !ownControl(t.target))
      .map((t) => ({ id: t.identifier, x: t.clientX, y: t.clientY }));
  const onTouchStart = (event) => {
    documentTarget.documentElement?.classList.add("pm-touch-control");
    if (ownControl(event.target)) return;
    consume(event);
    const touches = fingers(event);
    engine.start(touches, clock());
    clearTimeout(holdTimer);
    if (touches.length === 1) holdTimer = setTimeout(() => engine.tick(clock()), TOUCH.holdMs + 20);
  };
  const onTouchMove = (event) => {
    if (ownControl(event.target)) return;
    consume(event);
    engine.move(fingers(event), clock());
  };
  const onTouchEnd = (event) => {
    if (ownControl(event.target)) return;
    consume(event);
    clearTimeout(holdTimer);
    engine.end(fingers(event), clock());
  };
  const onTouchCancel = (event) => {
    if (ownControl(event.target)) return;
    consume(event);
    clearTimeout(holdTimer);
    engine.cancel();
  };
  const onButtonClick = () => setMode(!trackpad);
  const onZoomReset = () => {
    view = { zoom: 1, x: 0, y: 0 };
    paintView();
  };
  const listen = { capture: true, passive: false };

  button.hidden = false;
  surface.classList.add("touch-control");
  // On a touch screen noVNC draws its own cursor (a fixed canvas on the page) at the point it is dispatched, which is the
  // zoom-corrected point, not the one on the glass. Ours sits on the real pointer, so this class (see embed.html) hides noVNC's.
  // Added on the first touch, not here: a touch-capable desktop with a mouse must keep noVNC's cursor visible.
  setMode(remembered(), false);
  button.addEventListener("click", onButtonClick);
  zoomButton?.addEventListener("click", onZoomReset);
  zoomButton?.setAttribute("aria-label", label("zoom.reset"));
  const viewport = windowTarget?.visualViewport;
  windowTarget?.addEventListener?.("resize", refit);
  viewport?.addEventListener?.("resize", refit);
  const observer = typeof windowTarget?.ResizeObserver === "function" ? new windowTarget.ResizeObserver(refit) : null;
  observer?.observe(surface);
  documentTarget.addEventListener("touchstart", onTouchStart, listen);
  documentTarget.addEventListener("touchmove", onTouchMove, listen);
  documentTarget.addEventListener("touchend", onTouchEnd, listen);
  documentTarget.addEventListener("touchcancel", onTouchCancel, listen);
  // A real mouse on a touch-capable PC brings its own cursor back.
  const onPointerMove = (event) => {
    if (event.pointerType === "mouse") documentTarget.documentElement?.classList.remove("pm-touch-control");
  };
  documentTarget.addEventListener("pointermove", onPointerMove);

  return () => {
    clearTimeout(holdTimer);
    release();
    documentTarget.removeEventListener("pointermove", onPointerMove);
    windowTarget?.removeEventListener?.("resize", refit);
    viewport?.removeEventListener?.("resize", refit);
    observer?.disconnect();
    button.removeEventListener("click", onButtonClick);
    zoomButton?.removeEventListener("click", onZoomReset);
    documentTarget.removeEventListener("touchstart", onTouchStart, listen);
    documentTarget.removeEventListener("touchmove", onTouchMove, listen);
    documentTarget.removeEventListener("touchend", onTouchEnd, listen);
    documentTarget.removeEventListener("touchcancel", onTouchCancel, listen);
    surface.classList.remove("trackpad-active", "touch-control");
    documentTarget.documentElement?.classList.remove("pm-touch-control");
    view = { zoom: 1, x: 0, y: 0 };
    paintView();
    if (cursor) cursor.hidden = true;
  };
}

// ---- keys ---------------------------------------------------------------------------------------------------------

/** Sticky modifiers, in the order they are pressed. */
export const MODIFIER_KEYS = {
  Control: [0xffe3, "ControlLeft"],
  Alt: [0xffe9, "AltLeft"],
  Shift: [0xffe1, "ShiftLeft"],
  Super: [0xffeb, "MetaLeft"],
};

const MOBILE_KEYS = {
  Escape: [0xff1b, "Escape"],
  Tab: [0xff09, "Tab"],
  Return: [0xff0d, "Enter"],
  Delete: [0xffff, "Delete"],
  Home: [0xff50, "Home"],
  End: [0xff57, "End"],
  PageUp: [0xff55, "PageUp"],
  PageDown: [0xff56, "PageDown"],
  ArrowLeft: [0xff51, "ArrowLeft"],
  ArrowUp: [0xff52, "ArrowUp"],
  ArrowRight: [0xff53, "ArrowRight"],
  ArrowDown: [0xff54, "ArrowDown"],
};
for (let n = 1; n <= 12; n += 1) MOBILE_KEYS[`F${n}`] = [0xffbd + n, `F${n}`];

/** One-tap combos on the key bar. */
export const COMBO_KEYS = {
  "Ctrl+C": { mods: ["Control"], key: [0x63, "KeyC"] },
  "Ctrl+V": { mods: ["Control"], key: [0x76, "KeyV"] },
  "Ctrl+Z": { mods: ["Control"], key: [0x7a, "KeyZ"] },
  "Ctrl+A": { mods: ["Control"], key: [0x61, "KeyA"] },
};

export { MOBILE_KEYS };

/** The latched modifiers: tapping one arms it for the next key, tapping it again disarms it. */
export function createModifierLatch() {
  const armed = new Set();
  return {
    toggle(name) {
      if (!MODIFIER_KEYS[name]) return false;
      if (armed.has(name)) armed.delete(name);
      else armed.add(name);
      return armed.has(name);
    },
    has: (name) => armed.has(name),
    /** The armed modifiers in press order. */
    active: () => Object.keys(MODIFIER_KEYS).filter((name) => armed.has(name)),
    clear: () => armed.clear(),
  };
}

/** The key events for one tap with modifiers held around it: [keysym, code, down][]. */
export function tapSequence(modifiers, keysym, code) {
  const mods = Object.keys(MODIFIER_KEYS)
    .filter((name) => modifiers.includes(name))
    .map((name) => MODIFIER_KEYS[name]);
  return [
    ...mods.map(([k, c]) => [k, c, true]),
    [keysym, code, true],
    [keysym, code, false],
    ...[...mods].reverse().map(([k, c]) => [k, c, false]),
  ];
}

function keyNameFromEvent(event) {
  const target = event?.target?.closest?.("[data-key]") || event?.target;
  const name = target?.getAttribute?.("data-key");
  return typeof name === "string" ? name : "";
}

/**
 * Connect a text field to noVNC so touch keyboards can type into the remote
 * desktop, and expose the key bar: sticky Ctrl / Alt / Shift / Win, Esc, Tab, Enter, editing and arrow keys, F1-F12, Ctrl+C/V/Z/A.
 * The native app sets `window.__pmSbxNativeKeys` and calls `pmSbxComputerKeyboard.run`.
 */
export function attachMobileKeyboard(
  rfb,
  {
    button,
    input,
    keyBar,
    Keyboard,
    backspaceKeysym,
    lookupKeysym,
    pasteText,
    documentTarget = globalThis.document,
    windowTarget = documentTarget?.defaultView ?? globalThis,
  },
) {
  if (!button || !input || !Keyboard || !documentTarget || rfb.viewOnly) return () => {};

  let lastValue = "";
  let composing = false;
  let closeOnButtonClick = false;
  const startState = { focusOnClick: rfb.focusOnClick, keyBarHidden: keyBar?.hidden, buttonHidden: button.hidden };
  const latch = createModifierLatch();
  let keyBarTouch = null;
  let keyboardTouchAt = 0;
  let keyTouchAt = 0;
  const pageChrome = !windowTarget?.__pmSbxNativeKeys;
  const visualViewport = windowTarget?.visualViewport;
  const viewportRoot = documentTarget.documentElement;
  const updateVisibleViewport = () => {
    if (documentTarget.activeElement !== input || !visualViewport) return;
    viewportRoot.style.setProperty("--mobile-visual-height", `${visualViewport.height}px`);
    viewportRoot.style.setProperty("--mobile-visual-top", `${visualViewport.offsetTop}px`);
  };
  // Backup for a keyboard closed without a blur (Android back): the viewport shrank while open, then grew back.
  let baseHeight = 0;
  let shrunk = false;
  const watchKeyboardGone = () => {
    if (documentTarget.activeElement !== input || !visualViewport) return;
    if (visualViewport.height < baseHeight - 120) shrunk = true;
    else if (shrunk) {
      shrunk = false;
      input.blur();
    }
  };
  const clearVisibleViewport = () => {
    viewportRoot.style.removeProperty("--mobile-visual-height");
    viewportRoot.style.removeProperty("--mobile-visual-top");
  };
  const resetInput = () => {
    input.value = "_".repeat(DEFAULT_INPUT_LENGTH - 1);
    lastValue = input.value;
  };
  const setOpen = (open) => {
    const text = label(open ? "keyboard.hide" : "keyboard.show");
    button.setAttribute("aria-pressed", String(open));
    button.setAttribute("aria-label", text);
    button.setAttribute("title", text);
    button.classList.toggle("active", open);
    viewportRoot.classList.toggle("mobile-keyboard-open", open);
    // The key bar lives only while the keyboard is open; arming a modifier is dropped when it goes away.
    if (pageChrome && keyBar) keyBar.hidden = !open;
    if (open) {
      baseHeight = visualViewport?.height ?? 0;
      shrunk = false;
    } else if (latch.active().length) {
      latch.clear();
      paintLatch();
    }
    // The capture field is invisible; screen readers only meet it while it takes typing.
    if (open) {
      input.removeAttribute("aria-hidden");
      updateVisibleViewport();
    } else {
      input.setAttribute("aria-hidden", "true");
      clearVisibleViewport();
    }
    rfb.focusOnClick = !open;
  };
  const namedKey = (name) => {
    if (name === "Backspace") return [backspaceKeysym, "Backspace"];
    return MOBILE_KEYS[name] ?? null;
  };
  const paintLatch = () => {
    for (const name of Object.keys(MODIFIER_KEYS)) {
      const key = keyBar?.querySelector?.(`[data-key="${name}"]`);
      key?.setAttribute?.("aria-pressed", String(latch.has(name)));
      key?.classList?.toggle?.("active", latch.has(name));
    }
  };
  // One key tap with the armed modifiers (and any the caller adds) held around it; arming is used up by the tap.
  const sendTap = (keysym, code, extraMods = []) => {
    if (keysym == null) return;
    const mods = [...new Set([...latch.active(), ...extraMods])];
    for (const [key, keyCode, down] of tapSequence(mods, keysym, code)) rfb.sendKey(key, keyCode, down);
    if (latch.active().length) {
      latch.clear();
      paintLatch();
    }
  };
  const insertText = (text, extraMods) => {
    if (typeof text !== "string" || !text) return;
    for (const character of text) {
      if (character === "\n" || character === "\r") {
        const key = namedKey("Return");
        sendTap(key[0], key[1], extraMods);
        continue;
      }
      sendTap(lookupKeysym(character.codePointAt(0)), undefined, extraMods);
    }
  };
  const repeatBackspace = (count) => {
    const times = Number(count);
    if (!Number.isInteger(times) || times < 1) return;
    const capped = Math.min(times, 500);
    for (let index = 0; index < capped; index += 1) rfb.sendKey(backspaceKeysym, "Backspace");
  };
  // The native app asks for modifiers as `control: true` or `mods: ["Alt", ...]`.
  const commandMods = (command) => [
    ...(command.control === true ? ["Control"] : []),
    ...(Array.isArray(command.mods) ? command.mods.filter((name) => MODIFIER_KEYS[name]) : []),
  ];
  const run = (command) => {
    if (!command || typeof command !== "object") return;
    if (command.type === "text" || command.type === "char") {
      insertText(command.text, commandMods(command));
      return;
    }
    if (command.type === "backspace") {
      repeatBackspace(command.count);
      return;
    }
    if (command.type !== "key") return;
    const key = namedKey(command.name);
    if (!key) return;
    sendTap(key[0], key[1], commandMods(command));
  };
  const show = () => {
    try {
      input.focus({ preventScroll: true });
    } catch {
      input.focus();
    }
    const length = input.value.length;
    input.setSelectionRange?.(length, length);
  };
  const hide = () => input.blur();
  const onButtonPressStart = () => {
    if (documentTarget.activeElement === input) closeOnButtonClick = true;
  };
  const toggleKeyboard = () => {
    const shouldHide = closeOnButtonClick || documentTarget.activeElement === input;
    closeOnButtonClick = false;
    if (shouldHide) hide();
    else show();
  };
  // iOS only shows the keyboard when focus happens inside the touch, and click is too late.
  const onKeyboardTouchEnd = (event) => {
    keyboardTouchAt = Date.now();
    if (event.cancelable) event.preventDefault();
    toggleKeyboard();
  };
  const onKeyboardClick = () => {
    if (Date.now() - keyboardTouchAt < 700) return;
    toggleKeyboard();
  };
  const onFocus = () => setOpen(true);
  const onBlur = () => setOpen(false);
  // An IME (zh-TW and the like) rewrites the field while the person is still choosing; only the finished text is sent.
  const onInput = (event) => {
    if (composing || event.isComposing) return;
    sync(event.target.value, event.target.selectionStart, event.inputType);
  };
  const onCompositionStart = () => {
    composing = true;
  };
  const onCompositionEnd = () => {
    composing = false;
    sync(input.value, input.selectionStart); // nothing new if the browser already sent the last input event
  };
  const sync = (newValue, selectionStart, inputType) => {
    if (!lastValue) resetInput();
    const changes = mobileInputChanges(lastValue, newValue, selectionStart);
    if (
      typeof pasteText === "function" &&
      inputType === "insertFromPaste" &&
      changes.text &&
      pasteText(changes.text)
    ) {
      resetInput();
      return;
    }
    repeatBackspace(changes.backspaces);
    insertText(changes.text, []);

    if (newValue.length > 2 * DEFAULT_INPUT_LENGTH) {
      resetInput();
    } else if (newValue.length < 1) {
      resetInput();
      input.blur();
      setTimeout(() => input.focus(), 0);
    } else {
      lastValue = newValue;
    }
  };
  const activateKey = (name) => {
    if (MODIFIER_KEYS[name]) {
      latch.toggle(name);
      paintLatch();
      return;
    }
    const combo = COMBO_KEYS[name];
    if (combo) {
      sendTap(combo.key[0], combo.key[1], combo.mods);
      return;
    }
    const key = namedKey(name);
    if (!key) return;
    sendTap(key[0], key[1], []);
  };
  // pointerdown/mousedown are held back so tapping a key never takes focus from the text field. touchstart is left
  // alone: the bar scrolls sideways, and a key only fires on a touch that ended near where it began.
  const onKeyPointerDown = (event) => {
    if (!keyNameFromEvent(event)) return;
    event.preventDefault();
  };
  const onKeyTouchStart = (event) => {
    const touch = event.touches?.[0];
    keyBarTouch = touch ? { x: touch.clientX, y: touch.clientY } : null;
  };
  const onKeyTouchEnd = (event) => {
    const name = keyNameFromEvent(event);
    if (!name) return;
    keyTouchAt = Date.now();
    if (event.cancelable) event.preventDefault();
    const touch = event.changedTouches?.[0];
    if (keyBarTouch && touch && Math.hypot(touch.clientX - keyBarTouch.x, touch.clientY - keyBarTouch.y) > 10) return;
    activateKey(name);
  };
  const onKeyClick = (event) => {
    const name = keyNameFromEvent(event);
    if (!name || Date.now() - keyTouchAt < 700) return;
    event.preventDefault?.();
    activateKey(name);
  };
  const isChromeTarget = (target) => {
    if (target === button || button.contains?.(target)) return true;
    if (button.parentElement?.contains?.(target)) return true;
    if (keyBar && (target === keyBar || keyBar.contains?.(target))) return true;
    return false;
  };
  const keepOpen = (event) => {
    if (documentTarget.activeElement !== input) return;
    // Let chrome controls (keyboard, paste, trackpad, keys) receive the tap.
    if (isChromeTarget(event.target)) return;
    event.preventDefault();
  };
  // Touch/pointer first: blur can run before a synthesized mousedown on mobile.
  const keepOpenEvents = ["pointerdown", "touchstart", "mousedown"];

  button.setAttribute("aria-label", label("keyboard.show"));
  button.setAttribute("title", label("keyboard.show"));
  resetInput();
  const keyboard = new Keyboard(input);
  keyboard.onkeyevent = (keysym, code, down) => rfb.sendKey(keysym, code, down);
  keyboard.grab();
  if (pageChrome) {
    button.hidden = false;
  } else {
    input.setAttribute("aria-hidden", "true");
  }
  if (windowTarget) windowTarget.pmSbxComputerKeyboard = { run };
  for (const type of keepOpenEvents) button.addEventListener(type, onButtonPressStart);
  button.addEventListener("touchend", onKeyboardTouchEnd, { passive: false });
  button.addEventListener("click", onKeyboardClick);
  input.addEventListener("input", onInput);
  input.addEventListener("compositionstart", onCompositionStart);
  input.addEventListener("compositionend", onCompositionEnd);
  input.addEventListener("focus", onFocus);
  input.addEventListener("blur", onBlur);
  if (keyBar) {
    for (const type of ["pointerdown", "mousedown"]) {
      keyBar.addEventListener(type, onKeyPointerDown, { passive: false });
    }
    keyBar.addEventListener("touchstart", onKeyTouchStart, { passive: true });
    keyBar.addEventListener("touchend", onKeyTouchEnd, { passive: false });
    keyBar.addEventListener("click", onKeyClick);
  }
  visualViewport?.addEventListener("resize", updateVisibleViewport);
  visualViewport?.addEventListener("resize", watchKeyboardGone);
  visualViewport?.addEventListener("scroll", updateVisibleViewport);
  for (const type of keepOpenEvents) {
    documentTarget.documentElement.addEventListener(type, keepOpen, true);
  }

  return () => {
    keyboard.ungrab?.();
    for (const type of keepOpenEvents) button.removeEventListener(type, onButtonPressStart);
    button.removeEventListener("touchend", onKeyboardTouchEnd);
    button.removeEventListener("click", onKeyboardClick);
    input.removeEventListener("input", onInput);
    input.removeEventListener("compositionstart", onCompositionStart);
    input.removeEventListener("compositionend", onCompositionEnd);
    input.removeEventListener("focus", onFocus);
    input.removeEventListener("blur", onBlur);
    if (keyBar) {
      for (const type of ["pointerdown", "mousedown"]) keyBar.removeEventListener(type, onKeyPointerDown);
      keyBar.removeEventListener("touchstart", onKeyTouchStart);
      keyBar.removeEventListener("touchend", onKeyTouchEnd);
      keyBar.removeEventListener("click", onKeyClick);
    }
    visualViewport?.removeEventListener("resize", updateVisibleViewport);
    visualViewport?.removeEventListener("resize", watchKeyboardGone);
    visualViewport?.removeEventListener("scroll", updateVisibleViewport);
    viewportRoot.classList.remove("mobile-keyboard-open");
    clearVisibleViewport();
    for (const type of keepOpenEvents) {
      documentTarget.documentElement.removeEventListener(type, keepOpen, true);
    }
    if (windowTarget) delete windowTarget.pmSbxComputerKeyboard;
    // Put back what attach changed, so the screen still takes focus on click and the key bar is not left showing.
    rfb.focusOnClick = startState.focusOnClick;
    if (keyBar) keyBar.hidden = startState.keyBarHidden;
    button.hidden = startState.buttonHidden;
    latch.clear();
  };
}
