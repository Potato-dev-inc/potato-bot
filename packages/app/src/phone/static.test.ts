// @vitest-environment jsdom
import { describe, it, expect, vi } from 'vitest';
import { readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
// @ts-ignore plain JS module
import { en, zh, pickLang, setLang, t, fmtMoney, fmtTime, NOTES, noteText, replyText } from '../../phone/i18n.js';
import { ZH_TW_POTATO_NOTES } from '../locales/zh-TW.potato-notes';

const dir = join(__dirname, '..', '..', 'phone');
const read = (f: string) => readFileSync(join(dir, f), 'utf8');

describe('i18n notes', () => {
  it('the phone knows the same notes as the desktop', () => {
    expect(Object.fromEntries(NOTES)).toEqual(ZH_TW_POTATO_NOTES);
  });
  it('the reasons on cards are translated on the phone and the PC, also two risks at once', () => {
    const why = 'This command pushes to a remote and changes something in its computer.';
    setLang('zh');
    expect(noteText(why)).toBe('這個指令會推送到遠端，也會更動它電腦裡的東西。');
    expect(noteText('This command reads from your Gmail account.')).toBe('這個指令會讀取你的 Gmail 帳號。');
    expect(noteText('This is a free sentence.')).toBe('This is a free sentence.');
    expect(noteText('Goal: tidy. 2 steps were finished. Keep going gives it 2 hours more.')).toBe('目標：tidy。已完成 2 步。按「繼續」會再給它 2 小時。');
    setLang('en');
    expect(noteText(why)).toBe(why);
  });
  it('a Traditional Chinese phone shows notes in Chinese and leaves English and unknown lines alone', () => {
    setLang('zh');
    expect(noteText("Mochi's brain stopped before it answered.")).toBe('Mochi 的大腦在回答之前就停了。');
    expect(noteText("Mochi's job stopped: it reached the time limit of 2 hours. 3 steps were finished.")).toBe('Mochi 的工作停了：已達到時間上限（2 小時）。已完成 3 步。');
    expect(noteText('Some line nobody translated.')).toBe('Some line nobody translated.');
    expect(replyText('Half\n\n(Stopped before it finished.)')).toBe('Half\n\n（還沒做完就停了。）');
    expect(replyText('Skipped while paused: x')).toBe('Skipped while paused: x');
    expect(replyText('Long\n\n(The answer was cut. Ask me to go on.)')).toBe('Long\n\n（回答太長，後面被截掉了。可以請我接著說。）');
    expect(replyText('Agy was not found on this computer.')).toBe('這台電腦找不到 Agy。');
    setLang('en');
    expect(noteText("Mochi's brain stopped before it answered.")).toBe("Mochi's brain stopped before it answered.");
    expect(replyText('Half\n\n(Stopped before it finished.)')).toBe('Half\n\n(Stopped before it finished.)');
  });
});

describe('i18n', () => {
  it('both tables have exactly the same keys', () => {
    expect(Object.keys(zh).sort()).toEqual(Object.keys(en).sort());
  });
  it('both tables keep the same {placeholders}', () => {
    const ph = (s: string) => (s.match(/\{\w+\}/g) || []).sort().join(',');
    for (const k of Object.keys(en)) expect(ph(zh[k]), k).toBe(ph(en[k]));
  });
  it('no empty strings', () => {
    for (const k of Object.keys(en)) { expect(en[k].length).toBeGreaterThan(0); expect(zh[k].length).toBeGreaterThan(0); }
  });
  it('every zh-* locale picks Traditional Chinese, the rest English', () => {
    for (const l of ['zh-TW', 'zh-Hant', 'zh-HK', 'zh-CN', 'zh', 'ZH-tw', 'zh_TW']) expect(pickLang(l), l).toBe('zh');
    for (const l of ['en-US', 'ja', 'de-DE', '', undefined, 'zhx']) expect(pickLang(l), String(l)).toBe('en');
  });
  it('t() substitutes params and falls back to the key', () => {
    setLang('en');
    expect(t('pc.status', { name: 'Home' })).toBe('PC: Home');
    expect(t('no.such.key')).toBe('no.such.key');
    setLang('zh');
    expect(t('pc.status', { name: 'Home' })).toBe('電腦：Home');
    setLang('en');
  });
  it('formats money and time', () => {
    setLang('en');
    expect(fmtMoney(1_230_000_000)).toBe('$1.23');
    expect(fmtMoney(1000)).toBe('<$0.01');
    const n = 1_700_000_000_000;
    expect(fmtTime(n - 5000, n)).toBe('now');
    expect(fmtTime(n - 5 * 60000, n)).toBe('5m');
    expect(fmtTime(n - 3 * 3600000, n)).toBe('3h');
  });
});

describe('manifest, shell and icons', () => {
  it('manifest.webmanifest is valid JSON with the PWA basics', () => {
    const m = JSON.parse(read('manifest.webmanifest'));
    expect(m.name).toBeTruthy();
    expect(m.start_url).toBe('.');
    expect(m.display).toBe('standalone');
    expect(m.icons.length).toBeGreaterThanOrEqual(2);
    for (const i of m.icons) expect(existsSync(join(dir, i.src)), i.src).toBe(true);
  });
  it('icons are real PNGs of the right size', () => {
    for (const [f, size] of [['icon-192.png', 192], ['icon-512.png', 512], ['icon-maskable-512.png', 512], ['apple-touch-icon.png', 180]] as const) {
      const b = readFileSync(join(dir, f));
      expect(b.subarray(1, 4).toString()).toBe('PNG');
      expect(b.readUInt32BE(16)).toBe(size);
      expect(b.readUInt32BE(20)).toBe(size);
    }
  });
  it('index.html is phone ready', () => {
    const html = read('index.html');
    expect(html).toContain('viewport-fit=cover');
    expect(html).toContain('interactive-widget=resizes-content');
    expect(html).toContain('rel="manifest"');
    expect(html).toContain('apple-touch-icon');
    expect(html.indexOf('themes.css')).toBeGreaterThan(-1);
    expect(html.indexOf('themes.css')).toBeLessThan(html.indexOf('style.css'));
    expect(html).toContain('type="module" src="app.js"');
  });
  it('style.css uses safe-area insets, dark mode and takes its colours from the theme tokens', () => {
    const css = read('style.css');
    expect(css).toContain('env(safe-area-inset-bottom');
    expect(css).toContain('100dvh');
    expect(css).toContain('var(--vvh');
    expect(css).toContain('prefers-color-scheme: dark');
    // Colour comes from themes.css (the palette tokens). Here only near-greys (the Light and Dark bases), the Default accent as the fallback of
    // var(--accent) and the red of Sign out.
    const offenders = [...css.matchAll(/#([0-9a-fA-F]{6})/g)].map((m) => m[1]!.toLowerCase()).filter((hex) => {
      const [r, g, b] = [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16));
      return Math.max(r!, g!, b!) - Math.min(r!, g!, b!) > 8 && !['f29a3c', '1b1409', 'c4261d', 'ff7a70'].includes(hex);
    });
    expect(offenders).toEqual([]);
    expect(css).not.toMatch(/hsl\(|rgb\(\s*\d+\s*,\s*\d+\s*,\s*\d+/);
  });
  it('app source never uses innerHTML / outerHTML / insertAdjacentHTML / document.write', () => {
    for (const f of ['app.js', 'net.js', 'i18n.js', 'md.js', 'theme.js', 'life.js', 'workflows.js', 'today.js']) {
      expect(read(f), f).not.toMatch(/innerHTML|outerHTML|insertAdjacentHTML|document\.write|eval\(/);
    }
  });
  it('app source has no password or username inputs', () => {
    const src = read('app.js');
    expect(src).not.toMatch(/type:\s*'password'|type="password"|autocomplete:\s*'(username|current-password)/);
  });
});

describe('service worker', () => {
  function load() {
    const listeners: Record<string, (e: any) => void> = {};
    const cachePut = vi.fn(async () => {});
    const caches = {
      open: vi.fn(async () => ({ addAll: async () => {}, put: cachePut })),
      match: vi.fn(async () => undefined),
      keys: async () => [],
      delete: async () => true
    };
    const self: any = {
      addEventListener: (n: string, f: any) => { listeners[n] = f; },
      location: { origin: 'http://pc.test' },
      skipWaiting: () => {},
      clients: { claim: async () => {}, matchAll: vi.fn(async () => []), openWindow: vi.fn(async () => {}) },
      registration: { showNotification: vi.fn(async () => {}) }
    };
    new Function('self', 'caches', 'fetch', read('sw.js'))(self, caches, vi.fn(async () => ({ ok: true, clone: () => ({}) })));
    return { listeners, caches, cachePut, self };
  }
  it('never answers or caches /api/* requests', () => {
    const { listeners, cachePut } = load();
    for (const p of ['/api/me', '/api/bots/b1', '/x/api/changes?since=1']) {
      const respondWith = vi.fn();
      listeners.fetch({ request: { method: 'GET', url: 'http://pc.test' + p }, respondWith });
      expect(respondWith, p).not.toHaveBeenCalled();
    }
    expect(cachePut).not.toHaveBeenCalled();
  });
  it('never answers or caches the screen viewer, whose path is a credential', () => {
    const { listeners, cachePut } = load();
    for (const p of ['/screen/abc/embed.html?path=websockify', '/screen/abc/novnc/core/rfb.js']) {
      const respondWith = vi.fn();
      listeners.fetch({ request: { method: 'GET', url: 'http://pc.test' + p }, respondWith });
      expect(respondWith, p).not.toHaveBeenCalled();
    }
    expect(cachePut).not.toHaveBeenCalled();
  });
  it('serves the app shell through the cache path', () => {
    const { listeners } = load();
    const respondWith = vi.fn();
    listeners.fetch({ request: { method: 'GET', url: 'http://pc.test/app.js' }, respondWith });
    expect(respondWith).toHaveBeenCalledTimes(1);
  });
  it('ignores non-GET and cross-origin requests', () => {
    const { listeners } = load();
    const a = vi.fn(); const b = vi.fn();
    listeners.fetch({ request: { method: 'POST', url: 'http://pc.test/app.js' }, respondWith: a });
    listeners.fetch({ request: { method: 'GET', url: 'http://other.test/app.js' }, respondWith: b });
    expect(a).not.toHaveBeenCalled();
    expect(b).not.toHaveBeenCalled();
  });
  it('shows a notification on push and focuses the app on click', async () => {
    const { listeners, self } = load();
    const waits: Promise<any>[] = [];
    listeners.push({ data: { json: () => ({ title: 'Scout', body: 'Needs you', botId: 'b1' }) }, waitUntil: (p: any) => waits.push(p) });
    await Promise.all(waits);
    expect(self.registration.showNotification).toHaveBeenCalledWith('Scout', expect.objectContaining({ body: 'Needs you', data: { botId: 'b1', roomId: null } }));
    const close = vi.fn();
    const w2: Promise<any>[] = [];
    listeners.notificationclick({ notification: { close, data: { botId: 'b1' } }, waitUntil: (p: any) => w2.push(p) });
    await Promise.all(w2);
    expect(close).toHaveBeenCalled();
    expect(self.clients.openWindow).toHaveBeenCalledWith('./#/bot/b1');
  });
  it('opens the room, or the bot the PC names with companion_id, when a push is tapped', async () => {
    const { listeners, self } = load();
    const shown: any[] = [];
    self.registration.showNotification.mockImplementation((_t: string, o: any) => { shown.push(o.data); return Promise.resolve(); });
    const waits: Promise<any>[] = [];
    listeners.push({ data: { json: () => ({ title: 'Team', body: 'Hi', companion_id: 'b1', room_id: 'r 1' }) }, waitUntil: (p: any) => waits.push(p) });
    listeners.push({ data: { json: () => ({ title: 'Scout', body: 'Hi', companion_id: 'b2' }) }, waitUntil: (p: any) => waits.push(p) });
    await Promise.all(waits);
    const tap = async (data: any) => { const w: Promise<any>[] = []; listeners.notificationclick({ notification: { close: vi.fn(), data }, waitUntil: (p: any) => w.push(p) }); await Promise.all(w); };
    await tap(shown[0]);
    expect(self.clients.openWindow).toHaveBeenLastCalledWith('./#/room/r%201');
    await tap(shown[1]);
    expect(self.clients.openWindow).toHaveBeenLastCalledWith('./#/bot/b2');
  });
  it('survives a push with no data', async () => {
    const { listeners, self } = load();
    const waits: Promise<any>[] = [];
    listeners.push({ data: null, waitUntil: (p: any) => waits.push(p) });
    await Promise.all(waits);
    expect(self.registration.showNotification).toHaveBeenCalledWith('Potato Bot', expect.anything());
  });
});
