// @vitest-environment jsdom
// The phone take-over of the viewer page (packages/potato-sandbox/viewer/mobile-keyboard.js): the gesture -> mouse/wheel
// mapping (pure), sticky modifiers, and that a view-only page never sends input.
import { describe, expect, it, vi } from 'vitest';
import {
  attachMobileKeyboard,
  attachTouchControl,
  clampView,
  COMBO_KEYS,
  createGestureEngine,
  createModifierLatch,
  label,
  MOBILE_KEYS,
  panView,
  pickLanguage,
  pointerGain,
  tapSequence,
  toDispatchPoint,
  TOUCH,
  wheelDelta,
  zoomAbout,
  type GestureAction,
} from '../../../potato-sandbox/viewer/mobile-keyboard.js';

const f = (...pts: [number, number][]) => pts.map(([x, y], id) => ({ id, x, y }));

function engine(mode: 'trackpad' | 'direct', zoom = 1) {
  const actions: GestureAction[] = [];
  const e = createGestureEngine({ mode, emit: (a) => actions.push(a), getZoom: () => zoom });
  return { e, actions };
}

describe('gestures: trackpad mode', () => {
  it('a drag moves the pointer (faster swipes go further) and does not click', () => {
    const { e, actions } = engine('trackpad');
    e.start(f([100, 100]), 0);
    e.move(f([120, 100]), 100);
    e.move(f([140, 100]), 200);
    e.end([], 210);
    expect(actions.map((a) => a.type)).toEqual(['move', 'move']);
    const slow = pointerGain(10, 0, 100);
    const fast = pointerGain(10, 0, 5);
    expect(fast.dx).toBeGreaterThan(slow.dx);
    expect(slow.dx).toBeGreaterThan(10);
  });
  it('tap = left click, a quick second tap = count 2 (double click), two-finger tap = right click', () => {
    const { e, actions } = engine('trackpad');
    e.start(f([50, 50]), 0);
    e.end([], 80);
    e.start(f([300, 400]), 200);
    e.end([], 270);
    expect(actions).toEqual([
      { type: 'click', button: 1, count: 1 },
      { type: 'click', button: 1, count: 2 },
    ]);
    actions.length = 0;
    e.start(f([100, 100], [160, 100]), 1000);
    e.end(f([160, 100]), 1080);
    e.end([], 1090);
    expect(actions).toEqual([{ type: 'click', button: 2, count: 1 }]);
  });
  it('a slow second tap is a new single click', () => {
    const { e, actions } = engine('trackpad');
    e.start(f([50, 50]), 0);
    e.end([], 80);
    e.start(f([50, 50]), 900);
    e.end([], 960);
    expect(actions.map((a) => (a as { count: number }).count)).toEqual([1, 1]);
  });
  it('hold then drag = button held while the pointer moves, released at the end', () => {
    const { e, actions } = engine('trackpad');
    e.start(f([100, 100]), 0);
    e.tick(100);
    expect(actions).toEqual([]);
    e.tick(TOUCH.holdMs + 1);
    e.move(f([140, 100]), 700);
    e.end([], 800);
    expect(actions.map((a) => a.type)).toEqual(['down', 'move', 'up']);
    expect(actions[0]).toEqual({ type: 'down', button: 1 });
  });
  it('two-finger drag scrolls (natural direction) and never clicks', () => {
    const { e, actions } = engine('trackpad');
    e.start(f([100, 100], [160, 100]), 0);
    e.move(f([100, 140], [160, 140]), 50);
    e.end(f([160, 140]), 100);
    e.end([], 110);
    expect(actions).toEqual([{ type: 'scroll', dx: 0, dy: 40, at: { x: 130, y: 140 } }]);
    // fingers down 40px -> wheel up (negative deltaY): noVNC sends button 4
    expect(wheelDelta(0, 40).deltaY).toBeLessThan(0);
    expect(wheelDelta(40, 0).deltaX).toBeLessThan(0);
  });
});

describe('gestures: direct mode', () => {
  it('tap clicks where the finger is; double tap counts 2; hold right-clicks once', () => {
    const { e, actions } = engine('direct');
    e.start(f([30, 40]), 0);
    e.end([], 60);
    e.start(f([32, 41]), 150);
    e.end([], 200);
    expect(actions).toEqual([
      { type: 'click', button: 1, count: 1, at: { x: 30, y: 40 } },
      { type: 'click', button: 1, count: 2, at: { x: 30, y: 40 } },
    ]);
    actions.length = 0;
    e.start(f([200, 200]), 5000);
    e.tick(5000 + TOUCH.holdMs + 5);
    e.move(f([260, 260]), 5600);
    e.end([], 5700);
    expect(actions).toEqual([{ type: 'click', button: 2, count: 1, at: { x: 200, y: 200 } }]);
  });
  it('one-finger drag drags from where it began; when zoomed it pans the view only', () => {
    const a = engine('direct');
    a.e.start(f([100, 100]), 0);
    a.e.move(f([130, 100]), 50);
    a.e.end([], 80);
    expect(a.actions.map((x) => x.type)).toEqual(['moveTo', 'down', 'moveTo', 'up']);
    expect(a.actions[0]).toEqual({ type: 'moveTo', x: 100, y: 100 });
    const b = engine('direct', 2);
    b.e.start(f([100, 100]), 0);
    b.e.move(f([130, 100]), 50);
    b.e.end([], 80);
    expect(b.actions).toEqual([{ type: 'pan', dx: 30, dy: 0 }]);
  });
  it('pinch zooms the view (and pans with its centre); two-finger drag scrolls', () => {
    const a = engine('direct');
    a.e.start(f([100, 100], [140, 100]), 0);
    a.e.move(f([80, 100], [160, 100]), 50);
    expect(a.actions[0]).toEqual({ type: 'zoom', factor: 2, cx: 120, cy: 100 });
    expect(a.actions.every((x) => x.type === 'zoom' || x.type === 'pan')).toBe(true);
    const b = engine('direct');
    b.e.start(f([100, 100], [140, 100]), 0);
    b.e.move(f([100, 160], [140, 160]), 50);
    expect(b.actions[0].type).toBe('scroll');
  });
  it('a cancelled touch lets go of a held button', () => {
    const { e, actions } = engine('direct');
    e.start(f([100, 100]), 0);
    e.move(f([140, 100]), 30);
    e.cancel();
    expect(actions.map((x) => x.type)).toEqual(['moveTo', 'down', 'moveTo', 'up']);
  });
});

describe('view maths', () => {
  it('zoom keeps the pinch point, stays inside 1x..4x and covers the surface', () => {
    const v = zoomAbout({ zoom: 1, x: 0, y: 0 }, 2, 200, 100, 400, 200);
    expect(v).toEqual({ zoom: 2, x: -200, y: -100 });
    expect(zoomAbout(v, 100, 0, 0, 400, 200).zoom).toBe(TOUCH.maxZoom);
    expect(zoomAbout(v, 0.1, 0, 0, 400, 200)).toEqual({ zoom: 1, x: 0, y: 0 });
    expect(panView(v, 500, 500, 400, 200)).toEqual({ zoom: 2, x: 0, y: 0 });
  });
  it('near fit snaps to fit and a stale view is clamped when the surface shrinks', () => {
    expect(clampView({ zoom: 1.01, x: -7, y: -3 }, 400, 200)).toEqual({ zoom: 1, x: 0, y: 0 });
    expect(clampView({ zoom: 0.5, x: 30, y: 30 }, 400, 200)).toEqual({ zoom: 1, x: 0, y: 0 });
    // panned hard to the far corner at 3x on a 400x400 surface, then the surface shrinks to 400x300
    expect(clampView({ zoom: 3, x: -800, y: -800 }, 400, 300)).toEqual({ zoom: 3, x: -800, y: -600 });
    expect(clampView({ zoom: 3, x: 50, y: -2000 }, 400, 300)).toEqual({ zoom: 3, x: 0, y: -600 });
  });
  it('a zoomed point is pulled back to the canvas layout size so noVNC maps it right', () => {
    const bounds = { left: -200, top: -100, width: 800, height: 400 }; // canvas laid out 400x200, zoomed 2x
    expect(toDispatchPoint(200, 100, bounds, 400, 200)).toEqual({ x: 0, y: 0 });
    expect(toDispatchPoint(-200, -100, bounds, 400, 200)).toEqual({ x: -200, y: -100 });
    expect(toDispatchPoint(5, 5, { left: 0, top: 0, width: 400, height: 200 }, 400, 200)).toEqual({ x: 5, y: 5 });
  });
});

describe('keys', () => {
  it('has the whole key bar, F1-F12 and the four combos', () => {
    for (const name of ['Escape', 'Tab', 'Return', 'Delete', 'Home', 'End', 'PageUp', 'PageDown', 'ArrowLeft', 'F1', 'F9', 'F12']) expect(MOBILE_KEYS[name]).toBeTruthy();
    expect(MOBILE_KEYS.F1).toEqual([0xffbe, 'F1']);
    expect(MOBILE_KEYS.F12[0]).toBe(0xffc9);
    expect(Object.keys(COMBO_KEYS)).toEqual(['Ctrl+C', 'Ctrl+V', 'Ctrl+Z', 'Ctrl+A']);
  });
  it('a modifier armed with one tap applies to the next key only, in press order, and can be disarmed', () => {
    const latch = createModifierLatch();
    expect(latch.toggle('Shift')).toBe(true);
    expect(latch.toggle('Control')).toBe(true);
    expect(latch.active()).toEqual(['Control', 'Shift']);
    expect(latch.toggle('Shift')).toBe(false);
    expect(latch.toggle('Nope')).toBe(false);
    const seq = tapSequence(latch.active(), 0x63, 'KeyC');
    expect(seq).toEqual([[0xffe3, 'ControlLeft', true], [0x63, 'KeyC', true], [0x63, 'KeyC', false], [0xffe3, 'ControlLeft', false]]);
    latch.clear();
    expect(latch.active()).toEqual([]);
    expect(tapSequence([], 0xff0d, 'Enter')).toEqual([[0xff0d, 'Enter', true], [0xff0d, 'Enter', false]]);
    expect(tapSequence(['Alt', 'Super', 'Control'], 1, 'x').map((e) => e[0])).toEqual([0xffe3, 0xffe9, 0xffeb, 1, 1, 0xffeb, 0xffe9, 0xffe3]);
  });
  it('labels follow the phone language rule', () => {
    expect(pickLanguage('zh-TW')).toBe('zh');
    expect(pickLanguage('zh')).toBe('zh');
    expect(pickLanguage('en-US')).toBe('en');
    expect(label('trackpad.use', 'en')).toBe('Use trackpad');
    expect(label('trackpad.use', 'zh')).toBe('改用觸控板');
  });
});

// ---- the DOM layer, against a fake noVNC ----
function rig(viewOnly: boolean) {
  document.body.innerHTML = `<div id="screen"><div><canvas></canvas></div></div>
    <div id="bar"><button data-key="Control"></button><button data-key="Ctrl+C"></button><button data-key="F1"></button><button data-key="Return"></button></div>
    <button id="tp"></button><button id="kb"></button><textarea id="in"></textarea>`;
  const surface = document.getElementById('screen') as HTMLElement;
  const canvas = surface.querySelector('canvas') as HTMLCanvasElement;
  const rect = { left: 0, top: 0, right: 400, bottom: 200, width: 400, height: 200, x: 0, y: 0, toJSON() {} };
  canvas.getBoundingClientRect = () => rect as DOMRect;
  surface.getBoundingClientRect = () => rect as DOMRect;
  Object.defineProperty(canvas, 'offsetWidth', { value: 400 });
  Object.defineProperty(canvas, 'offsetHeight', { value: 200 });
  const seen: string[] = [];
  for (const t of ['mousedown', 'mouseup', 'mousemove', 'wheel']) canvas.addEventListener(t, (e) => seen.push(`${e.type}:${(e as MouseEvent).buttons}`));
  const rfb = { viewOnly, sendKey: vi.fn(), showDotCursor: false };
  const touch = (type: string, pts: [number, number][]) => {
    const touches = pts.map(([x, y], i) => ({ identifier: i, clientX: x, clientY: y, target: canvas }));
    const ev = new Event(type, { bubbles: true, cancelable: true }) as Event & { touches: unknown[] };
    ev.touches = touches;
    canvas.dispatchEvent(ev);
  };
  return { rfb, surface, canvas, seen, touch };
}
const storage = () => ({ getItem: () => null, setItem: vi.fn() });
const keyboardOptions = () => ({
  button: document.getElementById('kb'),
  input: document.getElementById('in'),
  keyBar: document.getElementById('bar'),
  Keyboard: class {
    grab() {}
  },
  backspaceKeysym: 0xff08,
  lookupKeysym: (c: number) => c,
});

describe('view-only is inert', () => {
  it('a view-only page attaches nothing: touches are not consumed and no input is sent', () => {
    const r = rig(true);
    attachTouchControl(r.rfb, { button: document.getElementById('tp'), surface: r.surface, storage: storage() });
    r.touch('touchstart', [[50, 50]]);
    r.touch('touchend', []);
    expect(r.seen).toEqual([]);
    expect(r.surface.classList.contains('touch-control')).toBe(false);
    attachMobileKeyboard(r.rfb, keyboardOptions());
    (document.querySelector('[data-key="Ctrl+C"]') as HTMLElement).click();
    expect(r.rfb.sendKey).not.toHaveBeenCalled();
  });
  it('control flipped to view-only after attaching stops every action', () => {
    const r = rig(false);
    attachTouchControl(r.rfb, { button: document.getElementById('tp'), surface: r.surface, storage: storage() });
    r.touch('touchstart', [[50, 50]]);
    r.touch('touchend', []);
    expect(r.seen).toEqual(['mousemove:0', 'mousedown:1', 'mouseup:0']);
    r.seen.length = 0;
    r.rfb.viewOnly = true;
    r.touch('touchstart', [[50, 50]]);
    r.touch('touchend', []);
    r.touch('touchstart', [[50, 50], [90, 50]]);
    r.touch('touchmove', [[50, 90], [90, 90]]);
    expect(r.seen).toEqual([]);
  });
  it('control mode: a two-finger scroll reaches the canvas as a wheel and the trackpad choice is remembered', () => {
    const r = rig(false);
    const store = storage();
    attachTouchControl(r.rfb, { button: document.getElementById('tp'), surface: r.surface, storage: store });
    r.touch('touchstart', [[10, 10], [60, 10]]);
    r.touch('touchmove', [[10, 50], [60, 50]]);
    expect(r.seen).toEqual(['wheel:0']);
    (document.getElementById('tp') as HTMLElement).click();
    expect(store.setItem).toHaveBeenCalledWith('pm-sbx-trackpad', '1');
  });
});

describe('key bar through the keyboard attach', () => {
  it('sticky Ctrl then a key sends Ctrl around it once; Ctrl+C and F1 are single taps', () => {
    const r = rig(false);
    attachMobileKeyboard(r.rfb, keyboardOptions());
    const click = (k: string) => (document.querySelector(`[data-key="${k}"]`) as HTMLElement).click();
    click('Control');
    expect(document.querySelector('[data-key="Control"]')?.getAttribute('aria-pressed')).toBe('true');
    click('F1');
    expect(r.rfb.sendKey.mock.calls).toEqual([[0xffe3, 'ControlLeft', true], [0xffbe, 'F1', true], [0xffbe, 'F1', false], [0xffe3, 'ControlLeft', false]]);
    expect(document.querySelector('[data-key="Control"]')?.getAttribute('aria-pressed')).toBe('false');
    r.rfb.sendKey.mockClear();
    click('Return');
    expect(r.rfb.sendKey.mock.calls).toEqual([[0xff0d, 'Enter', true], [0xff0d, 'Enter', false]]);
    r.rfb.sendKey.mockClear();
    click('Ctrl+C');
    expect(r.rfb.sendKey.mock.calls).toEqual([[0xffe3, 'ControlLeft', true], [0x63, 'KeyC', true], [0x63, 'KeyC', false], [0xffe3, 'ControlLeft', false]]);
    (window as unknown as { pmSbxComputerKeyboard: { run(c: unknown): void } }).pmSbxComputerKeyboard.run({ type: 'key', name: 'Tab', control: true });
    expect(r.rfb.sendKey).toHaveBeenCalledWith(0xff09, 'Tab', true);
  });
});

describe('key bar shows only while the keyboard is open', () => {
  it('is hidden at the start, shown on focus, hidden on blur, and a pending Ctrl is released', () => {
    const r = rig(false);
    const bar = document.getElementById('bar') as HTMLElement;
    const input = document.getElementById('in') as HTMLInputElement;
    bar.hidden = true;
    attachMobileKeyboard(r.rfb, keyboardOptions());
    expect(bar.hidden).toBe(true);
    input.focus();
    expect(bar.hidden).toBe(false);
    (document.querySelector('[data-key="Control"]') as HTMLElement).click();
    expect(document.querySelector('[data-key="Control"]')?.getAttribute('aria-pressed')).toBe('true');
    input.blur();
    expect(bar.hidden).toBe(true);
    expect(document.querySelector('[data-key="Control"]')?.getAttribute('aria-pressed')).toBe('false');
  });

  it('a viewport that shrank and grew back closes the keyboard (Android back)', () => {
    const r = rig(false);
    const bar = document.getElementById('bar') as HTMLElement;
    const input = document.getElementById('in') as HTMLInputElement;
    const listeners: Record<string, () => void> = {};
    const vv = { height: 800, offsetTop: 0, addEventListener: (t: string, f: () => void) => { listeners[t] = f; }, removeEventListener() {} };
    const win = Object.assign(Object.create(window), { visualViewport: vv });
    attachMobileKeyboard(r.rfb, { ...keyboardOptions(), windowTarget: win });
    input.focus();
    expect(bar.hidden).toBe(false);
    vv.height = 450; listeners.resize();
    expect(bar.hidden).toBe(false);
    vv.height = 800; listeners.resize();
    expect(bar.hidden).toBe(true);
  });
});

describe('keyboard attach: detach and IME', () => {
  it('detach puts back focusOnClick and the key bar state', () => {
    const r = rig(false);
    const rfb = Object.assign(r.rfb, { focusOnClick: true });
    const bar = document.getElementById('bar') as HTMLElement;
    bar.hidden = true;
    const detach = attachMobileKeyboard(rfb, keyboardOptions());
    (document.getElementById('in') as HTMLInputElement).focus();
    expect(rfb.focusOnClick).toBe(false);
    expect(bar.hidden).toBe(false);
    detach();
    expect(rfb.focusOnClick).toBe(true);
    expect(bar.hidden).toBe(true);
  });
  it('text being composed is sent once, when the composition ends', () => {
    const r = rig(false);
    const input = document.getElementById('in') as HTMLTextAreaElement;
    attachMobileKeyboard(r.rfb, keyboardOptions());
    const start = input.value;
    input.dispatchEvent(new Event('compositionstart'));
    for (const typed of ['ㄋ', '你']) {
      input.value = start + typed;
      input.dispatchEvent(new Event('input', { bubbles: true }));
    }
    expect(r.rfb.sendKey).not.toHaveBeenCalled();
    input.dispatchEvent(new Event('compositionend'));
    const downs = r.rfb.sendKey.mock.calls.filter((c: unknown[]) => c[2] === true).map((c: unknown[]) => c[0]);
    expect(downs).toEqual([0x4f60]);
    input.dispatchEvent(new Event('input', { bubbles: true })); // a browser that fires input after compositionend
    expect(r.rfb.sendKey.mock.calls.filter((c: unknown[]) => c[2] === true)).toHaveLength(1);
  });
  it('a direct double tap clicks the same spot twice', () => {
    const { e, actions } = engine('direct');
    e.start(f([100, 100]), 0);
    e.end([], 50);
    e.start(f([112, 106]), 150);
    e.end([], 200);
    expect(actions.map((a) => (a as { at: unknown }).at)).toEqual([{ x: 100, y: 100 }, { x: 100, y: 100 }]);
  });
});

describe('trackpad cursor stays on the picture when the view zooms', () => {
  it('the overlay keeps its spot on the picture and the guest is moved to it', () => {
    const r = rig(false);
    const inner = r.surface.firstElementChild as HTMLElement;
    // the canvas rect follows the zoom transform, like a real browser
    r.canvas.getBoundingClientRect = () => {
      const m = /translate\((-?[\d.]+)px, (-?[\d.]+)px\) scale\(([\d.]+)\)/.exec(inner.style.transform);
      const [x, y, z] = m ? [Number(m[1]), Number(m[2]), Number(m[3])] : [0, 0, 1];
      return { left: x, top: y, right: x + 400 * z, bottom: y + 200 * z, width: 400 * z, height: 200 * z, x, y, toJSON() {} } as DOMRect;
    };
    const cursor = document.createElement('div');
    document.body.append(cursor);
    const at: { x: number; y: number }[] = [];
    r.canvas.addEventListener('mousemove', (e) => at.push({ x: (e as MouseEvent).clientX, y: (e as MouseEvent).clientY }));
    attachTouchControl(r.rfb, { button: document.getElementById('tp'), surface: r.surface, cursor, zoomButton: document.createElement('button'), storage: { getItem: () => '1', setItem: vi.fn() } });
    const spot = () => /translate\((-?[\d.]+)px, (-?[\d.]+)px\)/.exec(cursor.style.transform)!.slice(1).map(Number);
    const before = spot(); // starts in the middle of the picture
    expect(before).toEqual([200, 100]);
    r.touch('touchstart', [[150, 100], [250, 100]]);
    r.touch('touchmove', [[100, 100], [300, 100]]); // pinch out about (200,100)
    r.touch('touchend', []);
    expect(inner.style.transform).toContain('scale(');
    expect(spot()).toEqual([200, 100]); // the picture centre stayed under the pinch point, and the cursor stayed on it
    const last = at[at.length - 1];
    expect(last).toEqual({ x: 0, y: 0 }); // pulled back for noVNC: (0 - rect.left) is the middle of the canvas again
  });
});

describe('one cursor only', () => {
  it('touch control marks the page on the first touch, not on attach, and a mouse move unmarks it', () => {
    document.documentElement.classList.remove('pm-touch-control'); // earlier tests may leave it set
    const r = rig(false);
    const detach = attachTouchControl(r.rfb, { button: document.getElementById('tp'), surface: r.surface, storage: storage() });
    const marked = () => document.documentElement.classList.contains('pm-touch-control');
    expect(marked()).toBe(false); // a touch-capable PC with a mouse keeps noVNC's cursor
    r.touch('touchstart', [[50, 50]]);
    r.touch('touchend', []);
    expect(marked()).toBe(true);
    const mouseMove = new Event('pointermove', { bubbles: true });
    Object.defineProperty(mouseMove, 'pointerType', { value: 'mouse' });
    document.dispatchEvent(mouseMove);
    expect(marked()).toBe(false);
    r.touch('touchstart', [[50, 50]]);
    r.touch('touchend', []);
    detach();
    expect(marked()).toBe(false);
  });
  it('a view-only page never marks the page (noVNC keeps its cursor)', () => {
    document.documentElement.classList.remove('pm-touch-control'); // earlier tests may leave it set
    const r = rig(true);
    attachTouchControl(r.rfb, { button: document.getElementById('tp'), surface: r.surface, storage: storage() });
    expect(document.documentElement.classList.contains('pm-touch-control')).toBe(false);
  });
});
