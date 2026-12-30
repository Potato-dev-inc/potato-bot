// Potato Bot phone app. Plain ES modules, no build step.
// Server text is only ever put into the page with textContent (never as markup).
import { t, setLang, pickLang, getLang, fmtMoney, fmtTime, noteText, replyText, toolLabel } from './i18n.js';
import { characterEl, pileEl, botColorIndex, setColorOrder, THEMES, PHONE_THEMES, SAME_AS_PC, PC_THEME_KEY, savedChoice, saveChoice, resolveTheme, applyTheme, savedScheme, saveScheme } from './theme.js';
import { renderMarkdown, linksIn, hostOf, holdBack } from './md.js';
import { createLife } from './life.js';
import { createWorkflows } from './workflows.js';
import { createToday } from './today.js';
import { createWakeCards } from './wakecard.js';
import {
  STORE_KEY, ApiError, NetError, helloKey, raceHello, b64ToBytes, normalizeOrigin, dedupeOrigins
} from './net.js';

const MAX_PHOTOS = 3;
const KEEP_MS = 5 * 60 * 1000; // how often a Control session is kept alive
const AWAY_MS = 60 * 1000;     // hidden this long while in Control: give the control back
const MAX_EDGE = 1600;
const JOB_DONE = new Set(['done', 'stopped', 'failed', 'error', 'cancelled', 'canceled', 'ended', 'finished']);
const enc = encodeURIComponent;
const WORKER_KEY = 'pm_worker';

/** Parse "#/pair/CODE?a=<origin>&a=..." (kept in the fragment so it never reaches a server log). */
export function parsePairFragment(hash) {
  const m = /^#\/pair\/([^?]+)(?:\?(.*))?$/.exec(String(hash || ''));
  if (!m) return null;
  let code = '';
  try { code = decodeURIComponent(m[1]).trim().toUpperCase(); } catch { return null; }
  if (!code) return null;
  const params = new URLSearchParams(m[2] || '');
  return { code, candidates: dedupeOrigins(params.getAll('a')) };
}

/** Parse "#/discord/<code>": a one-time code (never the session itself, which could end up in browser history). */
export function parseDiscordCode(hash) {
  const m = /^#\/discord\/([A-Za-z0-9]{16,64})$/.exec(String(hash || ''));
  return m ? m[1] : null;
}

/** The person's own Worker: https and *.workers.dev only. Returns the origin or null. */
export function parseWorkerAddress(text) {
  let raw = String(text || '').trim();
  if (raw && !/^[a-z][a-z0-9+.-]*:/i.test(raw)) raw = 'https://' + raw;
  try {
    const u = new URL(raw);
    if (u.protocol !== 'https:' || u.username || u.password || u.port) return null;
    return u.hostname.endsWith('.workers.dev') && u.hostname.length > '.workers.dev'.length ? u.origin : null;
  } catch { return null; }
}

function parseRoute(hash) {
  const rn = /^#\/runs\/([^/?]+)(?:\/([^/?]+))?/.exec(String(hash || ''));
  if (rn) { try { return rn[2] ? { name: 'run', id: decodeURIComponent(rn[1]), run: decodeURIComponent(rn[2]) } : { name: 'runs', id: decodeURIComponent(rn[1]) }; } catch { return { name: 'list' }; } }
  if (/^#\/life\/?$/.test(String(hash || ''))) return { name: 'life' };
  if (/^#\/wake\/?$/.test(String(hash || ''))) return { name: 'watch' };
  const nb = /^#\/notebook\/([^/?]+)\/([^/?]+)/.exec(String(hash || ''));
  if (nb) { try { return { name: 'notebook', sid: decodeURIComponent(nb[1]), id: decodeURIComponent(nb[2]) }; } catch { return { name: 'list' }; } }
  const sp = /^#\/space\/([^/?]+)(?:\/([^/?]+))?/.exec(String(hash || ''));
  if (sp) {
    try {
      const sid = decodeURIComponent(sp[1]);
      return sp[2] ? { name: 'channel', sid, cid: decodeURIComponent(sp[2]) } : { name: 'space', id: sid };
    } catch { return { name: 'list' }; }
  }
  if (/^#\/spaces\/?$/.test(String(hash || ''))) return { name: 'spaces' };
  const c = /^#\/computer\/([^/?]+)/.exec(String(hash || ''));
  if (c) {
    try { return { name: 'computer', id: decodeURIComponent(c[1]) }; } catch { return { name: 'list' }; }
  }
  const m = /^#\/(bot|room)\/([^/?]+)/.exec(String(hash || ''));
  if (!m) return { name: 'list' };
  try { return { name: m[1], id: decodeURIComponent(m[2]) }; } catch { return { name: 'list' }; }
}
function routeHash(r) {
  if (r.name === 'list') return '#/';
  if (r.name === 'spaces') return '#/spaces';
  if (r.name === 'life') return '#/life';
  if (r.name === 'watch') return '#/wake';
  if (r.name === 'runs') return '#/runs/' + enc(r.id);
  if (r.name === 'run') return '#/runs/' + enc(r.id) + '/' + enc(r.run);
  if (r.name === 'notebook') return '#/notebook/' + enc(r.sid) + '/' + enc(r.id);
  if (r.name === 'channel') return '#/space/' + enc(r.sid) + '/' + enc(r.cid);
  if (r.name === 'space') return '#/space/' + enc(r.id);
  return '#/' + r.name + '/' + enc(r.id);
}
const SPACE_ROUTES = new Set(['spaces', 'space', 'channel']);

// life-phone: Life notebooks and "Wake me when" (screens in life.js). The tab shows only while the PC's Labs switch is on.
const LIFE_ROUTES = new Set(['life', 'notebook', 'watch']);
const sameRoute = (a, b) => a.name === b.name && a.id === b.id && a.sid === b.sid && a.cid === b.cid;

export function mountPhoneApp(root, deps) {
  const doc = root.ownerDocument;
  const win = doc.defaultView;
  const nav = deps.navigator || {};
  const loc = deps.location || win.location;
  const now = deps.now || (() => Date.now());
  const setT = deps.setTimeout || ((f, ms) => globalThis.setTimeout(f, ms));
  const clearT = deps.clearTimeout || ((id) => globalThis.clearTimeout(id));
  const netDeps = { fetch: deps.fetch, crypto: deps.crypto, setTimeout: setT, clearTimeout: clearT };
  const storage = deps.storage;

  setLang(pickLang((nav.languages && nav.languages[0]) || nav.language));
  doc.documentElement.lang = getLang() === 'zh' ? 'zh-Hant' : 'en';

  const S = {
    themeChoice: SAME_AS_PC, pcTheme: '', scheme: 'system',
    store: null, base: '', me: null, route: { name: 'list' }, view: null, screen: '',
    rev: 0, seq: 0, racing: null, loop: null, loopGen: 0, visible: doc.visibilityState !== 'hidden',
    hiddenAt: 0, presenceTimer: null, pending: null, destroyed: false, toastTimer: null, listScroll: 0,
    query: '', conn: 'online', botsById: {}, botsKnown: false, spacesOn: false, spaces: null, share: '',
    lifeOn: false, watchOn: false // life-base: the PC's Labs switches (from /me); life-phone uses them
  };

  // ---------- theme: the phone's own pick, else the PC's ----------
  const darkMq = win.matchMedia ? win.matchMedia('(prefers-color-scheme: dark)') : null;
  function paintTheme() { applyTheme(doc, resolveTheme(S.themeChoice, S.pcTheme), S.scheme, !!(darkMq && darkMq.matches)); }
  if (darkMq && darkMq.addEventListener) darkMq.addEventListener('change', paintTheme);
  S.scheme = savedScheme(storage);
  S.themeChoice = savedChoice(storage);
  try { S.pcTheme = storage.getItem(PC_THEME_KEY) || ''; } catch { /* ignore */ }
  paintTheme();

  // ---------- tiny DOM helper ----------
  function h(tag, props, ...kids) {
    const el = doc.createElement(tag);
    for (const [k, v] of Object.entries(props || {})) {
      if (v === false || v == null) continue;
      if (k === 'class') el.className = v;
      else if (k === 'text') el.textContent = v;
      else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
      else el.setAttribute(k, v === true ? '' : String(v));
    }
    for (const kid of kids.flat()) {
      if (kid == null || kid === false) continue;
      el.append(typeof kid === 'string' ? doc.createTextNode(kid) : kid);
    }
    return el;
  }

  const host = h('main', { class: 'screen-host' });
  const overlay = h('div', { class: 'overlay' });
  const toastEl = h('div', { class: 'toast', role: 'status', 'aria-live': 'polite', hidden: true });
  const shell = h('div', { class: 'app' }, host, overlay, toastEl);
  root.replaceChildren(shell);

  // ---------- keyboard / visual viewport ----------
  // Android Chrome resizes the page itself (interactive-widget=resizes-content). iOS Safari does not:
  // it shrinks only the visual viewport. So we size the shell to the visual viewport and publish the keyboard height.
  const vv = deps.visualViewport || win.visualViewport || null;
  const rootStyle = doc.documentElement.style;
  function applyViewport() {
    const ih = Number(win.innerHeight) || 0;
    // Pinched in: the visual viewport is smaller because of the zoom, not a keyboard. Leave the layout as it was.
    if (vv && Number(vv.scale) > 1.02) return;
    let kb = 0;
    if (vv && Number(vv.height) > 0) {
      const top = Number(vv.offsetTop) || 0;
      kb = Math.max(0, Math.round(ih - vv.height - top));
      rootStyle.setProperty('--vvh', Math.round(vv.height) + 'px');
      rootStyle.setProperty('--vvtop', Math.round(top) + 'px');
    }
    rootStyle.setProperty('--kb', kb + 'px');
    // Android shrinks the whole page, so --kb stays 0 there: also compare with the tallest height seen at this width.
    const w = Number(win.innerWidth) || 0;
    const cur = vv && Number(vv.height) > 0 ? vv.height + (Number(vv.offsetTop) || 0) : ih;
    if (w !== S.vpW) { S.vpW = w; S.vpMax = cur; }
    S.vpMax = Math.max(S.vpMax || 0, cur);
    shell.classList.toggle('kb-open', kb > 120 || S.vpMax - cur > 120);
    if (S.view && typeof S.view.onViewport === 'function') S.view.onViewport(kb);
  }
  function onViewportEvent() {
    applyViewport();
    // iOS may scroll the layout viewport when the keyboard opens; the shell is pinned, so put it back.
    try { if (vv && (Number(vv.offsetTop) || 0) > 0 && win.scrollY) win.scrollTo(0, 0); } catch { /* ignore */ }
    if (typeof win.requestAnimationFrame === 'function') win.requestAnimationFrame(() => { if (S.view && S.view.onViewport) S.view.onViewport(); });
  }

  function setScreen(name, el) {
    S.screen = name;
    host.replaceChildren(el);
    paintConn();
  }
  // ---------- connection indicator ----------
  function connState() { return nav.onLine === false ? 'offline' : S.conn; }
  function paintConn() {
    const st = connState();
    for (const el of shell.querySelectorAll('.conn')) {
      el.setAttribute('data-state', st);
      el.setAttribute('aria-label', t('conn.' + st));
      el.setAttribute('title', t('conn.' + st));
    }
    for (const nb of shell.querySelectorAll('.netbar')) {
      nb.hidden = st === 'online';
      nb.textContent = st === 'online' ? '' : t('conn.banner_' + st);
    }
  }
  function setConn(st) {
    if (S.conn === st) return;
    S.conn = st;
    paintConn();
  }
  function connEl() {
    return h('span', { class: 'conn', role: 'img', 'data-state': connState(), 'aria-label': t('conn.' + connState()) });
  }
  function toast(msg) {
    toastEl.textContent = msg;
    toastEl.hidden = false;
    if (S.toastTimer) clearT(S.toastTimer);
    S.toastTimer = setT(() => { toastEl.hidden = true; }, 4000);
  }

  // ---------- storage (never throws) ----------
  function loadStore() {
    try {
      const raw = storage.getItem(STORE_KEY);
      if (!raw) return null;
      const o = JSON.parse(raw);
      if (o && typeof o.token === 'string' && o.token) {
        return {
          token: o.token,
          deviceId: String(o.deviceId || ''),
          candidates: Array.isArray(o.candidates) ? dedupeOrigins(o.candidates) : []
        };
      }
    } catch { /* ignore */ }
    return null;
  }
  function saveStore() { try { storage.setItem(STORE_KEY, JSON.stringify(S.store)); } catch { /* ignore */ } }
  function clearStore() { try { storage.removeItem(STORE_KEY); } catch { /* ignore */ } }

  // ---------- connecting (candidate race) ----------
  function pageOrigin() { return normalizeOrigin(loc && loc.origin) || null; }

  function connect() {
    if (!S.racing) S.racing = doConnect().finally(() => { S.racing = null; });
    return S.racing;
  }
  async function doConnect() {
    if (!S.store) return false;
    let key;
    try { key = await helloKey(deps.crypto, 'device', S.store.token); } catch { return false; }
    const list = dedupeOrigins([...S.store.candidates, pageOrigin()].filter(Boolean));
    const win0 = await raceHello(netDeps, list, 'device', key, S.store.deviceId);
    if (!win0) { S.base = ''; return false; }
    S.base = win0.origin;
    S.pcName = win0.pcName;
    setConn('online'); // the PC answered: the "Reconnecting" line has no reason to stay
    return true;
  }

  // ---------- API ----------
  // The server said this whole phone is over its limit (X-Potato-Rate: phone): nothing goes out until Retry-After
  // (pictures and files included). A 429 on one route (a file, Spaces) only fails that request.
  const cooling = () => now() < (S.rateUntil || 0);
  const cooledRes = () => ({ ok: false, status: 429, headers: null, json: async () => ({ error: 'rate_limited' }), blob: async () => null });
  async function sendReq(method, path, body, opts) {
    if (cooling()) return cooledRes();
    const headers = { 'X-Potato-Phone': '1' };
    if (body !== undefined && body !== null) headers['Content-Type'] = 'application/json';
    if (!opts.noAuth && S.store) headers.Authorization = 'Bearer ' + S.store.token;
    const res = await deps.fetch(S.base + path, {
      method, headers, signal: opts.signal,
      body: body !== undefined && body !== null ? JSON.stringify(body) : undefined
    });
    setConn('online');
    if (res.status === 429 && res.headers && res.headers.get && res.headers.get('X-Potato-Rate') === 'phone') {
      const secs = Number(res.headers.get('Retry-After'));
      if (secs > 0) S.rateUntil = now() + Math.min(secs, 120) * 1000;
    }
    return res;
  }
  async function api(method, path, body, opts = {}) {
    if (!S.base) {
      if (!(await connect())) { setConn('retry'); throw new NetError(); }
    }
    let res, sent = S.store;
    try {
      res = await sendReq(method, path, body, opts);
    } catch (e) {
      if (opts.signal && opts.signal.aborted) throw e;
      if (!(await connect())) { setConn('retry'); throw new NetError(); }
      sent = S.store;
      try { res = await sendReq(method, path, body, opts); } catch (e2) {
        if (opts.signal && opts.signal.aborted) throw e2;
        setConn('retry');
        throw new NetError();
      }
    }
    let data = null;
    try { data = await res.json(); } catch { /* no body */ }
    if (res.ok) return data;
    if (res.status === 401 && !opts.noAuth) authLost(sent, data && data.message);
    throw new ApiError(res.status, data && data.error, (data && data.error === 'open_on_pc' ? t('err.open_on_pc') : data && data.message) || t(res.status === 429 ? 'err.rate' : 'err.generic'));
  }
  // A list preview is one plain line: no **bold**, `code`, headings or bullets from the reply's markdown.
  const plainLine = (s) => String(s || '').replace(/```/g, '').replace(/(\*\*|`)/g, '').replace(/^\s*(#{1,6}\s+|[-*]\s+|\d+\.\s+)/gm, '').replace(/\s*\n+\s*/g, ' ').trim();
  const isAuth = (e) => e instanceof ApiError && e.status === 401;
  const isSpacesOff = (e) => e instanceof ApiError && e.status === 409 && e.code === 'spaces_off';
  const errMsg = (e, key) => (e instanceof ApiError && e.message ? e.message : t(key));

  // ---------- pictures in chat ----------
  // The picture routes want the Authorization header, so a picture is fetched as a blob and shown from an object URL:
  // the token is never in a URL. Each chat has its own store and frees the URLs when it is left.
  const PIC_TYPE = /^image\/(png|jpeg|gif|webp)$/;
  function picStore() {
    const got = new Map(); // path -> promise of an object URL, or null
    const seen = new Map(); // path -> the URL once known, so a redraw shows it at once
    const mine = [];
    const make = (blob) => (win.URL && win.URL.createObjectURL ? win.URL.createObjectURL(blob) : null);
    return {
      peek: (path) => seen.get(path),
      own(blob) { const u = make(blob); if (u) mine.push(u); return u; },
      load(path) {
        if (!got.has(path)) {
          got.set(path, (async () => {
            try {
              if (!S.base && !(await connect())) return null;
              const sent = S.store, res = await sendReq('GET', path, null, {});
              if (res.status === 401) authLost(sent);
              if (!res.ok) return null;
              const blob = await res.blob();
              return PIC_TYPE.test(blob.type) && blob.size <= 8e6 ? make(blob) : null;
            } catch { return null; }
          })().then((u) => { if (u) seen.set(path, u); else got.delete(path); return u; }));
        }
        return got.get(path);
      },
      free() {
        for (const u of [...mine, ...seen.values()]) { try { win.URL.revokeObjectURL(u); } catch { /* ignore */ } }
        got.clear(); seen.clear(); mine.length = 0;
      }
    };
  }
  // Load when it nears the screen (a long chat does not fetch every picture at once).
  function whenNear(el, run) {
    if (!win.IntersectionObserver) return run();
    const io = new win.IntersectionObserver((es) => { if (es.some((e) => e.isIntersecting)) { io.disconnect(); run(); } }, { rootMargin: '300px' });
    io.observe(el);
  }
  // A thumbnail button: `pic` is { name, path } (fetched through the store) or { name, url } (a picture of this phone).
  function picEl(store, pic) {
    const img = h('img', { alt: '', decoding: 'async', draggable: 'false' });
    const btn = h('button', { class: 'pic', type: 'button', 'data-act': 'pic', 'aria-label': t('chat.pic_open', { name: pic.name }), disabled: true }, img);
    const show = (url) => { img.src = url; btn.disabled = false; btn.classList.add('loaded'); btn.onclick = () => lightbox(url, pic.name); };
    const url = pic.url || store.peek(pic.path);
    if (url) show(url);
    else whenNear(btn, () => store.load(pic.path).then((u) => (u ? show(u) : btn.replaceWith(h('div', { class: 'attach', text: t('chat.file', { name: pic.name }) })))));
    return btn;
  }
  // A file the bot sent that is not a picture (or whose picture would not load): name, size and kind, with Download for any type,
  // Play for a small video or sound, Open for a pdf. The file is fetched with the sign-in header and handed over as a blob, so no
  // token is in a URL. `file.gone` (set by the PC) means it is no longer in the bot's files.
  const MEDIA = { mp4: 'video', m4v: 'video', webm: 'video', mov: 'video', mp3: 'audio', m4a: 'audio', wav: 'audio', ogg: 'audio' };
  const PLAY_MAX = 8e6;
  // Inline media: at most two downloads at once, and an object URL is freed once its player has left the page.
  const mediaUrls = [];
  const mediaQueue = [];
  let mediaBusy = 0;
  function sweepMedia() {
    for (let i = mediaUrls.length - 1; i >= 0; i--) {
      if (!mediaUrls[i].el.isConnected) { try { win.URL.revokeObjectURL(mediaUrls[i].url); } catch { /* ignore */ } mediaUrls.splice(i, 1); }
    }
  }
  function queueMedia(job) {
    return new Promise((ok, no) => { mediaQueue.push({ job, ok, no }); pumpMedia(); });
  }
  function pumpMedia() {
    while (mediaBusy < 2 && mediaQueue.length) {
      const { job, ok, no } = mediaQueue.shift();
      mediaBusy++;
      job().then(ok, no).finally(() => { mediaBusy--; sweepMedia(); pumpMedia(); });
    }
  }
  const app = () => deps.android || win.PotatoAndroid || null;
  function fileCard(botId, file) {
    sweepMedia();
    const name = file.name || '';
    const ext = (/\.([A-Za-z0-9]{1,6})$/.exec(name) || [])[1] || '';
    if (file.gone || !file.id || !botId) return h('div', { class: 'filecard gone', 'data-file': 'gone' }, h('div', { class: 'fc-name', text: name }), h('div', { class: 'fc-sub', text: t('chat.file_gone') }));
    const path = `/api/bots/${enc(botId)}/file/${enc(file.id)}`;
    const media = MEDIA[ext.toLowerCase()];
    const sub = [ext ? ext.toUpperCase() : '', file.size != null ? fmtSize(file.size) : ''].filter(Boolean).join(' · ');
    const card = h('div', { class: 'filecard', 'data-file': 'ok' }, h('div', { class: 'fc-name', text: name }), h('div', { class: 'fc-sub', text: sub }));
    const btns = h('div', { class: 'fc-btns' });
    const grab = async (query) => {
      if (!S.base && !(await connect())) throw new Error('offline');
      const sent = S.store, res = await sendReq('GET', path + query, null, {});
      if (res.status === 401) authLost(sent);
      if (!res.ok) throw new Error('gone');
      return res.blob();
    };
    const guard = (b, run) => async () => {
      if (b.disabled) return;
      b.disabled = true;
      try { await run(); } catch { toast(t('chat.file_fail')); } finally { b.disabled = false; }
    };
    const act = (act, label, run) => { const b = h('button', { class: 'fc-btn', type: 'button', 'data-act': act, text: label }); b.onclick = guard(b, run); btns.append(b); return b; };
    if (media) {
      // Small media is there at once: it is fetched when the card nears the screen (two at a time), shown with its own controls,
      // never autoplayed. Big media is a player-shaped box that loads when tapped.
      const el = h(media, { class: 'fc-media', controls: true, playsinline: true, preload: 'metadata' });
      const mime = (blob) => blob.type || media + '/' + (ext.toLowerCase() === 'mp3' ? 'mpeg' : ext.toLowerCase());
      const attach = async () => {
        const blob = await grab('');
        const url = win.URL.createObjectURL(new win.Blob([blob], { type: mime(blob) }));
        mediaUrls.push({ el, url });
        el.src = url;
      };
      if (Number(file.size) <= PLAY_MAX) {
        card.append(el);
        whenNear(el, () => queueMedia(attach).catch(() => el.replaceWith(h('div', { class: 'fc-sub', text: t('chat.file_fail') }))));
      } else {
        const ph = h('button', { class: 'fc-media fc-media-ph', type: 'button', 'data-act': 'file-play', 'aria-label': t('chat.file_play') }, h('span', { class: 'fc-play-ico', 'aria-hidden': 'true' }));
        ph.onclick = guard(ph, async () => { await attach(); ph.replaceWith(el); });
        card.append(ph);
      }
    }
    // The Android app has no second window and its WebView shows no pdf: there Download is the way to see it.
    if (ext.toLowerCase() === 'pdf' && !app()) act('file-open', t('chat.file_open'), async () => { win.open(win.URL.createObjectURL(new win.Blob([await grab('')], { type: 'application/pdf' })), '_blank'); });
    act('file-save', t('chat.file_save'), async () => {
      const blob = await grab('?dl=1');
      // A blob link does nothing in the Android app's WebView, so the app saves the bytes itself (a "Save to" screen).
      const bridge = app();
      if (bridge) {
        if (typeof bridge.saveFile !== 'function') { toast(t('chat.file_update_app')); return; }
        const data = await new Promise((ok, no) => { const r = new win.FileReader(); r.onload = () => ok(String(r.result).split(',')[1] || ''); r.onerror = no; r.readAsDataURL(blob); });
        if (!bridge.saveFile(name || 'file', blob.type || 'application/octet-stream', data)) throw new Error('save');
        return;
      }
      const url = win.URL.createObjectURL(blob);
      const a = h('a', { href: url, download: name || 'file' });
      doc.body.append(a); a.click(); a.remove();
      win.setTimeout(() => { try { win.URL.revokeObjectURL(url); } catch { /* ignore */ } }, 60000);
    });
    card.append(btns);
    return card;
  }
  // A chart the bot drew: the PC sends the checked numbers (`points`), the phone draws bars or a line with the theme's colours.
  // A pie is drawn as bars (a plain list of numbers beside it says the rest). No chart library.
  function chartEl(c) {
    const pts = (Array.isArray(c && c.points) ? c.points : []).filter((p) => p && Number.isFinite(Number(p.value))).slice(0, 24);
    const title = (c && c.title) || '';
    if (!pts.length) return h('div', { class: 'attach', text: t('chat.chart', { title }) });
    const NS = 'http://www.w3.org/2000/svg';
    const el = (tag, attrs) => { const e = doc.createElementNS(NS, tag); for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v)); return e; };
    const W = 280, H = 120, P = 8;
    const vals = pts.map((p) => Number(p.value));
    const lo = Math.min(0, ...vals), hi = Math.max(0, ...vals) === lo ? lo + 1 : Math.max(0, ...vals);
    const y = (v) => H - P - ((v - lo) / (hi - lo)) * (H - 2 * P);
    const slot = (W - 2 * P) / pts.length;
    const svg = el('svg', { viewBox: `0 0 ${W} ${H}`, 'aria-hidden': 'true', focusable: 'false' });
    svg.append(el('line', { class: 'c-axis', x1: P, x2: W - P, y1: y(0), y2: y(0) }));
    if (c.kind === 'line' && pts.length > 1) {
      const xy = vals.map((v, i) => [P + slot * (i + 0.5), y(v)]);
      svg.append(el('polyline', { class: 'c-line', points: xy.map((q) => q.map((n) => n.toFixed(1)).join(',')).join(' ') }));
      for (const [x, yy] of xy) svg.append(el('circle', { class: 'c-dot', cx: x.toFixed(1), cy: yy.toFixed(1), r: 3 }));
    } else {
      vals.forEach((v, i) => {
        const top = Math.min(y(v), y(0)), ht = Math.max(1, Math.abs(y(v) - y(0)));
        svg.append(el('rect', { class: 'c-bar', x: (P + slot * i + slot * 0.2).toFixed(1), y: top.toFixed(1), width: (slot * 0.6).toFixed(1), height: ht.toFixed(1), rx: 2 }));
      });
    }
    const fmt = (v) => { try { return Number(v).toLocaleString(getLang() === 'zh' ? 'zh-TW' : 'en', { maximumFractionDigits: 2 }); } catch { return String(v); } };
    return h('figure', { class: 'chart', 'data-kind': c.kind || 'bar', role: 'img', 'aria-label': t('chat.chart', { title }) + ': ' + pts.map((p) => p.label + ' ' + fmt(p.value)).join(', ') },
      title ? h('figcaption', { text: title }) : null, svg,
      h('ul', { class: 'chart-legend', 'aria-hidden': 'true' }, pts.map((p) => h('li', {}, String(p.label || '') + ' ', h('b', { text: fmt(p.value) })))));
  }
  // The full picture on a dark layer: Close, Save, Escape, and the Android Back button (it is in `openSheets`, like a sheet).
  function lightbox(url, name) {
    const prev = doc.activeElement;
    const shut = () => {
      box.remove(); doc.removeEventListener('keydown', onKey);
      const i = openSheets.indexOf(shut); if (i >= 0) openSheets.splice(i, 1);
      if (S.lightbox === shut) S.lightbox = null;
      if (prev && prev.focus) prev.focus();
    };
    const onKey = (e) => { if (e.key === 'Escape') shut(); };
    const close = h('button', { class: 'lb-x', type: 'button', 'data-act': 'lb-close', 'aria-label': t('common.close'), onclick: shut, text: '\u00d7' });
    const save = h('a', { class: 'lb-save', 'data-act': 'lb-save', href: url, download: name || 'picture', text: t('chat.pic_save') });
    const box = h('div', { class: 'lightbox', role: 'dialog', 'aria-modal': 'true', 'aria-label': name, onclick: (e) => { if (e.target === box) shut(); } },
      h('img', { src: url, alt: name }), h('div', { class: 'lb-bar' }, close, save));
    doc.addEventListener('keydown', onKey);
    openSheets.push(shut);
    S.lightbox = shut;
    doc.body.append(box);
    close.focus();
  }
  // A sent photo is a line in the message ("[Attached image: look.png (3 KB), saved at attachments/111-1-look.png on the PC ...]"):
  // the thumbnail shows it and the line is dropped. shortcut: matches the PC's wording; if that changes the line just shows as text.
  const ATTACHED_IMG = /^\[Attached image: (.+?) \([^)]*\), .*?attachments\/(\d+-\d+-.+?\.(?:png|jpg|gif|webp))(?: on the PC|\]$)/;
  function splitSent(text) {
    const pics = [];
    const rest = [];
    for (const line of String(text).split('\n')) {
      const m = ATTACHED_IMG.exec(line);
      if (m) pics.push({ name: m[1], file: m[2] }); else rest.push(line);
    }
    return { pics, text: pics.length ? rest.join('\n').trim() : text };
  }

  function forgetLocal() {
    stopLoop(); stopPresence();
    if (S.view && typeof S.view.destroy === 'function') { try { S.view.destroy(); } catch { /* ignore */ } }
    clearStore();
    S.store = null; S.base = ''; S.me = null; S.view = null; S.pending = null;
  }
  // `sent`: the sign-in the refused request used. A late answer to an older one must not throw away the new one.
  function authLost(sent, message) {
    if (!S.store || S.store !== sent) return;
    forgetLocal();
    showNoQr(message || t('err.signed_out'));
  }

  function spinBox(text) {
    return h('div', { class: 'loading', role: 'status', 'aria-label': t('common.loading') }, h('div', { class: 'spinner', 'aria-hidden': 'true' }), text ? h('p', { text }) : null);
  }

  // ---------- simple screens ----------
  function statusScreen(name, { title, text, notice, button, extra }) {
    setScreen(name, h('section', { class: 'screen status' },
      // The potato, as on the app icon. Not paired yet: no "connected" dot (there is no PC to be connected to).
      topbar(h('img', { class: 'brand', src: 'icon-192.png', alt: '', 'aria-hidden': 'true' }), h('div', { class: 'bar-title' }, h('div', { class: 'brand-name', text: t('app.name') })), name === 'pair' ? null : connEl()),
      h('div', { class: 'status-body' },
        h('div', { class: 'status-inner' },
          name === 'loading' ? h('div', { class: 'spinner', 'aria-hidden': 'true' }) : h('img', { class: 'logo', src: 'icon-192.png', alt: '', 'aria-hidden': 'true' }),
          title ? h('h1', { text: title }) : null,
          notice ? h('p', { class: 'notice', role: 'alert', text: notice }) : null,
          text ? h('p', { class: 'lead', text }) : null,
          button ? h('button', { class: 'btn primary', type: 'button', onclick: button.onclick, text: button.label }) : null,
          extra))));
  }
  function showNoQr(notice) {
    statusScreen('pair', { title: t('pair.title'), text: t('pair.noqr'), notice, extra: discordBox() });
  }
  function discordBox() {
    let saved = '';
    try { saved = storage.getItem(WORKER_KEY) || ''; } catch { /* ignore */ }
    const input = h('input', { class: 'worker-input', type: 'url', inputmode: 'url', autocapitalize: 'none', autocomplete: 'off', spellcheck: 'false', 'aria-label': t('discord.worker'), placeholder: 'https://potato-book.name.workers.dev', value: saved });
    const err = h('p', { class: 'notice', role: 'alert', hidden: true });
    const go = () => {
      const w = parseWorkerAddress(input.value);
      if (!w) { err.textContent = t('discord.bad_worker'); err.hidden = false; return; }
      try { storage.setItem(WORKER_KEY, w); } catch { /* ignore */ }
      loc.href = w + '/_pm/discord/start';
    };
    // Most people pair with the QR code; the Worker address is for the away-from-home setup, so it sits behind "Advanced".
    return h('details', { class: 'discord-box', open: saved ? true : null },
      h('summary', { text: t('discord.advanced') }),
      h('h2', { text: t('discord.title') }),
      h('p', { class: 'lead', text: t('discord.text') }),
      h('label', { class: 'lead', text: t('discord.worker') }, input),
      err,
      h('button', { class: 'btn', type: 'button', onclick: go, text: t('discord.button') }));
  }
  function showLoading(text) {
    statusScreen('loading', { text: text || t('common.loading') });
  }
  // Phone itself is offline: keep the screen (and any typed draft); the connection dot already says offline.
  function lostPc() {
    if (nav.onLine === false) return paintConn();
    return showUnreachable();
  }
  function showUnreachable() {
    stopLoop();
    if (S.view && typeof S.view.destroy === 'function') { try { S.view.destroy(); } catch { /* ignore */ } }
    S.view = null;
    statusScreen('unreachable', {
      title: t('unreach.title'), text: t('unreach.text'),
      button: { label: t('common.try_again'), onclick: () => { tryAgain(); } },
      extra: h('div', { class: 'status-links' },
        h('button', { class: 'btn', type: 'button', 'data-act': 'pair-again', onclick: pairAgain, text: t('pair.again') }),
        h('button', { class: 'btn danger-text', type: 'button', 'data-act': 'forget', onclick: signOut, text: t('settings.forget_ok') }))
    });
  }
  // A new pairing code needs a fresh QR: show the pair screen. (The old pairing stays until a new one is made.)
  function pairAgain() {
    stopLoop(); stopPresence();
    S.pending = null;
    showNoQr();
  }
  async function signOut() {
    if (!(await confirmSheet({ title: t('settings.forget_title'), body: t('settings.forget_body'), ok: t('settings.forget_ok'), danger: true }))) return;
    try { await api('DELETE', '/api/me'); } catch { /* forget locally anyway */ }
    while (openSheets.length) openSheets[openSheets.length - 1]();
    forgetLocal();
    showNoQr();
  }
  function showPairFailed() {
    stopLoop();
    statusScreen('pair-failed', {
      title: t('pair.failed_title'), text: t('pair.failed'),
      button: { label: t('pair.again'), onclick: pairAgain }
    });
  }
  function showError(msg) {
    statusScreen('error', {
      title: t('app.name'), text: msg,
      button: { label: t('common.try_again'), onclick: () => { tryAgain(); } }
    });
  }
  async function tryAgain() {
    if (S.pending) return runPair();
    if (!S.store) return showNoQr();
    return enter();
  }

  // ---------- boot / pair ----------
  async function boot() {
    if (/^#\/discord\//.test(String(loc.hash || ''))) {
      const code = parseDiscordCode(loc.hash);
      clearFragment();
      if (!code) return showNoQr(t('discord.bad_link'));
      // This page came from the PC itself, so the PC is the one asked to swap the one-time code for the session.
      showLoading(t('pair.working'));
      S.base = pageOrigin();
      try {
        const res = await api('POST', '/api/discord/exchange', { code }, { noAuth: true });
        S.store = { token: String(res.token), deviceId: String(res.deviceId || ''), candidates: dedupeOrigins([...(res.candidates || []), pageOrigin()].filter(Boolean)) };
      } catch (e) {
        S.store = null;
        if (e instanceof NetError) return showUnreachable();
        return showNoQr(t('discord.bad_link'));
      }
      saveStore();
      S.route = { name: 'list' };
      return afterConnect();
    }
    const frag = parsePairFragment(loc.hash);
    if (frag) {
      S.pending = frag;
      clearFragment();
      return runPair();
    }
    S.store = loadStore();
    if (!S.store) return showNoQr();
    S.route = parseRoute(loc.hash);
    return enter();
  }
  function clearFragment() {
    try { win.history.replaceState(null, '', win.location.pathname + win.location.search); } catch { /* ignore */ }
  }
  function deviceName() {
    const ua = String(nav.userAgent || '');
    if (/iPhone/i.test(ua)) return 'iPhone';
    if (/iPad/i.test(ua)) return 'iPad';
    const m = /Android[^;)]*;\s*([^;)]+)/i.exec(ua);
    if (m && m[1] && !/^(wv|mobile)$/i.test(m[1].trim())) return m[1].trim().slice(0, 40);
    if (/Android/i.test(ua)) return 'Android phone';
    return 'Phone';
  }
  async function runPair() {
    const { code, candidates } = S.pending;
    stopLoop(); stopPresence(); // a link opened in a page that is already connected
    showLoading(t('pair.working'));
    let key;
    try { key = await helloKey(deps.crypto, 'pair', code); } catch { return showError(t('err.generic')); }
    const list = dedupeOrigins([...candidates, pageOrigin()].filter(Boolean));
    const winner = await raceHello(netDeps, list, 'pair', key);
    if (!winner) return showPairFailed();
    S.base = winner.origin;
    S.store = null;
    try {
      const res = await api('POST', '/api/pair', { code, deviceName: deviceName() }, { noAuth: true });
      S.store = {
        token: String(res.token),
        deviceId: String(res.deviceId || ''),
        candidates: dedupeOrigins([...(res.candidates || []), ...candidates, winner.origin])
      };
      saveStore();
      S.pending = null;
      S.route = { name: 'list' };
      return afterConnect();
    } catch (e) {
      if (e instanceof NetError) return showUnreachable();
      S.pending = null;
      return showNoQr(errMsg(e, 'err.generic'));
    }
  }

  async function enter() {
    showLoading();
    if (!(await connect())) return showUnreachable();
    return afterConnect();
  }
  // The first screen's data is asked for at the same time as /api/me, not after it (on a slow link that was a second or more of bare spinner).
  function firstGet(path) {
    const f = S.prefetch;
    if (f && f.path === path) { S.prefetch = null; return f.p; }
    return api('GET', path);
  }
  function prefetchFirst() {
    const r = S.route;
    const path = r.name === 'bot' ? `/api/bots/${enc(r.id)}?limit=200` : r.name === 'room' ? `/api/rooms/${enc(r.id)}` : r.name === 'list' ? '/api/bots' : null;
    if (!path) return;
    const p = api('GET', path);
    p.catch(() => {});
    S.prefetch = { path, p };
  }
  async function afterConnect() {
    prefetchFirst();
    try {
      const me = await api('GET', '/api/me');
      S.me = me;
      if (typeof me.theme === 'string' && me.theme !== S.pcTheme) {
        S.pcTheme = me.theme;
        try { storage.setItem(PC_THEME_KEY, me.theme); } catch { /* ignore */ }
      }
      paintTheme();
      S.spacesOn = me.spaces === true;
      S.lifeOn = me.life === true; S.watchOn = me.watch === true; // life-base
      if (LIFE_ROUTES.has(S.route.name) && !S.lifeOn && !S.watchOn) go({ name: 'list' }, { push: false });
      const fresh = Array.isArray(me.candidates) ? dedupeOrigins(me.candidates) : [];
      if (fresh.length && S.store) { S.store.candidates = fresh; saveStore(); }
    } catch (e) {
      S.prefetch = null;
      if (isAuth(e)) return;
      if (e instanceof NetError) return showUnreachable();
      return showError(errMsg(e, 'err.generic'));
    }
    S.visible = doc.visibilityState !== 'hidden';
    await go(S.route, { push: false });
    S.prefetch = null;
    startLoop();
    startPresence();
  }

  // ---------- network-change handling ----------
  async function onNetworkChange() {
    if (!S.store || S.destroyed) return;
    const before = S.base;
    const ok = await connect();
    if (!ok) return lostPc();
    if (S.screen === 'unreachable' || S.screen === 'loading') return afterConnect();
    if (S.base !== before) { stopLoop(); startLoop(); }
    refresh();
  }

  // ---------- navigation ----------
  async function go(route, { push = true } = {}) {
    if (S.lightbox) S.lightbox(); // a picture on screen must not outlive its chat
    if (SPACE_ROUTES.has(route.name) && !S.spacesOn) route = { name: 'list' };
    if (LIFE_ROUTES.has(route.name) && !(route.name === 'watch' ? S.watchOn : S.lifeOn || S.watchOn)) route = { name: 'list' };
    const leaving = S.screen === 'list' && host.querySelector('.scroll');
    if (leaving) S.listScroll = leaving.scrollTop;
    const from = routeHash(S.route);
    S.route = route;
    S.seq++;
    // Each push remembers where it came from, so the in-app Back can use the browser's own Back (one press, not two).
    if (push) { try { win.history.pushState({ d: (S.depth || 0) + 1, from }, '', routeHash(route)); S.depth = (S.depth || 0) + 1; } catch { /* ignore */ } }
    if (S.view && typeof S.view.destroy === 'function') { try { S.view.destroy(); } catch { /* ignore */ } }
    if (route.name === 'bot') S.view = buildChat(route.id);
    else if (route.name === 'room') S.view = buildRoom(route.id);
    else if (route.name === 'computer') S.view = buildComputer(route.id);
    else if (route.name === 'channel') S.view = buildChannel(route.sid, route.cid);
    else if (route.name === 'life') S.view = life.buildLifeHome();
    else if (route.name === 'notebook') S.view = life.buildNotebook(route.sid, route.id);
    else if (route.name === 'watch') S.view = life.buildWatch(route.forBot);
    else if (route.name === 'runs') S.view = workflows.buildRuns(route.id);
    else if (route.name === 'run') S.view = workflows.buildRun(route.id, route.run);
    else S.view = null;
    if (route.name === 'bot') api('POST', '/api/bots/' + enc(route.id) + '/read').catch(() => {});
    if ((route.name === 'bot' || route.name === 'computer') && !S.botsKnown) learnBots();
    if (S.view) setScreen(route.name, S.view.el);
    else setScreen('list', h('section', { class: 'screen' }, spinBox(t('common.loading'))));
    await refresh();
  }

  // Spaces was turned off on the PC: drop the tab and go home.
  function spacesGone() {
    S.spacesOn = false; S.spaces = null;
    if (SPACE_ROUTES.has(S.route.name)) go({ name: 'list' }, { push: false }).then(() => { try { win.history.replaceState(null, '', '#/'); } catch { /* ignore */ } });
    else if (S.route.name === 'list') { const sc = host.querySelector('[data-tab="spaces"]'); if (sc) sc.remove(); }
  }

  // The chat reply does not say whether a bot has a computer; the list does. Learn it once when a chat is opened first.
  async function learnBots() {
    try {
      const d = await api('GET', '/api/bots');
      noteBots(d && d.bots);
      if (S.view && typeof S.view.paintActions === 'function') S.view.paintActions();
    } catch { /* the header just stays without the button */ }
  }
  function noteBots(list) {
    if (!Array.isArray(list)) return;
    S.botsKnown = true;
    for (const b of list) if (b && b.id != null) S.botsById[String(b.id)] = b;
    setColorOrder(list.filter((b) => b && b.id != null).map((b) => b.id));
  }

  // The PC turned "Can control the bot's computer" on or off: the computer page follows without a reload. The server
  // still enforces it on every call; this only updates what the page offers.
  async function followControl() {
    try {
      const me = await api('GET', '/api/me');
      if (!S.me || !me || S.route.name !== 'computer') return;
      S.me.canControl = me.canControl === true;
      if (S.view && S.view.onCanControl) S.view.onCanControl(S.me.canControl);
    } catch { /* the next change tries again */ }
  }

  // First load failed (a 500, not a lost connection): the spinner becomes a message with Try again, so the screen is not blank forever.
  function loadFailed(e) {
    const spin = host.querySelector('.loading');
    if (!spin) return;
    const row = h('div', { class: 'retry-row', role: 'alert' }, h('p', { text: errMsg(e, 'err.generic') }),
      h('button', { class: 'btn primary', type: 'button', 'data-act': 'load-retry', text: t('common.try_again'), onclick: () => { row.replaceWith(spinBox(t('common.loading'))); refresh(); } }));
    spin.replaceWith(row);
  }

  async function refresh() {
    if (!S.store || S.destroyed || S.screen === 'unreachable' || S.screen === 'pair') return;
    if (S.route.name === 'computer') return followControl();
    const seq = ++S.seq;
    const route = S.route;
    try {
      let data;
      if (route.name === 'channel' || route.name === 'runs' || route.name === 'run' || LIFE_ROUTES.has(route.name)) {
        if (S.view && S.view.reload) await S.view.reload();
        return;
      }
      if (route.name === 'spaces' || route.name === 'space') {
        const sp = await api('GET', '/api/spaces');
        if (seq !== S.seq || S.route !== route) return;
        S.spaces = sp;
        if (route.name === 'spaces') renderSpaces(); else renderSpace(route.id);
        return;
      }
      if (route.name === 'bot') data = await firstGet(`/api/bots/${enc(route.id)}?limit=${(S.view && S.view.limit) || 200}`);
      else if (route.name === 'room') data = await firstGet(`/api/rooms/${enc(route.id)}`);
      else {
        const wantSpaces = route.name === 'list' && S.spacesOn;
        const [bots, sp] = await Promise.all([
          firstGet('/api/bots'),
          wantSpaces ? api('GET', '/api/spaces').catch((e) => { if (isSpacesOff(e)) spacesGone(); return null; }) : null,
          route.name === 'list' ? today.load() : null
        ]);
        data = bots;
        if (sp) S.spaces = sp;
      }
      if (seq !== S.seq || S.route !== route) return;
      if (data && typeof data.rev === 'number') S.rev = Math.max(S.rev, data.rev);
      if (route.name === 'list') renderList(data);
      else if (S.view) S.view.update(data);
      if (route.name === 'bot' || route.name === 'room') api('GET', '/api/bots').then((d) => { if (d && S.route === route) notifyOtherChats(d.bots); }).catch(() => {});
    } catch (e) {
      if (isSpacesOff(e)) return spacesGone();
      if (isAuth(e) || (seq !== S.seq)) return;
      if (e instanceof NetError) return lostPc();
      toast(errMsg(e, 'err.generic'));
      loadFailed(e);
      // The bot or room is gone (removed on the PC): an empty chat with no way forward is worse than the list.
      if (e instanceof ApiError && e.status === 404 && (route.name === 'bot' || route.name === 'room')) go({ name: 'list' });
    }
  }

  // ---------- live updates: long poll ----------
  function startLoop() {
    if (S.loop || !S.store || !S.visible || S.destroyed) return;
    const gen = ++S.loopGen;
    const ctrl = new AbortController();
    S.loop = { gen, ctrl };
    runLoop(gen, ctrl);
  }
  function stopLoop() {
    if (S.loop) { try { S.loop.ctrl.abort(); } catch { /* ignore */ } S.loop = null; }
  }
  const sleep = (ms) => new Promise((r) => setT(r, ms));
  async function runLoop(gen, ctrl) {
    let backoff = 0;
    const alive = () => S.loop && S.loop.gen === gen;
    while (alive()) {
      const t0 = now();
      try {
        const r = await api('GET', `/api/changes?since=${S.rev}&wait_ms=20000`, null, { signal: ctrl.signal });
        if (!alive()) return;
        backoff = 0;
        if (r && typeof r.rev === 'number' && r.rev !== S.rev) {
          const target = r.rev;
          await refresh();
          if (S.rev < target) S.rev = target;
        } else if (now() - t0 < 300) {
          await sleep(1000);
        }
      } catch (e) {
        if (!alive() || ctrl.signal.aborted) return;
        setConn('retry');
        backoff = backoff ? Math.min(backoff * 2, 8000) : 1000;
        await sleep(Math.max(backoff, (S.rateUntil || 0) - now()));
      }
    }
  }

  // ---------- presence ----------
  function postPresence(visible) {
    if (!S.store || S.screen === 'unreachable' || S.screen === 'pair') return Promise.resolve();
    return api('POST', '/api/push/presence', { visible }).catch(() => {});
  }
  function startPresence() {
    stopPresence();
    if (!S.store || !S.visible) return;
    postPresence(true);
    const tick = () => {
      S.presenceTimer = setT(() => {
        S.presenceTimer = null;
        if (!S.visible || !S.store || S.destroyed) return;
        postPresence(true).then(tick, tick);
      }, 20000);
    };
    tick();
  }
  function stopPresence() {
    if (S.presenceTimer) { clearT(S.presenceTimer); S.presenceTimer = null; }
  }

  // ---------- sheets ----------
  const openSheets = [];
  function openSheet(build) {
    const close = () => { backdrop.remove(); doc.removeEventListener('keydown', onKey); const i = openSheets.indexOf(close); if (i >= 0) openSheets.splice(i, 1); };
    const onKey = (ev) => { if (ev.key === 'Escape') close(); };
    const sheet = h('div', { class: 'sheet', role: 'dialog', 'aria-modal': 'true' });
    const backdrop = h('div', { class: 'backdrop', onclick: (ev) => { if (ev.target === backdrop) close(); } }, sheet);
    build(sheet, close);
    overlay.append(backdrop);
    doc.addEventListener('keydown', onKey);
    openSheets.push(close);
    return close;
  }
  function confirmSheet({ title, body, ok, danger }) {
    return new Promise((resolve) => {
      let closeFn;
      const finish = (v) => { closeFn(); resolve(v); };
      closeFn = openSheet((sheet) => {
        sheet.append(
          h('h2', { text: title }),
          body ? h('p', { text: body }) : null,
          h('div', { class: 'sheet-actions' },
            h('button', { class: 'btn', type: 'button', 'data-act': 'cancel', onclick: () => finish(false), text: t('common.cancel') }),
            h('button', { class: 'btn primary' + (danger ? ' danger' : ''), type: 'button', 'data-act': 'confirm', onclick: () => finish(true), text: ok })));
      });
    });
  }

  // ---------- shared bits ----------
  function dot(state, label) {
    const words = label || stateLabel(state);
    // No words for this state (it is idle): a bare dot says nothing, so a screen reader skips it.
    return h('span', { class: 'dot', 'data-state': state || 'idle', ...(words ? { role: 'img', 'aria-label': words } : { 'aria-hidden': 'true' }) });
  }
  // The PC sends its state words in English; show them in the phone's language when we know them.
  function stateWords(b) {
    const raw = b && b.stateText;
    if (!raw) return '';
    const k = 'stx.' + String(raw).toLowerCase().replace(/[^a-z0-9]+/g, '_');
    const r = t(k);
    return r === k ? raw : r;
  }
  function stateLabel(state) {
    const k = 'state.' + state;
    const s = t(k);
    return s === k ? String(state || '') : s;
  }
  function topbar(...kids) {
    return h('div', { class: 'head' },
      h('header', { class: 'bar' }, ...kids),
      h('div', { class: 'netbar', role: 'status', hidden: true }));
  }
  function initial(name) {
    const ch = Array.from(String(name || '').trim())[0];
    return ch ? ch.toUpperCase() : '?';
  }
  // A bot (or a group, given its bots' ids) as its potato character; no id: the first letter, as before.
  function avatar(name, state, label, id, ids) {
    const art = ids && ids.length ? pileEl(doc, ids, 52) : id ? characterEl(doc, id, 52, { working: state === 'working' }) : null;
    return h('span', { class: art ? 'avatar pf-av' : 'avatar' },
      art || h('span', { class: 'avatar-ch', 'aria-hidden': 'true', text: initial(name) }),
      state ? dot(state, label) : null);
  }
  /** Where a message sits in a run from the same sender: single | first | mid | last. */
  function groupPos(keys, ats, i) {
    const same = (a, b) => keys[a] === keys[b] && keys[a] !== 'note' && Math.abs((ats[a] || 0) - (ats[b] || 0)) < 5 * 60000;
    const joinPrev = i > 0 && same(i - 1, i);
    const joinNext = i < keys.length - 1 && same(i, i + 1);
    return joinPrev ? (joinNext ? 'mid' : 'last') : (joinNext ? 'first' : 'single');
  }

  // ---------- bot list ----------
  function renderList(data) {
    const old = host.querySelector('.scroll');
    if (old) S.listScroll = old.scrollTop;
    const paused = !!data.paused;
    S.paused = paused;
    const bots = data.bots || [];
    const rooms = S.me && S.me.groups ? data.rooms || [] : [];
    const pcName = (S.me && S.me.pcName) || S.pcName || t('pc.unknown');

    noteBots(bots);
    notifyOtherChats(bots);
    // Round profile button on the left (opens Settings). No "+" on the right: a phone cannot make a bot, so there is nothing to put there.
    const bar = topbar(
      h('button', { class: 'round-btn', type: 'button', 'aria-label': t('home.profile'), 'data-act': 'settings', onclick: openSettings },
        h('span', { class: 'person-ico', 'aria-hidden': 'true' })),
      h('div', { class: 'bar-title' },
        h('h1', { text: t('list.title') }),
        h('div', { class: 'sub-line' }, connEl(), h('button', { class: 'sub pc-status', type: 'button', 'data-act': 'pc', onclick: openSettings, text: t('pc.status', { name: pcName }) }))));

    const scroll = h('div', { class: 'scroll' });
    if (S.share) scroll.append(h('button', { class: 'banner share', type: 'button', 'data-act': 'share-cancel', onclick: () => { S.share = ''; renderList(data); }, text: t('list.share_pick') }));
    if (paused) {
      scroll.append(h('button', { class: 'banner', type: 'button', 'data-act': 'resume', onclick: onResume, text: t('list.paused_resume') }));
    }
    if (!bots.length) scroll.append(h('div', { class: 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('list.empty') })));
    // Big tiles only for what adds something over the list: a bot that needs you, or a pinned bot or room. At most 4.
    // Today (when the PC has it on) replaces them.
    const todayEl = today.section();
    if (todayEl) scroll.append(todayEl);
    const tileBots = bots.filter((b) => b.pinned || b.state === 'needs_you').slice(0, 4);
    const tiles = todayEl ? null : tilesEl(tileBots, rooms.filter((r) => r.pinned).slice(0, 4 - tileBots.length));
    if (tiles) scroll.append(tiles);
    const ul = h('ul', { class: 'rows' });
    for (const b of bots) ul.append(h('li', { 'data-filter': (b.name + ' ' + (b.lastLine || '')).toLowerCase() }, botRow(b)));
    scroll.append(ul);
    const roomHead = h('h2', { class: 'section', text: t('list.rooms') });
    const rl = h('ul', { class: 'rows', 'data-list': 'rooms' });
    if (rooms.length) {
      scroll.append(roomHead);
      for (const r of rooms) rl.append(h('li', { 'data-filter': (r.name + ' ' + (r.bots || []).join(' ')).toLowerCase() }, roomRow(r)));
      scroll.append(rl);
    }
    const none = h('div', { class: 'empty nomatch', hidden: true, 'aria-live': 'polite' });
    scroll.append(none);
    const filter = () => {
      const q = (S.query || '').trim().toLowerCase();
      for (const el of scroll.querySelectorAll('[data-filter]')) el.hidden = !!q && !el.getAttribute('data-filter').includes(q);
      for (const el of scroll.querySelectorAll('.tile')) el.hidden = !!q && !(el.getAttribute('data-filter') || '').includes(q);
      if (tiles) tiles.hidden = !!q || !tiles.children.length;
      roomHead.hidden = !rooms.length || (!!q && ![...rl.children].some((li) => !li.hidden));
      const shown = [...scroll.querySelectorAll('li[data-filter]')].some((li) => !li.hidden);
      none.hidden = !q || shown;
      none.textContent = q && !shown ? t('home.search_none', { q: S.query.trim() }) : '';
    };
    const search = h('input', { class: 'search-input', type: 'search', placeholder: t('home.search'), 'aria-label': t('home.search'), enterkeyhint: 'search', autocomplete: 'off', value: S.query || '',
      onkeydown: (ev) => { if (ev.key === 'Enter') ev.target.blur(); },
      oninput: (ev) => { S.query = ev.target.value; filter(); } });
    const floatBar = h('div', { class: 'float-bar' },
      S.spacesOn ? h('button', { class: 'round-btn tab', type: 'button', 'data-tab': 'spaces', onclick: () => go({ name: 'spaces' }) },
        h('span', { class: 'tab-ico tab-spaces', 'aria-hidden': 'true' }), h('span', { class: 'tab-label', text: t('tabs.spaces') }), spacesBadge()) : null,
      // life-base: the Life tab slot (life-phone). Hidden until LIFE_TAB_READY is true AND the PC's Labs switch is on: no dead tab.
      S.lifeOn || S.watchOn ? h('button', { class: 'round-btn tab-icon', type: 'button', 'data-tab': 'life', 'aria-label': t('tabs.life'), title: t('tabs.life'), onclick: () => go({ name: S.lifeOn ? 'life' : 'watch' }) },
        h('span', { class: 'tab-ico tab-life', 'aria-hidden': 'true' })) : null,
      h('label', { class: 'search-pill' }, h('span', { class: 'search-ico', 'aria-hidden': 'true' }), search));
    filter();
    pullToRefresh(scroll);
    host.replaceChildren(h('section', { class: 'screen list' }, bar, scroll, floatBar));
    S.screen = 'list';
    paintConn();
    scroll.scrollTop = S.listScroll;
  }
  // Pull the list down from the top and let go: it reloads (the page itself cannot, overscroll is off). The list is rebuilt by the reload.
  function pullToRefresh(scroll) {
    const ind = h('div', { class: 'ptr', 'aria-hidden': 'true' });
    scroll.prepend(ind);
    const READY = 64;
    let y0 = null, pull = 0;
    const show = (px, smooth) => { pull = px; ind.style.transition = smooth ? 'height .2s' : 'none'; ind.style.height = px + 'px'; ind.textContent = px ? t(px >= READY ? 'list.release' : 'list.pull') : ''; };
    scroll.addEventListener('touchstart', (e) => { y0 = scroll.scrollTop <= 0 && e.touches.length === 1 ? e.touches[0].clientY : null; }, { passive: true });
    scroll.addEventListener('touchmove', (e) => {
      if (y0 == null) return;
      const dy = e.touches[0].clientY - y0;
      if (dy <= 0 || scroll.scrollTop > 0) { if (pull) show(0, true); y0 = dy <= 0 ? null : y0; return; }
      show(Math.min(READY + 16, Math.round(dy * 0.5)), false);
    }, { passive: true });
    const end = () => {
      const go = pull >= READY;
      y0 = null;
      show(go ? 36 : 0, true);
      if (go) { try { if (nav.vibrate) nav.vibrate(10); } catch { /* ignore */ } ind.textContent = t('list.refreshing'); Promise.resolve(refresh()).finally(() => { if (ind.isConnected) show(0, true); }); }
    };
    scroll.addEventListener('touchend', end, { passive: true });
    scroll.addEventListener('touchcancel', () => { y0 = null; show(0, true); }, { passive: true });
  }
  function spacesBadge() {
    const total = ((S.spaces && S.spaces.spaces) || []).reduce((n, sp) => n + spaceUnread(sp), 0);
    return total > 0 ? h('span', { class: 'count tab-count', 'aria-label': t('list.unread', { n: total }), text: String(total) }) : null;
  }
  // Big tiles: the character (a pile and "+N" for a big group), the name under it.
  function tilesEl(bots, rooms) {
    if (!bots.length && !rooms.length) return null;
    const grid = h('div', { class: 'tiles', 'data-n': String(bots.length + rooms.length) });
    for (const b of bots) {
      grid.append(h('button', { class: 'tile', type: 'button', 'data-tile-bot': b.id, 'data-state': b.state, 'data-filter': (b.name + ' ' + (b.lastLine || '')).toLowerCase(), onclick: () => go({ name: 'bot', id: b.id }) },
        h('span', { class: 'tile-art' }, characterEl(doc, b.id, 72, { working: b.state === 'working' }), b.unread > 0 ? h('span', { class: 'count tile-count', 'aria-label': t('list.unread', { n: b.unread }), text: String(b.unread) }) : null),
        h('span', { class: 'tile-name', text: b.name }),
        b.state === 'needs_you' ? h('span', { class: 'wait-mark', 'aria-hidden': 'true' }) : null,
        b.state === 'needs_you' && b.lastLine ? h('span', { class: 'tile-sub', text: plainLine(b.lastLine) }) : null));
    }
    for (const r of rooms) {
      const ids = r.botIds || [];
      const more = ids.length > 3 ? ids.length - 3 : 0;
      grid.append(h('button', { class: 'tile', type: 'button', 'data-tile-room': r.id, 'data-filter': (r.name + ' ' + (r.bots || []).join(' ')).toLowerCase(), onclick: () => go({ name: 'room', id: r.id }) },
        h('span', { class: 'tile-art' }, ids.length ? pileEl(doc, ids.slice(0, 3), 72) : h('span', { class: 'avatar-ch tile-letter', 'aria-hidden': 'true', text: initial(r.name) }),
          more ? h('span', { class: 'tile-more', text: '+' + more }) : null,
          r.unread > 0 ? h('span', { class: 'count tile-count', 'aria-label': t('list.unread', { n: r.unread }), text: String(r.unread) }) : null),
        h('span', { class: 'tile-name', text: r.name })));
    }
    return grid;
  }
  function botRow(b) {
    const needs = b.state === 'needs_you';
    const failed = b.state === 'problem';
    const showState = b.state && b.state !== 'idle' && !needs && !failed;
    return h('button', { class: 'row', type: 'button', 'data-bot': b.id, 'data-state': b.state, onclick: () => go({ name: 'bot', id: b.id }) },
      avatar(b.name, b.state, stateWords(b) || stateLabel(b.state), b.id),
      h('span', { class: 'row-main' },
        h('span', { class: 'row-top' },
          h('span', { class: 'row-name', text: b.name }),
          showState ? h('span', { class: 'row-state', text: stateWords(b) || stateLabel(b.state) }) : null,
          h('span', { class: 'row-time', text: fmtTime(b.lastAt, now()) })),
        h('span', { class: 'row-bottom' },
          h('span', { class: 'row-last', text: b.typing ? t('chat.typing') + '...' : (plainLine(b.lastLine) || t('list.no_messages')) }),
          needs ? h('span', { class: 'tag', text: t('list.needs_you') }) : null,
          failed ? h('span', { class: 'tag tag-err', text: stateWords(b) || stateLabel(b.state) }) : null,
          b.unread > 0 ? h('span', { class: 'count', 'aria-label': t('list.unread', { n: b.unread }), text: String(b.unread) }) : null)));
  }
  function roomRow(r) {
    const typing = r.typing && r.typing.length;
    return h('button', { class: 'row', type: 'button', 'data-room': r.id, onclick: () => go({ name: 'room', id: r.id }) },
      avatar(r.name, typing ? 'working' : 'idle', '', null, r.botIds),
      h('span', { class: 'row-main' },
        h('span', { class: 'row-top' },
          h('span', { class: 'row-name', text: r.name }),
          h('span', { class: 'row-time', text: fmtTime(r.lastMs, now()) })),
        h('span', { class: 'row-bottom' },
          h('span', { class: 'row-last', text: typing ? t('room.typing', { names: r.typing.join(', ') }) : (r.bots || []).join(', ') }),
          r.unread > 0 ? h('span', { class: 'count', text: String(r.unread) }) : null)));
  }
  // ---------- spaces: tabs, list, channels ----------
  const spaceUnread = (sp) => (typeof sp.unread === 'number' ? sp.unread : (sp.channels || []).reduce((n, c) => n + (c.unread || 0), 0));
  function backTo(route) {
    const st = win.history && win.history.state;
    if (S.depth > 0 && st && st.from === routeHash(route)) { win.history.back(); return Promise.resolve(); }
    S.depth = 0;
    return go(route, { push: false }).then(() => { try { win.history.replaceState(null, '', routeHash(route)); } catch { /* ignore */ } });
  }
  function backBtn(route) {
    return h('button', { class: 'icon-btn back', type: 'button', 'aria-label': t('common.back'), 'data-act': 'back', onclick: () => backTo(route) },
      h('span', { class: 'chev', 'aria-hidden': 'true' }));
  }
  function offlineLine() {
    return S.spaces && S.spaces.online === false ? h('div', { class: 'quiet-line', role: 'status', text: t('spaces.offline') }) : null;
  }
  // A space's round badge: its first letter on one of the theme's bot colours (the same ones the characters use).
  function spaceBadge(sp) {
    const c = botColorIndex(String(sp.id));
    const el = h('span', { class: 'avatar space-av' }, h('span', { class: 'avatar-ch', 'aria-hidden': 'true', text: initial(sp.name) }));
    el.style.setProperty('--sp-d', `var(--bot-${c})`); el.style.setProperty('--sp-l', `var(--bot-${c}-l, var(--bot-${c}))`);
    return el;
  }
  function renderSpaces() {
    const old = host.querySelector('.scroll');
    if (old) S.listScroll = old.scrollTop;
    const list = (S.spaces && S.spaces.spaces) || [];
    const pcName = (S.me && S.me.pcName) || S.pcName || t('pc.unknown');
    const bar = topbar(
      backBtn({ name: 'list' }),
      h('div', { class: 'bar-title' },
        h('h1', { text: t('spaces.title') }),
        h('div', { class: 'sub-line' }, connEl(), h('button', { class: 'sub pc-status', type: 'button', 'data-act': 'pc', onclick: openSettings, text: t('pc.status', { name: pcName }) }))),
      h('button', { class: 'round-btn', type: 'button', 'aria-label': t('list.settings'), 'data-act': 'settings', onclick: openSettings },
        h('span', { class: 'person-ico', 'aria-hidden': 'true' })));
    const scroll = h('div', { class: 'scroll' }, offlineLine());
    if (!list.length) scroll.append(h('div', { class: 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('spaces.empty') })));
    const ul = h('ul', { class: 'rows' });
    for (const sp of list) {
      const n = spaceUnread(sp);
      ul.append(h('li', {}, h('button', { class: 'row', type: 'button', 'data-space': sp.id, onclick: () => go({ name: 'space', id: sp.id }) },
        spaceBadge(sp),
        h('span', { class: 'row-main' },
          h('span', { class: 'row-top' }, h('span', { class: 'row-name', text: sp.name })),
          h('span', { class: 'row-bottom' },
            h('span', { class: 'row-last', text: (sp.channels || []).map((c) => c.name).join(', ') || t('spaces.no_channels') }),
            n > 0 ? h('span', { class: 'count', 'aria-label': t('list.unread', { n }), text: String(n) }) : null)))));
    }
    scroll.append(ul);
    host.replaceChildren(h('section', { class: 'screen chat spaces' }, bar, scroll));
    S.screen = 'spaces';
    paintConn();
    scroll.scrollTop = S.listScroll;
  }
  function renderSpace(sid) {
    const sp = ((S.spaces && S.spaces.spaces) || []).find((x) => String(x.id) === String(sid));
    if (!sp) { backTo({ name: 'spaces' }); return; }
    const chans = sp.channels || [];
    const bar = topbar(
      backBtn({ name: 'spaces' }),
      h('div', { class: 'bar-title' }, h('h1', { text: sp.name }), h('div', { class: 'sub', text: t(chans.length === 1 ? 'spaces.channel_count_one' : 'spaces.channel_count', { n: chans.length }) })),
      h('div', { class: 'bar-actions' }, connEl()));
    const scroll = h('div', { class: 'scroll' }, offlineLine());
    if (!chans.length) scroll.append(h('div', { class: 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('spaces.no_channels') })));
    const ul = h('ul', { class: 'rows' });
    for (const c of chans) {
      ul.append(h('li', {}, h('button', { class: 'row chan-row', type: 'button', 'data-channel': c.id, onclick: () => go({ name: 'channel', sid: sp.id, cid: c.id }) },
        h('span', { class: 'chan-hash', 'aria-hidden': 'true', text: '#' }),
        h('span', { class: 'row-main' },
          h('span', { class: 'row-top' }, h('span', { class: 'row-name', text: c.name })),
          c.canWrite === false ? h('span', { class: 'row-bottom' }, h('span', { class: 'row-last', text: t('spaces.read_only_tag') })) : null),
        c.unread > 0 ? h('span', { class: 'count', 'aria-label': t('list.unread', { n: c.unread }), text: String(c.unread) }) : null)));
    }
    scroll.append(ul);
    host.replaceChildren(h('section', { class: 'screen chat space' }, bar, scroll));
    S.screen = 'space';
    paintConn();
  }
  async function onPause() {
    if (!(await confirmSheet({ title: t('pause.title'), body: t('pause.body'), ok: t('pause.ok') }))) return;
    try { await api('POST', '/api/pause-all'); await refresh(); } catch (e) { if (!isAuth(e)) toast(errMsg(e, 'err.generic')); }
  }
  async function onResume() {
    try { await api('POST', '/api/resume-all'); await refresh(); } catch (e) { if (!isAuth(e)) toast(errMsg(e, 'err.generic')); }
  }

  // ---------- cards ----------
  // The quiet line that replaces a card once it is answered (same words as the desktop), with the clock time.
  function answeredLine(answer, choices) {
    const known = ['allow_once', 'allow_job', 'deny'];
    const n = String(answer).replace(/^choice:/, '');
    const i = /^\d+$/.test(n) ? Number(n) : -1;
    if (known.includes(answer)) return t('card.done.' + answer);
    if (choices[i] == null) return t('card.done.answered');
    // The PC's own choices come in English; the buttons showed them in the phone's language.
    const own = { yes: 'card.wake_yes', no: 'card.wake_no', other: 'card.wake_other', dismiss: 'card.wake_dismiss', 'sign in': 'card.sign_in', 'not now': 'card.not_now' }[String(choices[i]).trim().toLowerCase()];
    return t('card.done.chose', { label: own ? t(own) : noteText(String(choices[i])) });
  }
  // The time, with the date in front when it was not today ("12月7日 下午5:46").
  function clockTime(ms) {
    try {
      const loc = getLang() === 'zh' ? 'zh-TW' : 'en';
      const at = new Date(ms);
      const time = new Intl.DateTimeFormat(loc, { hour: 'numeric', minute: '2-digit' }).format(at);
      if (at.toDateString() === new Date(now()).toDateString()) return time;
      return new Intl.DateTimeFormat(loc, { month: 'short', day: 'numeric' }).format(at) + ' ' + time;
    } catch { return ''; }
  }
  // `say`: where the words of "Other" go when the card is in a group's chat.
  // afterAnswer(done): the chat swaps the card for `done` and keeps it across refreshes; onStale(): the answer failed, re-read the card.
  function buildCard(botId, card, afterAnswer, onStale, say) {
    const box = h('section', { class: 'card', 'data-card': card.id, 'data-kind': card.kind });
    const buttons = [];
    const choices = Array.isArray(card.choices) ? card.choices : [];
    const busy = (on) => { buttons.forEach((x) => { x.disabled = on; }); if (on) box.setAttribute('aria-busy', 'true'); else box.removeAttribute('aria-busy'); };
    const closeCard = (answer, label) => {
      const done = h('div', { class: 'card-done', role: 'status', 'data-card': card.id },
        h('span', { class: 'done-text', text: answeredLine(answer, choices.map(String)) }), h('span', { class: 'when', text: clockTime(now()) }));
      done.dataset.at = String(now());
      if (label) done.dataset.stamp = label;
      box.replaceWith(done);
      afterAnswer(done);
    };
    // `text`: what the person typed under "Other"; it goes to the chat once the card is answered.
    const submit = async (answer, text, label) => {
      busy(true);
      try {
        await api('POST', `/api/bots/${enc(botId)}/cards/${enc(card.id)}/answer`, { answer });
        closeCard(answer, label);
        if (text) api('POST', say || `/api/bots/${enc(botId)}/send`, { text }).then(() => refresh(), (e) => { if (!isAuth(e)) toast(errMsg(e, 'err.answer')); });
      } catch (e) {
        busy(false);
        if (!isAuth(e)) { toast(errMsg(e, 'err.answer')); onStale(); }
      }
    };
    const add = (label, answer, cls) => {
      const b = h('button', { class: 'btn ' + (cls || ''), type: 'button', text: label });
      b.addEventListener('click', () => submit(answer, undefined, label));
      buttons.push(b);
      return b;
    };
    // "Other": the buttons give way to a text box right where the thumb is; Send answers the card and sends the words.
    const otherButton = (label, i) => {
      const b = h('button', { class: 'btn', type: 'button', 'data-act': 'other', text: label });
      b.addEventListener('click', () => {
        const ta = h('textarea', { class: 'card-other', rows: 3, maxlength: 2000, 'aria-label': t('card.other'), placeholder: t('card.other'), enterkeyhint: 'enter' });
        const send = h('button', { class: 'btn primary', type: 'button', 'data-act': 'other-send', text: t('card.other_send'), disabled: true });
        const back = h('button', { class: 'btn', type: 'button', 'data-act': 'other-cancel', text: t('common.cancel') });
        const form = h('div', { class: 'card-otherbox' }, ta, h('div', { class: 'card-actions' }, back, send));
        ta.addEventListener('input', () => { send.disabled = !ta.value.trim(); });
        send.addEventListener('click', () => submit(String(i), ta.value.trim(), label));
        back.addEventListener('click', () => { form.remove(); actions.hidden = false; });
        buttons.push(send, back);
        actions.hidden = true;
        actions.after(form);
        ta.focus();
        try { form.scrollIntoView({ block: 'nearest' }); } catch { /* ignore */ }
      });
      buttons.push(b);
      return b;
    };
    const actions = h('div', { class: 'card-actions' });
    const head = [];
    // A connector card already says "Connect X on your PC" below; the same words as a title would be a repeat.
    if (card.action && card.connector == null) head.push(h('div', { class: 'card-action', text: card.kind === 'approval' ? card.action : noteText(card.action) }));

    if (card.login != null) {
      box.setAttribute('data-variant', 'login');
      head.push(h('div', { class: 'card-origin', text: String(card.login) }));
      // Only the Android app can take a password: in its own window, sealed for the PC before it leaves the phone. This page (which
      // may come through a tunnel) never asks for one and only hears how it went. A browser or an older app signs in on the PC.
      const bridge = app();
      const native = !!bridge && typeof bridge.signIn === 'function';
      head.push(h('p', { class: 'card-note', text: t(native ? 'card.login_app' : 'card.login_pc') }));
      head.push(h('p', { class: 'card-sub', text: t(native ? 'card.login_app_hint' : bridge ? 'card.login_update' : 'card.login_hint') }));
      if (native) {
        const b = h('button', { class: 'btn primary', type: 'button', 'data-act': 'sign-in', text: t('card.sign_in') });
        b.addEventListener('click', () => {
          if (win.potatoSignIn) return; // the app's window is already opening for another card
          busy(true);
          win.potatoSignIn = (word) => {
            win.potatoSignIn = null;
            if (word === 'ok') { closeCard('0', t('card.sign_in')); return; }
            busy(false);
            if (word !== 'cancel') onStale();
          };
          let opened = false;
          try { opened = bridge.signIn(S.store.token, String(botId), String(card.id)); } catch { /* ignore */ }
          if (!opened) { win.potatoSignIn = null; busy(false); toast(t('err.answer')); }
        });
        buttons.push(b);
        actions.append(b);
      }
      const last = choices.length - 1;
      if (last >= 0 && String(choices[last]).trim().toLowerCase() === 'not now') {
        actions.append(add(t('card.not_now'), String(last)));
      }
    } else if (card.wfSave != null) {
      // Saving a workflow is only done on the PC, where the whole text can be read; here only Not now.
      box.setAttribute('data-variant', 'connector');
      head.push(h('p', { class: 'card-note', text: t('card.wf_save_pc') }));
      choices.forEach((c, i) => { if (i > 0) actions.append(add(noteText(String(c)), String(i))); });
    } else if (card.connector != null) {
      box.setAttribute('data-variant', 'connector');
      head.push(h('p', { class: 'card-note', text: t('card.connector', { service: card.connector }) }));
      head.push(h('p', { class: 'card-sub', text: t('card.connector_hint') }));
      choices.forEach((c, i) => { if (i > 0) actions.append(add(String(c), String(i))); });
    } else if (card.keepGoing != null) {
      box.setAttribute('data-variant', 'keepgoing');
      head.push(h('p', { class: 'card-note', text: String(card.keepGoing) }));
      choices.forEach((c, i) => actions.append(add(String(c), String(i), i === 0 ? 'primary' : '')));
    } else if (card.mcpAdd) {
      box.setAttribute('data-variant', 'mcp');
      head.push(h('p', { class: 'card-note', text: t('card.mcp', { name: card.mcpAdd.name }) }));
      if (card.mcpAdd.url) head.push(h('div', { class: 'card-origin', text: String(card.mcpAdd.url) }));
      choices.forEach((c, i) => actions.append(add(String(c), String(i), i === 0 ? 'primary' : '')));
    } else if (card.kind === 'approval') {
      box.setAttribute('data-variant', 'approval');
      const command = String(card.action || '');
      if (command.length > 400 || command.split('\n').length > 8) head.push(h('p', { class: 'card-sub', text: command.includes('\n') ? t('card.long', { n: command.split('\n').length }) : t('card.long_one') }));
      if (card.folder) head.push(h('div', { class: 'card-origin', text: t('card.folder', { folder: card.folder }) }));
      actions.append(add(t('card.allow_once'), 'allow_once', 'primary'));
      if (!card.noJobAllow) actions.append(add(t('card.allow_job'), 'allow_job'));
      actions.append(add(t('card.deny'), 'deny'));
    } else {
      box.setAttribute('data-variant', 'question');
      // A wake-up question (card.wake) always carries the English Yes / No / Other / Dismiss: show them in the phone's language.
      const WAKE = ['yes', 'no', 'other', 'dismiss'];
      const word = (c, i) => (card.wake && WAKE.includes(String(c).trim().toLowerCase()) ? t('card.wake_' + String(c).trim().toLowerCase()) : noteText(String(c)));
      if (card.wake) {
        head.push(h('div', { class: 'card-origin', 'data-wake': '', text: [card.wake.app, card.wake.notebook].filter(Boolean).join(' · ') }));
      }
      choices.forEach((c, i) => actions.append(/^\s*(other|其他)\s*$/i.test(String(c)) ? otherButton(word(c, i), i) : add(word(c, i), String(i), i === 0 ? 'primary' : '')));
    }
    if (card.why) head.push(h('p', { class: 'card-why', text: t('card.why', { why: noteText(card.why) }) }));
    box.append(...head, actions);
    return box;
  }

  // ---------- steps ----------
  function stepRow(s) {
    const status = s.status || 'running';
    return h('li', { class: 'step', 'data-status': status },
      h('span', { class: 'step-mark', role: 'img', 'aria-label': t(status === 'running' || status === 'done' || status === 'retry' ? 'step.' + status : 'step.error') }),
      h('span', { class: 'step-text' },
        h('span', { class: 'step-tool', text: toolLabel(s.tool || '') }),
        s.detail ? h('span', { class: 'step-detail', text: s.detail }) : null,
        s.why ? h('span', { class: 'step-why', text: s.why }) : null));
  }
  // A plain wait is not worth a card: only steps that did something show.
  const TRIVIAL_TOOLS = new Set(['wait', 'sleep', 'wait_until', 'wait_cancel', 'delay', 'pause']);
  const visibleSteps = (steps) => (steps || []).filter((s) => s && s.tool && !TRIVIAL_TOOLS.has(String(s.tool)));
  function stepsBlock(all, running, titleOverride, view) {
    const steps = visibleSteps(all);
    if (!steps.length) return null;
    const n = steps.length;
    const failedN = steps.filter((s) => s.status && !['running', 'done', 'retry'].includes(s.status)).length;
    const title = titleOverride || t((running ? 'step.title_running' : 'step.title_done') + (n === 1 ? '_one' : ''), { n }) + (failedN ? ' · ' + t('step.failed_n', { n: failedN }) : '');
    const det = h('details', { class: 'steps', 'data-running': running ? '1' : '0' },
      h('summary', { text: title }),
      h('ul', {}, steps.map(stepRow)));
    const want = view && view.stepsOpen != null ? view.stepsOpen : running;
    if (want) det.setAttribute('open', '');
    det.querySelector('summary').addEventListener('click', () => { if (view) view.stepsOpen = !det.open; });
    return det;
  }

  // ---------- photo helpers ----------
  function blobToB64(blob) {
    return new Promise((resolve, reject) => {
      const fr = new win.FileReader();
      fr.onload = () => resolve(String(fr.result).split(',')[1] || '');
      fr.onerror = () => reject(fr.error);
      fr.readAsDataURL(blob);
    });
  }
  async function downscale(file) {
    if (typeof win.createImageBitmap !== 'function') return null;
    const bmp = await win.createImageBitmap(file);
    const big = Math.max(bmp.width, bmp.height);
    const scale = Math.min(1, MAX_EDGE / big);
    if (scale === 1 && file.size < 1500000 && /jpe?g/i.test(file.type)) return null;
    const c = doc.createElement('canvas');
    c.width = Math.round(bmp.width * scale);
    c.height = Math.round(bmp.height * scale);
    const ctx = c.getContext && c.getContext('2d');
    if (!ctx) return null;
    ctx.drawImage(bmp, 0, 0, c.width, c.height);
    return new Promise((res) => c.toBlob(res, 'image/jpeg', 0.85));
  }
  async function toPayload(file) {
    let blob = file;
    let name = file.name || 'photo.jpg';
    try {
      const d = await downscale(file);
      if (d) { blob = d; name = name.replace(/\.[^.]+$/, '') + '.jpg'; }
    } catch { /* send the original */ }
    return { name, kind: 'image', data: await blobToB64(blob) };
  }

  // ---------- composer (shared by bot chat and room chat) ----------
  function buildComposer({ placeholder, allowPhotos, onSend, onStop }) {
    const st = { files: [], busy: false, replying: false };
    const ta = h('textarea', { rows: 1, placeholder, 'aria-label': placeholder, enterkeyhint: 'enter', autocomplete: 'off' });
    const chips = h('div', { class: 'chips' });
    const sendBtn = h('button', { class: 'send', type: 'submit', disabled: true },
      h('span', { class: 'sr', text: t('chat.send') }), h('span', { class: 'send-ico', 'aria-hidden': 'true' }));
    // While the bot writes and the box is empty, the round button is a square Stop (as on the PC); with words in the box it sends.
    const stopBtn = onStop ? h('button', { class: 'send stop', type: 'button', hidden: true, 'data-act': 'stop-reply', onclick: async () => {
      stopBtn.disabled = true;
      try { await onStop(); } finally { stopBtn.disabled = false; }
    } }, h('span', { class: 'sr', text: t('chat.stop') }), h('span', { class: 'stop-ico', 'aria-hidden': 'true' })) : null;
    let fileInput = null;
    const sync = () => {
      const showStop = !!stopBtn && st.replying && !ta.value.trim() && !st.files.length;
      if (stopBtn) { stopBtn.hidden = !showStop; sendBtn.hidden = showStop; }
      sendBtn.disabled = st.busy || (!ta.value.trim() && !st.files.length);
      ta.style.height = 'auto';
      ta.style.height = Math.min(ta.scrollHeight || 0, 122) + 'px';
    };
    const renderChips = () => {
      chips.replaceChildren(...st.files.map((f, i) => h('span', { class: 'chip' },
        h('span', { class: 'chip-name', text: f.name || 'photo' }),
        h('button', {
          type: 'button', class: 'chip-x', 'aria-label': t('chat.photo_remove'),
          onclick: () => { st.files.splice(i, 1); renderChips(); sync(); }, text: '×'
        }))));
    };
    ta.addEventListener('input', sync);
    // Enter is a new line (phone keyboards). A hardware keyboard can send with Ctrl/Cmd+Enter.
    ta.addEventListener('keydown', (ev) => {
      if (ev.key === 'Enter' && (ev.ctrlKey || ev.metaKey) && !sendBtn.disabled) {
        ev.preventDefault();
        if (form.requestSubmit) form.requestSubmit(); else sendBtn.click();
      }
    });
    ta.addEventListener('focus', () => {
      if (S.view && S.view.stick) { S.view.stick(); setT(() => { if (S.view && S.view.stick) S.view.stick(); }, 350); }
    });
    let photoBtn = null;
    if (allowPhotos) {
      fileInput = h('input', { type: 'file', accept: 'image/*', multiple: true, hidden: true, 'aria-label': t('chat.photo') });
      fileInput.addEventListener('change', () => {
        const picked = Array.from(fileInput.files || []);
        for (const f of picked) {
          if (st.files.length >= MAX_PHOTOS) { toast(t('chat.photo_max')); break; }
          st.files.push(f);
        }
        try { fileInput.value = ''; } catch { /* ignore */ }
        renderChips(); sync();
      });
      photoBtn = h('button', { class: 'icon-btn photo', type: 'button', 'aria-label': t('chat.photo'), 'data-act': 'photo', onclick: () => fileInput.click() },
        h('span', { class: 'plus', 'aria-hidden': 'true' }));
    }
    // Speech to text with the browser's own recognizer; no button when it has none.
    let micBtn = null;
    const Rec = win.SpeechRecognition || win.webkitSpeechRecognition;
    if (Rec) {
      let rec = null;
      const setMic = (on) => { micBtn.setAttribute('aria-pressed', on ? 'true' : 'false'); micBtn.setAttribute('aria-label', t(on ? 'chat.mic_stop' : 'chat.mic')); };
      micBtn = h('button', { class: 'icon-btn mic', type: 'button', 'aria-pressed': 'false', 'aria-label': t('chat.mic'), 'data-act': 'mic', onclick: () => {
        if (rec) { rec.muted = true; rec.stop(); return; }
        const base = ta.value;
        const r = new Rec();
        r.lang = getLang() === 'zh' ? 'zh-TW' : 'en-US';
        r.interimResults = true;
        r.onresult = (ev) => {
          if (r.muted) return;
          const said = Array.from(ev.results).map((x) => x[0].transcript).join('');
          ta.value = base + (base && !/\s$/.test(base) ? ' ' : '') + said;
          sync();
        };
        // Say why nothing was typed; the code in brackets is what a bug report needs ('aborted' is our own stop).
        const failed = (code) => { if (!r.muted && code !== 'aborted') toast(code === 'not-allowed' ? t('chat.mic_denied') : t('chat.mic_failed') + ' (' + code + ')'); };
        r.onerror = (ev) => failed((ev && ev.error) || 'unknown');
        r.onnomatch = () => failed('no-speech');
        r.onend = () => { rec = null; setMic(false); };
        rec = r; setMic(true);
        try { r.start(); } catch { rec = null; setMic(false); }
      } }, h('span', { class: 'mic-ico', 'aria-hidden': 'true' }));
    }
    const form = h('form', { class: 'composer', onsubmit: async (ev) => {
      ev.preventDefault();
      const text = ta.value.trim();
      const files = st.files.slice();
      if (st.busy || (!text && !files.length)) return;
      if (micBtn && micBtn.getAttribute('aria-pressed') === 'true') micBtn.click();
      st.busy = true; sync();
      ta.value = ''; st.files = []; renderChips();
      try {
        await onSend(text, files);
      } catch (e) {
        ta.value = ta.value ? text + '\n' + ta.value : text;
        st.files = files.concat(st.files).slice(0, MAX_PHOTOS); renderChips();
        if (!isAuth(e) && !(e && e.quiet)) toast(errMsg(e, 'err.send'));
      } finally { st.busy = false; sync(); }
    } }, photoBtn, fileInput, ta, micBtn, sendBtn, stopBtn);
    // Edit: the words of an earlier message go back into an empty box (never over words being typed).
    const fill = (text) => {
      if (ta.value.trim()) return false;
      ta.value = text; sync(); ta.focus();
      try { ta.setSelectionRange(text.length, text.length); } catch { /* ignore */ }
      return true;
    };
    return { form, chips, ta, fill, setReplying: (on) => { if (st.replying !== on) { st.replying = on; sync(); } } };
  }

  // Hold a message for half a second to copy its text. Plain http (a LAN address) has no clipboard API: fall back to a hidden textarea.
  function copyText(text) {
    try { if (nav.clipboard && nav.clipboard.writeText && win.isSecureContext !== false) return Promise.resolve(nav.clipboard.writeText(text)); } catch { /* fall through */ }
    const ta = doc.createElement('textarea');
    ta.value = text; ta.setAttribute('readonly', ''); ta.style.cssText = 'position:fixed;top:0;left:0;opacity:0';
    doc.body.appendChild(ta); ta.select();
    let ok = false;
    try { ok = doc.execCommand('copy'); } catch { /* ignore */ }
    ta.remove();
    return ok ? Promise.resolve() : Promise.reject(new Error('copy'));
  }
  // One listener on the (never replaced) message list, so a live refresh that rebuilds the bubbles mid-hold cannot lose the timer.
  // The text is read when the finger lands. Works for bot chat, rooms and channels.
  function longPressCopy(list) {
    let timer = null;
    const cancel = () => { if (timer) { clearT(timer); timer = null; } };
    list.addEventListener('touchstart', (e) => {
      cancel();
      const bubble = e.target && e.target.closest ? e.target.closest('.bubble') : null;
      const txt = bubble && !bubble.closest('.msg.note') ? bubble.querySelector('.txt') : null;
      const text = txt && (txt.dataset.raw || txt.textContent);
      if (!text) return;
      timer = setT(() => {
        timer = null;
        try { if (nav.vibrate) nav.vibrate(12); } catch { /* ignore */ }
        // A visible Copy: the hold is not a secret gesture any more.
        openSheet((sheet, close) => sheet.append(
          h('div', { class: 'group menu-list' }, h('button', { class: 'list-row', type: 'button', 'data-act': 'copy-msg', onclick: () => { close(); copyText(text).then(() => toast(t('chat.copied')), () => {}); } }, h('span', { text: t('chat.copy_msg') }))),
          h('div', { class: 'sheet-actions' }, h('button', { class: 'btn', type: 'button', onclick: close, text: t('common.close') }))));
      }, 550);
    }, { passive: true, capture: true });
    for (const ev of ['touchmove', 'touchend', 'touchcancel']) list.addEventListener(ev, cancel, { passive: true, capture: true });
    list.addEventListener('contextmenu', (e) => { if (e.target && e.target.closest && e.target.closest('.bubble .txt')) e.preventDefault(); });
  }

  // ---------- bot chat ----------
  // "Had an error" / "Stopped" under the bot's name: say it in the chat and offer one tap to go on (as on the desktop).
  // shortcut: matches the PC's stateText words; the other problems (key, Node, limit) need a fix on the PC, so no button.
  function problemCard(data) {
    const bot = data.bot || {};
    const yours = bot.stateText === 'You stopped this';
    if ((bot.state !== 'problem' && !yours) || data.typing || bot.typing) return null;
    const stopped = bot.stateText === 'Stopped';
    if (!stopped && !yours && bot.stateText !== 'Had an error') return null;
    const last = [...(data.messages || [])].reverse().find((m) => m.from && m.from.kind === 'you' && m.text);
    const text = stopped || yours || (last && last.text);
    const box = h('section', { class: 'card-problem', role: 'status', 'data-variant': 'problem' }, h('div', { class: 'card-note', text: t(yours ? 'chat.you_stopped' : stopped ? 'chat.stopped' : 'chat.error') }));
    // Say which message it is about. The PC decides what is sent: the same line, or "continue" when steps may have run.
    if (text && !stopped && !yours) box.append(h('p', { class: 'card-sub retry-quote', text: t('chat.retry_sub', { text: String(text).replace(/\s+/g, ' ').slice(0, 90) }) }));
    if (text) {
      const b = h('button', { class: yours ? 'btn' : 'btn primary', type: 'button', 'data-act': 'retry', text: t(yours ? 'chat.again' : stopped ? 'chat.continue' : 'chat.retry') });
      b.addEventListener('click', async () => {
        b.disabled = true;
        try { await api('POST', `/api/bots/${enc(data.bot.id)}/retry`, {}); await refresh(); } catch (e) { b.disabled = false; if (!isAuth(e)) toast(errMsg(e, 'err.send')); }
      });
      box.append(h('div', { class: 'card-actions' }, b));
    }
    return box;
  }

  // A bot's reply as markdown (code with a Copy button, lists, tables, links). `raw` keeps the plain text for long-press copy.
  function mdInto(box, text) {
    if (box.dataset.raw === text) return; // a live refresh must not reset a code block the reader is scrolling sideways
    box.dataset.raw = text;
    box.replaceChildren(renderMarkdown(text, doc, { copyLabel: t('chat.copy_code'), onCopy: (code) => copyText(code).then(() => toast(t('chat.copied')), () => {}) }));
  }
  // "Sources": one chip per link in a reply (two or more), as ChatGPT shows them under a web answer.
  function sourceChips(text) {
    const seen = new Set();
    const urls = linksIn(text).filter((u) => !seen.has(hostOf(u)) && seen.add(hostOf(u))); // one chip per site
    if (urls.length < 2) return null;
    return h('div', { class: 'srcs', role: 'list', 'aria-label': t('chat.sources') }, urls.slice(0, 6).map((u) => {
      const a = h('a', { class: 'src', href: u, target: '_blank', rel: 'noopener noreferrer', role: 'listitem', text: hostOf(u) });
      return a;
    }));
  }

  function buildChat(botId) {
    const v = { id: botId, locals: [], stepsOpen: null, rendered: false, data: null, cardEls: new Map(), doneEls: [], pics: picStore(), editId: null, limit: 200 };
    v.destroy = () => v.pics.free();
    let localSeq = 0;
    // The name pill looks like a button, so it is one: it opens the profile.
    const title = h('div', { class: 'bar-title tap', role: 'button', tabindex: '0', 'aria-label': t('menu.profile') });
    const msgs = h('div', { class: 'msgs' }, spinBox());
    longPressCopy(msgs);
    // The chat holds the newest 200 messages; this asks the PC for more (up to 500, its limit) and keeps your place.
    const earlier = h('button', { class: 'earlier', type: 'button', 'data-act': 'earlier', hidden: true, text: t('chat.earlier'), onclick: async () => {
      const oldH = scroll.scrollHeight, oldTop = scroll.scrollTop;
      v.limit = Math.min(500, v.limit + 150);
      earlier.disabled = true;
      await refresh();
      earlier.disabled = false;
      scroll.scrollTop = oldTop + (scroll.scrollHeight - oldH);
    } });
    const stepsHost = h('div', { class: 'steps-host' });
    const typingEl = h('div', { class: 'typing', hidden: true, 'aria-label': t('chat.typing') },
      h('span', {}), h('span', {}), h('span', {}));
    // Pending cards are part of the conversation: they sit at the bottom of the list, so the list keeps the height.
    const cardsEl = h('div', { class: 'cards' });
    // The reply as it is written; the saved message replaces it.
    const partialEl = h('div', { class: 'msg theirs', hidden: true }, h('div', { class: 'bubble' }, h('div', { class: 'txt md-txt' })));
    // A whole new reply is read out once (the streaming text above is not, so a screen reader is not read to token by token).
    const sayEl = h('div', { class: 'sr', role: 'status', 'aria-live': 'polite' });
    const scroll = h('div', { class: 'scroll chat-scroll' }, earlier, msgs, stepsHost, partialEl, cardsEl, typingEl, sayEl);
    const jobBar = h('div', { class: 'jobbar', hidden: true });
    // One pill: "needs you" when a card waits, otherwise "jump to latest". Shown whenever the reader scrolled up.
    // "N things need you" goes to the first waiting card; the plain arrow goes to the newest message.
    const needsPill = h('button', { class: 'needs-pill', type: 'button', 'data-act': 'needs', hidden: true, onclick: () => {
      const first = needsPill.getAttribute('data-kind') === 'needs' ? cardsEl.querySelector('.card') : null;
      if (first && first.scrollIntoView) first.scrollIntoView({ block: 'start' }); else v.stick();
    } });
    const composer = buildComposer({
      placeholder: t('chat.placeholder'), allowPhotos: true,
      onStop: async () => {
        try { await api('POST', `/api/bots/${enc(botId)}/stop`); await refresh(); } catch (e) { if (!isAuth(e)) toast(errMsg(e, 'err.generic')); }
      },
      onSend: async (text, files) => {
        const local = { id: 'local-' + (++localSeq), from: { kind: 'you' }, kind: 'text', text, at: now(), local: true, nfiles: files.length };
        const own = files.map((f) => ({ name: f.name || 'photo', url: v.pics.own(f) })).filter((p) => p.url);
        if (own.length) local.pics = own;
        v.locals.push(local);
        renderMsgs(true);
        try {
          const payload = await Promise.all(files.map(toPayload));
          // the PC refuses bodies over 14 MB: say so now instead of uploading it all first
          if (payload.reduce((n, f) => n + f.data.length, 0) > 12e6) throw new ApiError(413, 'too_big', t('chat.photo_big'));
          const r = await api('POST', `/api/bots/${enc(botId)}/send`, { text, files: payload });
          local.sid = r && r.id != null ? String(r.id) : null;
          await refresh();
          v.locals = v.locals.filter((l) => !l.sid);
          renderMsgs(true);
        } catch (e) {
          v.locals = v.locals.filter((l) => l !== local);
          renderMsgs(false);
          throw e;
        }
      }
    });
    const dock = h('footer', { class: 'dock' }, needsPill, composer.chips, composer.form);
    shareInto(v, composer.ta);
    const back = backBtn({ name: 'list' });
    const actions = h('div', { class: 'bar-actions' });
    const head = topbar(back, title, actions);
    head.append(jobBar);
    const el = h('section', { class: 'screen chat' }, head, scroll, dock);
    // keep the list pinned to the newest message unless the reader scrolled up
    let pinned = true;
    const paintPill = () => {
      const n = (v.data && v.data.cards ? v.data.cards.length : 0);
      // How many messages came while the reader was scrolled up: the number sits on the arrow.
      if (pinned && v.allIds && v.allIds.length) v.seenId = v.allIds[v.allIds.length - 1];
      const at = v.allIds ? v.allIds.lastIndexOf(v.seenId) : -1;
      const fresh = !pinned && at >= 0 ? v.allIds.length - 1 - at : 0;
      needsPill.hidden = pinned;
      needsPill.setAttribute('data-kind', n > 0 ? 'needs' : 'jump');
      needsPill.textContent = n > 0 ? t(n === 1 ? 'chat.needs_you_one' : 'chat.needs_you', { n }) : t('chat.jump');
      if (n === 0 && fresh > 0) { needsPill.setAttribute('data-count', fresh > 99 ? '99+' : String(fresh)); needsPill.setAttribute('aria-label', t('chat.jump') + ': ' + t('chat.new_n', { n: fresh })); }
      else { needsPill.removeAttribute('data-count'); needsPill.removeAttribute('aria-label'); }
    };
    scroll.addEventListener('scroll', () => { pinned = scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 80; paintPill(); });
    v.stick = () => { scroll.scrollTop = scroll.scrollHeight; pinned = true; paintPill(); };
    v.onViewport = () => { if (pinned) scroll.scrollTop = scroll.scrollHeight; };
    const hasComputer = () => !!((v.data && v.data.bot && v.data.bot.computer) || (S.botsById[botId] && S.botsById[botId].computer));
    const openProfile = () => {
      const bot = (v.data && v.data.bot) || S.botsById[botId] || {};
      openInfo({ name: bot.name || '', botId, computerId: hasComputer() ? botId : null,
        rows: [[t('info.state'), stateWords(bot) || stateLabel(bot.state)], [t('settings.pc'), pcNow()], [t('settings.connection'), t('conn.' + connState())]] });
    };
    title.addEventListener('click', openProfile);
    title.addEventListener('keydown', (ev) => { if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); openProfile(); } });
    // The model chip: Small / Medium / Large, exact names under Advanced. Hidden when the PC has no models read (agent null) or is older (404).
    v.model = null;
    v.runsOn = false;
    api('GET', `/api/bots/${enc(botId)}/runs`).then((d) => { v.runsOn = !!(d && (d.runs || []).length); v.paintActions(); }).catch(() => { v.runsOn = false; });
    const loadModel = () => api('GET', `/api/bots/${enc(botId)}/model`).then((d) => { v.model = d && d.agent ? d : null; v.paintActions(); }).catch(() => { v.model = null; });
    v.paintActions = () => {
      // Until the list says whether this bot has a computer, an invisible button holds the space, so the header does not jump.
      const comp = hasComputer()
        ? h('button', { class: 'btn small computer-btn', type: 'button', 'data-act': 'computer', onclick: () => go({ name: 'computer', id: botId }), text: t('chat.computer') })
        : (S.botsKnown ? null : h('span', { class: 'btn small computer-btn computer-ph', 'aria-hidden': 'true', text: t('chat.computer') }));
      const m = v.model;
      const sizeWord = m && (m.size === 'small' || m.size === 'medium' || m.size === 'large' ? t('model.' + m.size) : t('model.other'));
      const modelBtn = m ? h('button', { class: 'btn small model-btn', type: 'button', 'data-act': 'model', title: t('model.title'), onclick: () => openModel(botId, m, (d) => { v.model = d; v.paintActions(); }), text: sizeWord }) : null;
      actions.replaceChildren(
        ...[comp, v.runsOn ? h('button', { class: 'btn small', type: 'button', 'data-act': 'runs', onclick: () => go({ name: 'runs', id: botId }), text: t('wf.open') }) : null, modelBtn,
        infoBtn(() => openChatMenu({
          profile: openProfile,
          find: () => openFind(() => (v.data && v.data.messages) || [], () => v.el),
          wake: S.watchOn && S.me && Array.isArray(S.me.caps) && S.me.caps.includes('control') ? () => go({ name: 'watch', forBot: botId }) : null
        }))].filter(Boolean));
    };
    v.paintActions();
    loadModel();

    function msgEl(m, pos) {
      const kind = m.from && m.from.kind;
      const mine = kind === 'you';
      const note = kind === 'note' || m.kind === 'note';
      const row = h('div', { class: 'msg ' + (note ? 'note' : mine ? 'mine' : 'theirs'), 'data-kind': m.kind || 'text', 'data-id': m.id, 'data-pos': pos || 'single' });
      if (m.local) row.setAttribute('data-state', m.sid ? 'sent' : 'pending');
      const bubble = h('div', { class: 'bubble' });
      if (!mine && !note && (pos === 'single' || pos === 'first' || !pos) && m.from && m.from.name) bubble.append(h('div', { class: 'who', text: m.from.name }));
      const sent = mine && m.text ? splitSent(m.text) : null;
      const shown = sent ? sent.text : m.text;
      const fileLine = !!(m.file && /^Sent a file:/.test(m.text || '')); // the card says it already
      if (fileLine) { /* no text above the card */ } else if (m.text && !mine && !note) {
        const box = h('div', { class: 'txt md-txt' });
        mdInto(box, replyText(m.text));
        bubble.append(box);
        const srcs = sourceChips(m.text);
        if (srcs) bubble.append(srcs);
      } else if (shown) bubble.append(h('div', { class: 'txt', text: note ? noteText(shown) : replyText(shown) }));
      // Files you attached come as chips (name, size, saved file); a picture shows as a thumbnail, any other file as one quiet line.
      const att = mine && Array.isArray(m.attachments) ? m.attachments : [];
      const pics = [...(sent ? sent.pics.map((p) => ({ name: p.name, path: `/api/bots/${enc(botId)}/attachment/${enc(p.file)}` })) : []), ...att.filter((a) => a.image && a.file).map((a) => ({ name: a.name, path: `/api/bots/${enc(botId)}/attachment/${enc(a.file)}` })), ...(m.pics || [])];
      for (const a of att.filter((x) => !x.image)) bubble.append(h('div', { class: 'txt', text: `${a.name}` }));
      if (m.file && m.file.kind === 'image' && m.file.id) pics.push({ name: m.file.name, path: `/api/bots/${enc(botId)}/artifact/${enc(m.file.id)}` });
      else if (m.file) bubble.append(fileCard(botId, m.file));
      if (pics.length) bubble.append(h('div', { class: 'pics' + (pics.length === 1 ? ' one' : '') }, pics.map((p) => picEl(v.pics, p))));
      if (m.chart) bubble.append(chartEl(m.chart));
      if (m.local && m.nfiles && !m.pics) bubble.append(h('div', { class: 'attach', text: t('chat.photo_n', { n: m.nfiles }) }));
      row.append(bubble);
      if (!note) {
        const meta = h('div', { class: 'meta' });
        if (m.queued) meta.append(h('span', { class: 'badge queued', text: t('chat.queued') }));
        if (m.local) meta.append(h('span', { class: 'badge sending', text: t(m.sid ? 'chat.sent' : 'chat.sending') }));
        if (m.id === v.editId) meta.append(h('button', { class: 'edit-last', type: 'button', 'data-act': 'edit', 'aria-label': t('chat.edit_label'), onclick: () => { if (!composer.fill(m.text)) toast(t('chat.edit_clear')); }, text: t('chat.edit') }));
        if (m.at) meta.append(h('span', { class: 'when', text: fmtTime(m.at, now()) }));
        row.append(meta);
      }
      return row;
    }
    function renderMsgs(stick) {
      const data = v.data;
      const server = (data && data.messages) || [];
      const ids = new Set(server.map((m) => String(m.id)));
      const locals = v.locals.filter((l) => !(l.sid && ids.has(l.sid)));
      const all = [...server, ...locals];
      v.allIds = all.map((m) => String(m.id));
      earlier.hidden = !(server.length >= v.limit && v.limit < 500);
      const newest = all[all.length - 1];
      if (v.rendered && newest && newest.id !== v.said && newest.from && newest.from.kind === 'bot' && newest.text) sayEl.textContent = (newest.from.name ? newest.from.name + ': ' : '') + String(newest.text).slice(0, 240);
      v.said = newest && newest.id;
      const nearBottom = scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 140;
      // Edit sits on your latest plain message, and only while the bot is not working (as on the PC), when this phone may type.
      const busy = !!(data && (data.typing || (data.bot && data.bot.typing) || (data.work && data.work.endedMs == null)));
      const canType = !S.me || !Array.isArray(S.me.caps) || S.me.caps.includes('type');
      const mineLast = [...all].reverse().find((m) => m.from && m.from.kind === 'you' && m.kind === 'text' && m.text && m.text.trim() && !m.file && !m.chart);
      v.editId = !busy && canType && mineLast && !mineLast.local && !splitSent(mineLast.text).pics.length && !(mineLast.attachments && mineLast.attachments.length) && !/^\[Attached /m.test(mineLast.text) ? mineLast.id : null;
      // Same messages as last time: keep the elements, so a code block or table the reader scrolled sideways stays put.
      const parts = all.map((m) => JSON.stringify([m.id, m.text, m.queued, m.sid, m.local, m.nfiles, m.pics && m.pics.length, m.file && m.file.name, m.file && m.file.id, m.file && m.file.gone, m.chart && m.chart.title, m.at ? fmtTime(m.at, now()) : '']));
      const sig = getLang() + v.editId + parts.join();
      if (sig === v.sig) { if (stick || nearBottom) { scroll.scrollTop = scroll.scrollHeight; pinned = true; } return; }
      v.sig = sig;
      if (!all.length) msgs.replaceChildren(h('div', { class: 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('chat.empty') })));
      else {
        const keys = all.map((m) => {
          const k = m.from && m.from.kind;
          return (k === 'note' || m.kind === 'note') ? 'note' : k === 'you' ? 'you' : 'bot:' + ((m.from && (m.from.id || m.from.name)) || '');
        });
        const ats = all.map((m) => Number(m.at) || 0);
        // A row that did not change keeps its element (no markdown parse again, a scrolled code block stays put): a new reply in a 2000 message chat redraws one row.
        const was = v.rows || new Map();
        const rows = new Map();
        msgs.replaceChildren(...all.map((m, i) => {
          const pos = groupPos(keys, ats, i);
          const key = String(m.id);
          const s = getLang() + pos + (m.id === v.editId) + parts[i];
          const hit = was.get(key);
          const el = hit && hit.s === s && !rows.has(key) ? hit.el : msgEl(m, pos);
          if (!rows.has(key)) rows.set(key, { s, el });
          return el;
        }));
        v.rows = rows;
      }
      if (stick || nearBottom || !v.rendered) { scroll.scrollTop = scroll.scrollHeight; pinned = true; }
    }

    v.update = (data) => {
      v.data = data;
      const bot = data.bot || {};
      title.replaceChildren(
        ...[h('div', { class: 'title-line' }, bot.id ? characterEl(doc, bot.id, 28, { working: bot.state === 'working' }) : null, h('h1', { text: bot.name || '' }), dot(bot.state, stateWords(bot))),
        bot.stateText ? h('div', { class: 'sub', text: stateWords(bot) }) : null].filter(Boolean));
      v.paintActions();
      renderMsgs(false);

      const work = data.work;
      const steps = (work && work.steps) || [];
      const running = !!work && work.endedMs == null;
      stepsHost.replaceChildren(...[stepsBlock(steps, running, null, v)].filter(Boolean));
      const live = data.typing || bot.typing ? (data.partial || '') : '';
      partialEl.hidden = !live;
      // an unfinished link or **bold at the end is held back, so no raw marks flash before it closes
      if (live) mdInto(partialEl.querySelector('.txt'), holdBack(live));
      if (live && pinned) scroll.scrollTop = scroll.scrollHeight;
      typingEl.hidden = !(data.typing || bot.typing) || !!live;
      // Stopping needs the `control` ability (the route checks it too); without it there is no button to fail.
      const job = data.job;
      const jobOn = !!(job && !JOB_DONE.has(String(job.state)));
      // One Stop at a time: while a job runs its bar has the Stop (it asks first); the composer's round Stop is for a plain reply.
      composer.setReplying(!jobOn && !!(data.typing || bot.typing) && !!S.me && Array.isArray(S.me.caps) && S.me.caps.includes('control'));

      if (job && !JOB_DONE.has(String(job.state))) {
        const last = steps.length ? steps[steps.length - 1] : null;
        const newest = job.step || (last ? [last.tool, last.detail].filter(Boolean).join(' ') : '');
        jobBar.replaceChildren(
          h('div', { class: 'job-info' },
            h('span', { class: 'job-goal', text: job.goal || t('job.goal') }),
            newest ? h('span', { class: 'job-step', text: newest }) : null,
            h('span', { class: 'job-spend', text: t('job.spent', { amount: fmtMoney(job.spendNano) }) })),
          h('button', { class: 'btn small', type: 'button', 'data-act': 'stop', onclick: onStop, text: t('job.stop') }));
        jobBar.hidden = false;
      } else {
        jobBar.replaceChildren();
        jobBar.hidden = true;
      }

      const prevCards = v.cardCount || 0;
      const cards = data.cards || [];
      // A card keeps its element between refreshes, so a press in flight keeps its disabled buttons; an answered one stays as a line.
      const keep = new Map();
      const liveEls = cards.map((c) => {
        const k = String(c.id);
        const el = v.cardEls.get(k) || buildCard(botId, c, (done) => { v.cardEls.set(k, done); refresh(); }, () => refresh());
        keep.set(k, el);
        return el;
      });
      for (const [k, el] of v.cardEls) if (!keep.has(k) && el.classList.contains('card-done')) v.doneEls = [...v.doneEls, el].slice(-2);
      v.cardEls = keep;
      // An answered line that stays past midnight gets its date.
      for (const el of v.doneEls) { const w = el.querySelector('.when'); if (w && el.dataset.at) w.textContent = clockTime(Number(el.dataset.at)); }
      const fix = problemCard(data);
      cardsEl.replaceChildren(...wakeCards.buildAll(botId, data.live, () => refresh()), ...v.doneEls, ...liveEls, ...(fix ? [fix] : []));
      v.cardCount = cards.length;
      v.rendered = true;
      // a card that just arrived is scrolled into view; otherwise only follow if the reader is at the bottom
      if (pinned || cards.length > prevCards) { scroll.scrollTop = scroll.scrollHeight; pinned = true; }
      paintPill();
    };
    async function onStop() {
      if (!(await confirmSheet({ title: t('job.stop_title'), body: t('job.stop_body'), ok: t('job.stop_ok'), danger: true }))) return;
      try { await api('POST', `/api/bots/${enc(botId)}/stop`); await refresh(); } catch (e) { if (!isAuth(e)) toast(errMsg(e, 'err.generic')); }
    }
    v.el = el;
    return v;
  }

  // ---------- computer (live screen of the bot's sandbox) ----------
  const SCREEN_STATES = new Set(['loading', 'connecting', 'connected', 'disconnected', 'failed']);
  function buildComputer(botId) {
    const v = { id: botId };
    let mode = 'view';
    let gen = 0;
    let frame = null;
    let expected = '';
    let gone = false;
    let controlOn = false;   // the PC has granted control to this phone and it must be released
    let lost = false;        // control was given back while the page was away
    let waitingYes = false;  // control was refused because the PC has not said yes (yet)
    let keepTimer = null;
    let hideTimer = null;
    let autoHid = false;
    const botPath = (x) => `/api/bots/${enc(botId)}/screen/${x}`;
    const landscape = () => { try { return !!(win.matchMedia && win.matchMedia('(orientation: landscape) and (max-height: 500px)').matches); } catch { return false; } };
    // fire and forget with keepalive, so it still goes out while the page is closing
    function fire(path) {
      if (!S.store || !S.base) return;
      try {
        Promise.resolve(deps.fetch(S.base + path, {
          method: 'POST', keepalive: true,
          headers: { 'X-Potato-Phone': '1', Authorization: 'Bearer ' + S.store.token }
        })).catch(() => {});
      } catch { /* ignore */ }
    }
    function clearKeep() { if (keepTimer) { clearT(keepTimer); keepTimer = null; } }
    function releaseControl() {
      clearKeep();
      if (!controlOn) return;
      controlOn = false;
      fire(botPath('release'));
    }
    function scheduleKeep() {
      clearKeep();
      keepTimer = setT(async () => {
        keepTimer = null;
        if (!controlOn || gone) return;
        try { await api('POST', botPath('keep')); } catch (e) {
          if (gone || isAuth(e)) return;
          if (e instanceof ApiError) { controlOn = false; mode = 'view'; paintSeg(); load('view', t('screen.control_ended')); return; }
        }
        if (controlOn && !gone) scheduleKeep();
      }, KEEP_MS);
    }

    const dotEl = h('span', { class: 'dot', 'data-state': 'working', 'aria-hidden': 'true' });
    const statusText = h('span', { class: 'screen-status-text' });
    const retryBtn = h('button', { class: 'btn small', type: 'button', 'data-act': 'screen-retry', hidden: true, onclick: () => { load(mode); }, text: t('screen.retry') });
    const statusRow = h('div', { class: 'screen-status', role: 'status', 'aria-live': 'polite' }, dotEl, statusText, retryBtn);
    const noteEl = h('div', { class: 'screen-note', hidden: true });
    const stageMsg = h('div', { class: 'stage-msg' });
    const stage = h('div', { class: 'stage' }, stageMsg);

    const segBtn = (m, label) => h('button', {
      class: 'seg-btn', type: 'button', role: 'radio', 'data-mode': m, 'aria-checked': m === mode ? 'true' : 'false',
      onclick: () => { if (m !== mode) { if (m === 'view') releaseControl(); mode = m; paintSeg(); load(m); } }, text: label
    });
    const seg = h('div', { class: 'seg', role: 'radiogroup', 'aria-label': t('screen.mode') }, segBtn('view', t('screen.view')), segBtn('control', t('screen.control')));
    function paintSeg() {
      for (const b of seg.querySelectorAll('.seg-btn')) b.setAttribute('aria-checked', b.getAttribute('data-mode') === mode ? 'true' : 'false');
    }

    const back = backBtn({ name: 'bot', id: botId });
    const botName = h('div', { class: 'sub' });
    v.paintActions = () => {
      const b = S.botsById[botId];
      botName.textContent = (b && b.name) || '';
      botName.hidden = !botName.textContent;
    };
    const title = h('div', { class: 'bar-title' }, h('div', { class: 'title-line' }, characterEl(doc, botId, 28), h('h1', { text: t('screen.title') })), botName);
    v.paintActions();
    const chromeBtn = h('button', { class: 'chrome-toggle', type: 'button', 'data-act': 'chrome', 'aria-label': t('screen.chrome'),
      onclick: () => { v.el.classList.toggle('chrome-off'); } }, h('span', { class: 'chev-up', 'aria-hidden': 'true' }));
    const hintEl = h('div', { class: 'screen-hint', role: 'status', hidden: true });
    stage.append(chromeBtn, hintEl);
    v.el = h('section', { class: 'screen chat computer' }, topbar(back, title, seg), statusRow, noteEl, stage);

    function setStatus(st, reason) {
      const live = st === 'connected';
      const bad = st === 'failed' || st === 'disconnected';
      dotEl.setAttribute('data-state', bad ? 'problem' : live ? 'live' : 'working');
      let text;
      if (st === 'starting') text = t('screen.starting');
      else if (st === 'loading') text = t('screen.loading');
      else if (st === 'connecting') text = t('screen.connecting');
      else if (st === 'connected') text = t(mode === 'control' ? 'screen.connected_control' : 'screen.connected_view');
      else if (st === 'disconnected') text = t('screen.disconnected');
      else text = st === 'error' ? (reason || t('screen.err')) : t('screen.failed');
      if ((st === 'failed' || st === 'disconnected') && reason) {
        const k = 'screen.reason.' + reason;
        const r = t(k);
        if (r !== k) text += ' ' + r;
      }
      statusText.textContent = text;
      v.status = st;
      const retry = bad || st === 'error';
      retryBtn.hidden = !retry;
      stageMsg.textContent = (st === 'starting' || st === 'error' || retry) ? text : '';
      stageMsg.hidden = !stageMsg.textContent;
      // landscape: once the screen is live the bars get out of the way; a problem brings them back
      if (retry) v.el.classList.remove('chrome-off');
      else if (live && !autoHid && landscape()) { autoHid = true; v.el.classList.add('chrome-off'); sayOnce('pm_hint_chrome', 'screen.hint_chrome'); }
      else if (live && !landscape()) sayOnce('pm_hint_rotate', 'screen.hint_rotate');
    }
    // A short line over the screen, shown the first time only (the bars hide by themselves, and a tall phone leaves empty bands).
    function sayOnce(key, textKey) {
      try { if (storage.getItem(key)) return; storage.setItem(key, '1'); } catch { return; }
      hintEl.textContent = t(textKey);
      hintEl.hidden = false;
      setT(() => { hintEl.hidden = true; }, 6000);
    }
    function dropFrame() {
      if (frame) { try { frame.remove(); } catch { /* ignore */ } frame = null; }
      expected = '';
    }
    function resolveSrc(raw) {
      const base = S.base || (loc && loc.origin) || '';
      let abs;
      try { abs = new URL(raw, base); } catch { return null; }
      let baseOrigin = '';
      try { baseOrigin = new URL(base).origin; } catch { return null; }
      if ((abs.protocol !== 'http:' && abs.protocol !== 'https:') || abs.origin !== baseOrigin) return null;
      return { origin: abs.origin, src: S.base && S.base !== pageOrigin() ? abs.href : raw };
    }
    async function load(want, note) {
      const my = ++gen;
      dropFrame();
      noteEl.hidden = !note;
      noteEl.textContent = note || '';
      setStatus('starting');
      let res;
      try {
        res = await api('POST', `/api/bots/${enc(botId)}/screen`, { mode: want });
      } catch (e) {
        if (my !== gen || gone || isAuth(e)) return;
        if (want === 'control' && e instanceof ApiError && e.status === 403) {
          mode = 'view'; paintSeg(); waitingYes = e.code === 'phone_needs_desktop_yes';
          return load('view', t(e.code === 'phone_needs_desktop_yes' ? 'screen.needs_desktop_yes' : 'screen.no_control'));
        }
        setStatus('error', errMsg(e, 'screen.err'));
        return;
      }
      if (my !== gen || gone) return;
      const ok = res && typeof res.src === 'string' && res.src ? resolveSrc(res.src) : null;
      if (!ok) { setStatus('error', t('screen.err')); return; }
      mode = res.mode === 'control' ? 'control' : 'view';
      paintSeg();
      if (mode === 'control') { controlOn = true; lost = false; scheduleKeep(); }
      expected = ok.origin;
      frame = h('iframe', { class: 'screen-frame', title: t('screen.frame'), allow: 'clipboard-read; clipboard-write; fullscreen', referrerpolicy: 'no-referrer' });
      stage.append(frame);
      frame.setAttribute('src', ok.src);
      setStatus('loading');
    }
    const onMessage = (ev) => {
      if (!frame || !frame.contentWindow || ev.source !== frame.contentWindow || ev.origin !== expected) return;
      const d = ev.data;
      if (!d || d.type !== 'pm-sbx-screen-status' || !SCREEN_STATES.has(d.status)) return;
      setStatus(d.status, typeof d.reason === 'string' ? d.reason : '');
    };
    win.addEventListener('message', onMessage);
    // The page went to the background or is closing. Control is given back after a minute away, or at once on close.
    v.onVisibility = (vis) => {
      if (vis) {
        if (hideTimer) { clearT(hideTimer); hideTimer = null; }
        if (lost && !gone) { lost = false; mode = 'view'; paintSeg(); load('view', t('screen.control_ended')); }
      } else if (controlOn && !hideTimer) {
        hideTimer = setT(() => { hideTimer = null; if (controlOn) { releaseControl(); lost = true; } }, AWAY_MS);
      }
    };
    v.onPageHide = () => { if (controlOn) { releaseControl(); lost = true; } };
    v.destroy = () => {
      gone = true; gen++;
      if (hideTimer) { clearT(hideTimer); hideTimer = null; }
      releaseControl();
      win.removeEventListener('message', onMessage);
      dropFrame();
    };
    v.mode = () => mode;
    // Control was refused for want of the PC's yes and the yes has now arrived: take control without a reload.
    v.onCanControl = (can) => { if (can && waitingYes && mode === 'view' && !gone) { waitingYes = false; mode = 'control'; paintSeg(); load('control'); } };
    load('view');
    return v;
  }

  // "@Mochi" in a room line, for a bot that is in the room, gets a soft highlight. Text nodes only (never inside code or a link).
  function mentionsIn(box, names) {
    const list = (names || []).filter(Boolean);
    if (!list.length) return;
    const at = (n) => '@' + String(n).toLowerCase();
    const walker = doc.createTreeWalker(box, 4 /* NodeFilter.SHOW_TEXT */);
    const nodes = [];
    for (let n = walker.nextNode(); n; n = walker.nextNode()) if (!(n.parentElement && n.parentElement.closest('code, pre, a')) && n.nodeValue.includes('@')) nodes.push(n);
    for (const node of nodes) {
      const parts = [];
      let rest = node.nodeValue;
      for (;;) {
        const low = rest.toLowerCase();
        let best = null;
        for (const nm of list) { const i = low.indexOf(at(nm)); if (i >= 0 && (!best || i < best.i || (i === best.i && nm.length > best.len))) best = { i, len: nm.length }; }
        if (!best) break;
        if (best.i > 0) parts.push(rest.slice(0, best.i));
        parts.push(h('span', { class: 'mention', text: rest.slice(best.i, best.i + best.len + 1) }));
        rest = rest.slice(best.i + best.len + 1);
      }
      if (!parts.length) continue;
      if (rest) parts.push(rest);
      node.replaceWith(...parts);
    }
  }

  // ---------- group room ----------
  function buildRoom(roomId) {
    const v = { id: roomId, stepsOpen: null, locals: [], last: null, views: {}, pics: picStore() };
    v.destroy = () => v.pics.free();
    const title = h('div', { class: 'bar-title tap', role: 'button', tabindex: '0', 'aria-label': t('menu.profile') });
    const lines = h('div', { class: 'msgs' }, spinBox());
    longPressCopy(lines);
    const stepsHost = h('div', { class: 'steps-host' });
    const typing = h('div', { class: 'typing-names sub', hidden: true });
    const scroll = h('div', { class: 'scroll chat-scroll' }, lines, stepsHost, typing);
    const composer = buildComposer({
      placeholder: t('room.placeholder'), allowPhotos: false,
      onSend: async (text) => {
        // your line shows at once, like in a chat with one bot; the saved line replaces it
        const local = { id: 'local-' + now(), from: { kind: 'person' }, text, at: now(), local: true };
        v.locals.push(local);
        if (v.last) v.update(v.last);
        try {
          await api('POST', `/api/rooms/${enc(roomId)}/send`, { text });
          local.done = true;
          await refresh();
        } finally {
          v.locals = v.locals.filter((l) => l !== local);
          if (v.last) v.update(v.last);
        }
      }
    });
    const back = backBtn({ name: 'list' });
    const openRoomProfile = () => {
      const room = (v.last && v.last.room) || {};
      openInfo({ name: room.name || '', botIds: room.botIds, rows: [[t('info.bots'), (room.bots || []).join(', ')], [t('settings.pc'), pcNow()], [t('settings.connection'), t('conn.' + connState())]] });
    };
    title.addEventListener('click', openRoomProfile);
    title.addEventListener('keydown', (ev) => { if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); openRoomProfile(); } });
    // The round "jump to latest" arrow, as in a bot chat.
    const jump = h('button', { class: 'needs-pill', type: 'button', 'data-act': 'needs', 'data-kind': 'jump', hidden: true, text: t('chat.jump'), onclick: () => v.stick() });
    v.el = h('section', { class: 'screen chat room' }, topbar(back, title, h('div', { class: 'bar-actions' }, infoBtn(() => openChatMenu({
      profile: openRoomProfile,
      find: () => openFind(() => (v.last && v.last.lines) || [], () => v.el)
    })))), scroll, h('footer', { class: 'dock' }, jump, composer.form));
    shareInto(v, composer.ta);
    let first = true;
    let pinned = true;
    scroll.addEventListener('scroll', () => { pinned = scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 80; jump.hidden = pinned; });
    v.stick = () => { scroll.scrollTop = scroll.scrollHeight; pinned = true; jump.hidden = true; };
    v.onViewport = () => { if (pinned) scroll.scrollTop = scroll.scrollHeight; };
    v.update = (data) => {
      v.last = data;
      const room = data.room || {};
      title.replaceChildren(h('div', { class: 'pf-head' }, room.botIds && room.botIds.length ? pileEl(doc, room.botIds, 30) : null, h('h1', { text: room.name || '' })), h('div', { class: 'sub', text: (room.bots || []).join(', ') }));
      const near = scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 140;
      const ls = [...(data.lines || []), ...v.locals.filter((l) => !l.done)];
      const openCard = (l) => (data.cards || []).find((c) => c && c.card && c.card.id === l.card.id);
      const isNote = (l) => !!l.from && (l.from.kind === 'note' || (l.hop === 255 && !l.card)); // 255: a line of the app, not of a bot
      // Same lines as last time: keep the elements, so a code block the reader scrolled sideways stays put.
      const sig = getLang() + JSON.stringify(ls.map((l) => [l.id, l.text, l.local, l.file && l.file.id, l.at ? fmtTime(l.at, now()) : '', l.card && [l.card.view && l.card.view.answer, openCard(l) && openCard(l).card.id]]));
      if (sig === v.sig || (lines.contains(doc.activeElement) && doc.activeElement.value)) { /* the same lines, or an answer is being typed under "Other": keep the elements */ }
      else if (!ls.length) { v.sig = sig; lines.replaceChildren(h('div', { class: 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('room.empty') }))); }
      else {
        v.sig = sig;
        const keys = ls.map((l) => isNote(l) ? 'note' : (l.from && (l.from.kind + ':' + (l.from.id || l.from.name))) || '');
        const names = (data.room && data.room.bots) || [];
        const ats = ls.map((l) => Number(l.at) || 0);
        lines.replaceChildren(...ls.map((l, i) => {
          const person = l.from && l.from.kind === 'person';
          const pos = groupPos(keys, ats, i);
          const bubble = h('div', { class: 'bubble' });
          // A system line ("Scout's job was stopped.") is a quiet centred note, like in a bot chat: no name, no bubble.
          if (isNote(l)) {
            bubble.append(h('div', { class: 'txt', text: noteText(replyText(l.text || '')) }));
            return h('div', { class: 'msg note', 'data-id': l.id, 'data-from': 'note', 'data-pos': 'single' }, bubble);
          }
          if ((pos === 'single' || pos === 'first') && l.from && l.from.name) {
            const botSender = l.from.kind === 'bot' && l.from.id;
            const who = h('div', { class: botSender ? 'who who-bot' : 'who' }, botSender ? characterEl(doc, l.from.id, 18) : null, l.from.name);
            if (botSender) { const c = botColorIndex(l.from.id); who.style.setProperty('--who-d', `var(--bot-${c})`); who.style.setProperty('--who-t', `var(--bot-${c}-t)`); }
            bubble.append(who);
          }
          // Still open: the card says the question and has the buttons.
          const asks = l.card && openCard(l);
          if (asks) return h('div', { class: 'msg theirs', 'data-id': l.id, 'data-from': 'bot', 'data-pos': pos }, bubble.firstChild, buildCard(asks.bot, asks.card, () => refresh(), () => refresh(), `/api/rooms/${enc(roomId)}/send`));
          if (l.text && l.from && l.from.kind === 'bot') {
            const box = h('div', { class: 'txt md-txt' });
            mdInto(box, replyText(l.text));
            mentionsIn(box, names);
            bubble.append(box);
          } else if (l.text) { const box = h('div', { class: 'txt', text: person ? l.text : noteText(replyText(l.text)) }); mentionsIn(box, names); bubble.append(box); }
          if (l.file && l.file.kind === 'image' && l.file.id && l.from && l.from.id) bubble.append(h('div', { class: 'pics one' }, picEl(v.pics, { name: l.file.name || '', path: `/api/bots/${enc(l.from.id)}/artifact/${enc(l.file.id)}` })));
          else if (l.file) bubble.append(fileCard(l.from && l.from.id, { ...l.file, id: l.file.id }));
          // A bot's question about a phone notification, once it is answered.
          const view = l.card && l.card.view;
          if (view && view.answer) bubble.append(h('div', { class: 'sub', role: 'status', text: answeredLine(view.answer, (view.choices || []).map(String)) }));
          const meta = h('div', { class: 'meta' }, l.local ? h('span', { class: 'badge sending', text: t('chat.sending') }) : null, h('span', { class: 'when', text: fmtTime(l.at, now()) }));
          return h('div', { class: 'msg ' + (person ? 'mine' : 'theirs'), 'data-id': l.id, 'data-from': l.from && l.from.kind, 'data-pos': pos }, bubble, meta);
        }));
      }
      const runs = (data.work || []).filter((w) => w && w.run && visibleSteps(w.run.steps).length);
      stepsHost.replaceChildren(...runs.map((w) => stepsBlock(w.run.steps, w.run.endedMs == null, t('room.steps' + (visibleSteps(w.run.steps).length === 1 ? '_one' : ''), { bot: w.bot, n: visibleSteps(w.run.steps).length }), (v.views[w.bot] ||= { stepsOpen: null }))));
      const names = data.typing || [];
      typing.hidden = !names.length;
      typing.textContent = names.length ? t('room.typing', { names: names.join(', ') }) : '';
      if (first || near || pinned) { scroll.scrollTop = scroll.scrollHeight; pinned = true; }
      jump.hidden = pinned;
      first = false;
    };
    return v;
  }

  // ---------- spaces: channel chat ----------
  const PAGE = 50;
  function fmtSize(n) {
    const x = Number(n) || 0;
    if (x < 1024) return x + ' B';
    if (x < 1048576) return Math.round(x / 1024) + ' KB';
    return (x / 1048576).toFixed(1) + ' MB';
  }
  function buildChannel(sid, cid) {
    const v = { sid, cid, msgs: [], locals: [], hasMore: false, canWrite: null, loaded: false, readKey: null };
    let localSeq = 0;
    let loadingOlder = false;
    let pinned = true;
    const base = `/api/spaces/${enc(sid)}/channels/${enc(cid)}`;
    const known = () => {
      const sp = ((S.spaces && S.spaces.spaces) || []).find((x) => String(x.id) === String(sid));
      const ch = sp && (sp.channels || []).find((x) => String(x.id) === String(cid));
      return { sp, ch };
    };
    const title = h('div', { class: 'bar-title' });
    const msgs = h('div', { class: 'msgs' }, spinBox());
    longPressCopy(msgs);
    const earlier = h('button', { class: 'earlier', type: 'button', 'data-act': 'earlier', hidden: true, onclick: () => loadOlder(), text: t('spaces.earlier') });
    const scroll = h('div', { class: 'scroll chat-scroll' }, earlier, msgs);
    const retryLine = h('div', { class: 'retry-line', role: 'alert', hidden: true, text: t('spaces.retry_line') });
    const roNote = h('div', { class: 'readonly-note', role: 'status', text: t('spaces.readonly') });
    const composer = buildComposer({
      placeholder: t('spaces.placeholder'), allowPhotos: false,
      onSend: async (text) => {
        const local = { id: 'local-' + (++localSeq), mine: true, text, atMs: now(), state: 'pending', files: [], local: true };
        retryLine.hidden = true;
        v.locals.push(local);
        render('stick');
        try {
          const r = await api('POST', base + '/send', { text });
          local.state = 'sent';
          local.sid = r && r.id != null ? String(r.id) : null;
          render('stick');
          // The send worked; a failed refresh must not look like a failed send (the user would resend).
          try { await v.reload(); } catch { /* the next poll catches up */ }
          v.locals = v.locals.filter((l) => !l.sid);
          render('stick');
        } catch (e) {
          v.locals = v.locals.filter((l) => l !== local);
          render('none');
          if (isSpacesOff(e)) spacesGone();
          else if (e instanceof ApiError && e.status === 403 && e.code === 'read_only') { v.canWrite = false; paintDock(); }
          else if (!isAuth(e)) { retryLine.hidden = false; }
          if (e && typeof e === 'object') e.quiet = true;
          throw e;
        }
      }
    });
    composer.ta.addEventListener('input', () => { retryLine.hidden = true; });
    const dock = h('footer', { class: 'dock' });
    function paintDock() {
      if (v.canWrite === true) dock.replaceChildren(retryLine, composer.chips, composer.form);
      else if (v.canWrite === false) dock.replaceChildren(roNote);
      else dock.replaceChildren();
    }
    const head = topbar(backBtn({ name: 'space', id: sid }), title, h('div', { class: 'bar-actions' }, connEl()));
    const quiet = h('div', { class: 'quiet-line', role: 'status', hidden: true, text: t('spaces.offline') });
    head.append(quiet);
    const el = h('section', { class: 'screen chat channel' }, head, scroll, dock);

    function paintTitle() {
      const { sp, ch } = known();
      title.replaceChildren(
        ...[h('h1', { text: ch ? '# ' + ch.name : '' }),
        sp ? h('div', { class: 'sub', text: sp.name }) : null].filter(Boolean));
      quiet.hidden = !(S.spaces && S.spaces.online === false);
    }
    {
      const { ch } = known();
      if (ch && typeof ch.canWrite === 'boolean') v.canWrite = ch.canWrite;
      paintTitle();
      paintDock();
    }

    function maybeRead() {
      if (!v.loaded || !S.visible || !pinned) return;
      const key = v.msgs.length ? String(v.msgs[v.msgs.length - 1].id) : '-';
      if (v.readKey === key) return;
      v.readKey = key;
      api('POST', base + '/read').catch(() => {});
    }
    scroll.addEventListener('scroll', () => {
      pinned = scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 80;
      if (pinned) maybeRead();
      if (scroll.scrollTop < 60 && v.hasMore) loadOlder();
    });
    v.stick = () => { scroll.scrollTop = scroll.scrollHeight; pinned = true; maybeRead(); };
    v.onViewport = () => { if (pinned) scroll.scrollTop = scroll.scrollHeight; };
    v.onVisibility = (vis) => { if (vis) maybeRead(); };

    // A bot line is signed by its owner's key, so an older PC may still say mine:true for it. It is the bot talking: always theirs.
    const isMine = (m) => !!m.mine && !m.bot;
    function msgEl(m, pos) {
      const mine = isMine(m);
      const row = h('div', { class: 'msg ' + (mine ? 'mine' : 'theirs'), 'data-id': m.id, 'data-pos': pos, 'data-state': m.state || 'sent' });
      const bubble = h('div', { class: 'bubble' });
      if (!mine && (pos === 'single' || pos === 'first')) {
        bubble.append(h('div', { class: 'who' }, h('span', { class: 'who-name', text: m.authorName || '' }), m.bot ? h('span', { class: 'botmark', text: t('spaces.bot') }) : null, m.bot && m.ownerName ? h('span', { class: 'who-owner', text: m.ownedByMe ? t('spaces.bot_yours') : m.ownerName }) : null));
      }
      if (m.text) { const box = h('div', { class: 'txt md-txt' }); mdInto(box, m.text); bubble.append(box); }
      // The phone API has no download route for a Spaces file yet, so it is a card with the name and size (no button that would fail).
      for (const f of m.files || []) bubble.append(h('div', { class: 'filecard', 'data-file': 'space' }, h('div', { class: 'fc-name', text: f.name || '' }), f.size != null ? h('div', { class: 'fc-sub', text: fmtSize(f.size) }) : null));
      row.append(bubble);
      const meta = h('div', { class: 'meta' });
      if (m.state === 'pending') meta.append(h('span', { class: 'badge queued', text: t('spaces.pending') }));
      if (m.state === 'failed') meta.append(h('span', { class: 'badge failed', text: t('spaces.failed') }));
      if (m.atMs) meta.append(h('span', { class: 'when', text: fmtTime(m.atMs, now()) }));
      row.append(meta);
      return row;
    }
    function render(mode) {
      const ids = new Set(v.msgs.map((m) => String(m.id)));
      const all = [...v.msgs, ...v.locals.filter((l) => !(l.sid && ids.has(l.sid)))];
      const near = scroll.scrollHeight - scroll.scrollTop - scroll.clientHeight < 140;
      if (!all.length) {
        msgs.replaceChildren(...(v.loaded ? [h('div', { class: 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('spaces.channel_empty') }))] : [spinBox()]));
      } else {
        const keys = all.map((m) => (isMine(m) ? 'you' : 'a:' + (m.bot ? 'b:' : '') + (m.authorName || '')));
        const ats = all.map((m) => Number(m.atMs) || 0);
        msgs.replaceChildren(...all.map((m, i) => msgEl(m, groupPos(keys, ats, i))));
      }
      earlier.hidden = !v.hasMore;
      earlier.textContent = loadingOlder ? t('common.loading') : t('spaces.earlier');
      if (mode === 'stick' || (mode !== 'none' && (near || pinned))) { scroll.scrollTop = scroll.scrollHeight; pinned = true; }
      maybeRead();
    }

    async function loadOlder() {
      if (loadingOlder || !v.hasMore || !v.msgs.length) return;
      loadingOlder = true;
      earlier.textContent = t('common.loading');
      const oldH = scroll.scrollHeight;
      const oldTop = scroll.scrollTop;
      try {
        const d = await api('GET', `${base}/messages?before=${enc(v.msgs[0].id)}&limit=${PAGE}`);
        const have = new Set(v.msgs.map((m) => String(m.id)));
        const older = ((d && d.messages) || []).filter((m) => !have.has(String(m.id)));
        v.msgs = [...older, ...v.msgs];
        v.hasMore = !!(d && d.hasMore);
        loadingOlder = false;
        render('none');
        scroll.scrollTop = oldTop + (scroll.scrollHeight - oldH);
      } catch (e) {
        loadingOlder = false;
        render('none');
        if (isSpacesOff(e)) spacesGone();
        else if (!isAuth(e)) toast(errMsg(e, 'err.generic'));
      }
    }

    v.reload = async () => {
      const [d, sp] = await Promise.all([
        api('GET', `${base}/messages?limit=${PAGE}`),
        api('GET', '/api/spaces').catch((e) => { if (isSpacesOff(e)) throw e; return null; })
      ]);
      if (sp) S.spaces = sp;
      const fresh = (d && d.messages) || [];
      const first = fresh.length ? String(fresh[0].id) : null;
      const at = first == null ? -1 : v.msgs.findIndex((m) => String(m.id) === first);
      if (at >= 0) v.msgs = [...v.msgs.slice(0, at), ...fresh];
      else { v.msgs = fresh; v.hasMore = !!(d && d.hasMore); }
      if (at === 0 || !v.loaded) v.hasMore = !!(d && d.hasMore);
      const wasLoaded = v.loaded;
      v.loaded = true;
      const ch = known().ch;
      v.canWrite = d && typeof d.canWrite === 'boolean' ? d.canWrite : (ch && typeof ch.canWrite === 'boolean' ? ch.canWrite : v.canWrite);
      paintTitle();
      paintDock();
      render(wasLoaded ? 'auto' : 'stick');
    };
    v.el = el;
    return v;
  }

  // ---------- settings ----------
  async function pushReg() {
    if (win.isSecureContext === false) return null;
    const sw = nav.serviceWorker;
    const N = deps.Notification || win.Notification;
    if (!sw || !N) return null;
    try {
      // sw.ready never settles when sw.js failed to register: give up after 4 s so the switch does not stay dead
      const reg = await Promise.race([sw.ready, new Promise((r) => setT(() => r(null), 4000))]);
      return reg && reg.pushManager ? { reg, N } : null;
    } catch { return null; }
  }
  // Inside the Potato Android app the app itself shows the notifications (window.PotatoAndroid; it only exists on the saved PC's page).
  const androidBridge = () => { const b = deps.android || win.PotatoAndroid; return b && typeof b.state === 'function' && typeof b.enable === 'function' ? b : null; };
  const androidState = (b) => { try { return JSON.parse(b.state()) || {}; } catch { return {}; } };
  // Ask for the permission; the app answers through window.potatoNotifyPerm ('granted' | 'denied').
  const androidAsk = (b) => new Promise((resolve) => {
    win.potatoNotifyPerm = (v) => { win.potatoNotifyPerm = null; resolve(v); };
    try { b.requestPermission(); } catch { win.potatoNotifyPerm = null; resolve('denied'); }
  });
  // In the Android app, a reply for a chat other than the open one shows as a notification while the app is in front
  // (the background look on the PC's inbox is paused then). Needs the notifications switch on; the open chat never notifies,
  // nor a bot whose "Notify me" is not "When it replies" (`quiet`). Hidden, the app's own inbox look owns it: the count is
  // taken fresh on return, so what came while away is not shown twice.
  function notifyOtherChats(bots) {
    if (doc.visibilityState === 'hidden') return;
    const nb = androidBridge();
    const seen = S.unreadSeen || (S.unreadSeen = new Map());
    const first = seen.size === 0 && !S.unreadPrimed;
    S.unreadPrimed = true;
    for (const b of bots || []) {
      if (!b || b.id == null) continue;
      const id = String(b.id), n = b.unread || 0, was = seen.get(id) || 0;
      seen.set(id, n);
      if (first || n <= was || b.quiet || !nb || !androidState(nb).enabled) continue;
      if (S.route && S.route.name === 'bot' && String(S.route.id) === id) continue;
      try { nb.show(b.name || '', plainLine(b.lastLine), id, ''); } catch { /* ignore */ }
    }
  }
  // Why there is no notifications switch: the one honest reason, in words that say what to do.
  function notifWhyNot() {
    if (win.isSecureContext === false) return 'settings.notif_insecure';
    const ios = /iPhone|iPad|iPod/.test(nav.userAgent || '') || (nav.platform === 'MacIntel' && nav.maxTouchPoints > 1);
    const installed = nav.standalone === true || !!(win.matchMedia && win.matchMedia('(display-mode: standalone)').matches);
    return ios && !installed ? 'settings.notif_ios_install' : 'settings.notif_unsupported';
  }
  // Settings: Appearance, System / Light / Dark. Kept on this phone only (localStorage).
  function appearanceRow() {
    const seg = h('div', { class: 'seg', role: 'radiogroup', 'aria-label': t('settings.appearance') });
    const paint = () => { for (const b of seg.children) b.setAttribute('aria-checked', b.getAttribute('data-scheme') === S.scheme ? 'true' : 'false'); };
    for (const id of ['system', 'light', 'dark']) {
      seg.append(h('button', { class: 'seg-btn', type: 'button', role: 'radio', 'data-scheme': id, 'aria-checked': 'false', text: t('appearance.' + id),
        onclick: () => { S.scheme = id; saveScheme(storage, id); paintTheme(); paint(); } }));
    }
    paint();
    return h('div', { class: 'group appearance-row' }, h('div', { class: 'kv' }, h('h3', { text: t('settings.appearance') }), seg));
  }
  // Settings: the theme picker. "Same as PC" is the default; a pick is kept on this phone only (localStorage).
  const LIGHT_DOTS = ['#f5f5f5', '#d9d9d9', '#0d0d0d'];
  function themePicker() {
    const list = h('div', { class: 'theme-list', role: 'radiogroup', 'aria-label': t('settings.theme') });
    const options = [[SAME_AS_PC, t('theme.same') + ' (' + t('theme.' + resolveTheme(SAME_AS_PC, S.pcTheme)) + ')', []], ...[...PHONE_THEMES, ...THEMES].map((th) => [th.id, t('theme.' + th.id), th.id === 'light' ? LIGHT_DOTS : th.dots.slice(0, 5)])];
    const paint = () => { for (const el of list.children) el.setAttribute('aria-checked', el.getAttribute('data-pick') === S.themeChoice ? 'true' : 'false'); };
    for (const [id, label, dots] of options) {
      list.append(h('button', { class: 'theme-opt', type: 'button', role: 'radio', 'data-pick': id, 'aria-checked': 'false', onclick: () => {
        S.themeChoice = id; saveChoice(storage, id === SAME_AS_PC ? null : id); paintTheme(); paint();
      } }, h('span', { class: 'theme-name', text: label }),
      h('span', { class: 'theme-dots', 'aria-hidden': 'true' }, ...dots.map((c) => { const i = h('i'); i.style.background = c; return i; })),
      h('span', { class: 'theme-chk', 'aria-hidden': 'true' })));
    }
    paint();
    return h('div', { class: 'group theme-group' }, h('h3', { text: t('settings.theme') }), list, h('p', { class: 'sub', text: t('settings.theme_hint') }));
  }
  // The bot's voice (persona pack) and mood. Reading needs `watch`; changing needs `control`, and the PC checks both.
  const canControl = () => !!S.me && Array.isArray(S.me.caps) && S.me.caps.includes('control');
  const personaName = (p) => { const k = 'persona.name.' + p.id; const v = t(k); return v === k ? p.name : v; };
  const personaLine = (p) => { const k = 'persona.line.' + p.id; const v = t(k); return v === k ? p.line : v; };
  const moodWord = (m) => { const k = 'persona.mood.' + m; const v = t(k); return v === k ? m : v; };
  function personaRow(botId) {
    const val = h('strong', { class: 'persona-now', text: '...' });
    // The row never goes away: if the PC does not answer (or says "too many tries") it keeps its name and the picker says why.
    const row = h('button', { class: 'list-row', type: 'button', 'data-act': 'persona', onclick: () => openPersona(botId, (name) => { val.textContent = name; }) },
      h('span', { text: t('persona.row') }), val, h('span', { class: 'chev-r', 'aria-hidden': 'true' }));
    const load = (again) => api('GET', `/api/bots/${enc(botId)}/persona`).then((d) => {
      const cur = (d.packs || []).find((p) => p.id === d.current);
      val.textContent = cur ? personaName(cur) : String(d.current || '');
    }).catch((e) => { if (again && !isAuth(e)) setT(() => load(false), Math.max(1500, (S.rateUntil || 0) - now())); else val.textContent = ''; });
    load(true);
    return h('div', { class: 'group' }, row);
  }
  function openPersona(botId, onPicked) {
    openSheet((sheet, close) => {
      const list = h('div', { class: 'group persona-list', role: 'radiogroup', 'aria-label': t('persona.row') });
      const moodLine = h('p', { class: 'sub persona-mood' });
      const reset = h('button', { class: 'btn', type: 'button', 'data-act': 'mood-reset', text: t('persona.reset') });
      const note = h('p', { class: 'sub', role: 'status' });
      let data = null;
      const paint = () => {
        const mood = data.mood && data.mood.mood;
        moodLine.textContent = mood ? t('persona.mood', { mood: moodWord(mood) }) : '';
        moodLine.hidden = !mood;
        reset.hidden = !mood || !canControl();
        list.replaceChildren(...data.packs.map((p) => h('button', { class: 'list-row persona-opt', type: 'button', role: 'radio', 'data-pack': p.id, 'aria-checked': p.id === data.current ? 'true' : 'false', disabled: !canControl() && p.id !== data.current,
          onclick: async () => {
            if (p.id === data.current) return;
            try {
              const r = await api('POST', `/api/bots/${enc(botId)}/persona`, { pack: p.id });
              data = { ...data, current: r.current, mood: r.mood };
              onPicked(personaName(p));
              paint();
            } catch (e) { if (!isAuth(e)) note.textContent = errMsg(e, 'persona.failed'); }
          } },
          h('span', { class: 'persona-text' }, h('strong', { text: personaName(p) + (p.plain ? '' : '') }), h('span', { class: 'sub', text: personaLine(p) + (p.moods && p.moods.length ? ' ' + t('persona.moods', { list: p.moods.map(moodWord).join(', ') }) : '') })),
          h('span', { class: 'theme-chk', 'aria-hidden': 'true' }))));
      };
      reset.addEventListener('click', async () => {
        reset.disabled = true;
        try { const r = await api('POST', `/api/bots/${enc(botId)}/mood/reset`, {}); data = { ...data, mood: r.mood }; paint(); note.textContent = t('persona.reset_done'); }
        catch (e) { if (!isAuth(e)) note.textContent = errMsg(e, 'persona.failed'); }
        finally { reset.disabled = false; }
      });
      sheet.append(h('h2', { text: t('persona.row') }), list, moodLine, reset, note,
        h('div', { class: 'sheet-actions' }, h('button', { class: 'btn', type: 'button', onclick: close, text: t('common.close') })));
      api('GET', `/api/bots/${enc(botId)}/persona`).then((d) => { data = d; paint(); }).catch((e) => { if (!isAuth(e)) note.textContent = errMsg(e, 'persona.load_failed'); });
    });
  }
  function openModel(botId, first, onChanged) {
    openSheet((sheet, close) => {
      let data = first;
      const body = h('div', { class: 'group persona-list', role: 'radiogroup', 'aria-label': t('model.title') });
      const adv = h('details', { class: 'model-adv' }, h('summary', { text: t('model.advanced') }));
      const note = h('p', { class: 'sub', role: 'status' });
      const save = async (model) => {
        try {
          data = await api('POST', `/api/bots/${enc(botId)}/model`, { model });
          onChanged(data);
          note.textContent = t('model.saved');
          paint();
        } catch (e) { if (!isAuth(e)) note.textContent = errMsg(e, 'model.failed'); }
      };
      const row = (label, value, sel, attr) => h('button', { class: 'list-row persona-opt theme-opt', type: 'button', role: 'radio', ...attr, 'aria-checked': sel ? 'true' : 'false', disabled: !value || (!canControl() && !sel),
        onclick: () => { if (value && !sel) save(value); } }, h('span', { class: 'persona-text' }, h('strong', { text: label })), h('span', { class: 'theme-chk', 'aria-hidden': 'true' }));
      const paint = () => {
        const shown = data.saved || data.current;
        body.replaceChildren(...['small', 'medium', 'large'].map((s) => {
          const c = data.sizes && data.sizes[s];
          return row(t('model.' + s), c && c.value, data.size === s, { 'data-size': s });
        }));
        adv.replaceChildren(h('summary', { text: t('model.advanced') }), h('p', { class: 'sub', text: t('model.advanced_hint') }),
          ...(data.models || []).map((m) => row(m.name, m.value, m.value === shown, { 'data-model': m.value })));
        if (data.notice) note.textContent = data.notice;
      };
      paint();
      sheet.append(h('h2', { text: t('model.title') }), body, adv, note, h('div', { class: 'sheet-actions' }, h('button', { class: 'btn', type: 'button', onclick: close, text: t('common.close') })));
    });
  }
  const pcNow = () => (S.me && S.me.pcName) || S.pcName || t('pc.unknown');
  // Info sheet for a bot or room: who it is, which PC it runs on, whether this phone is connected, and the way to Settings.
  function openInfo({ name, rows, computerId, botId, botIds }) {
    openSheet((sheet, close) => {
      sheet.append(
        h('div', { class: 'info-head profile-head' },
          h('span', { class: 'profile-art', 'aria-hidden': 'true' }, botIds && botIds.length ? pileEl(doc, botIds, 104) : botId ? characterEl(doc, botId, 104) : h('span', { class: 'avatar-ch', text: initial(name) })),
          h('h2', { text: name })),
        h('div', { class: 'group' }, ...rows.filter((r) => r[1]).map(([k, v]) => h('div', { class: 'kv' }, h('span', { text: k }), h('strong', { text: v })))),
        ...(botId ? [personaRow(botId)] : []),
        ...(computerId ? [h('div', { class: 'group' }, h('button', { class: 'list-row', type: 'button', 'data-act': 'info-computer', onclick: () => { close(); go({ name: 'computer', id: computerId }); } },
          h('span', { text: t('chat.computer') }), h('span', { class: 'chev-r', 'aria-hidden': 'true' })))] : []),
        h('div', { class: 'sheet-actions col' },
          h('button', { class: 'btn', type: 'button', 'data-act': 'info-settings', onclick: () => { close(); openSettings(); }, text: t('list.settings') }),
          h('button', { class: 'btn', type: 'button', onclick: close, text: t('common.close') })));
    });
  }
  // The round "..." button of a chat header. It opens the menu: View profile and Find in chat. (Rename, Library and Delete need
  // routes the phone API does not have, so they are not offered.)
  const infoBtn = (open) => h('button', { class: 'round-btn', type: 'button', 'aria-label': t('chat.more'), 'data-act': 'info', onclick: open },
    h('span', { class: 'dots-ico', 'aria-hidden': 'true' }, h('i'), h('i'), h('i')));
  function openChatMenu({ profile, find, wake }) {
    openSheet((sheet, close) => {
      const row = (act, label, fn) => h('button', { class: 'list-row', type: 'button', 'data-act': act, onclick: () => { close(); fn(); } }, h('span', { text: label }), h('span', { class: 'chev-r', 'aria-hidden': 'true' }));
      sheet.append(h('div', { class: 'group menu-list' }, row('menu-profile', t('menu.profile'), profile), row('menu-find', t('menu.find'), find), wake ? row('menu-wake', t('menu.wake'), wake) : null),
        h('div', { class: 'sheet-actions' }, h('button', { class: 'btn', type: 'button', onclick: close, text: t('common.close') })));
    });
  }
  // Find in chat: type a word, tap a match, and the chat scrolls to that message.
  function openFind(getList, getEl) {
    openSheet((sheet, close) => {
      const results = h('div', { class: 'group find-results', hidden: true });
      const input = h('input', { class: 'find-input', type: 'search', placeholder: t('find.placeholder'), 'aria-label': t('find.placeholder'), autocomplete: 'off',
        oninput: () => {
          const q = input.value.trim().toLowerCase();
          const all = q ? getList().filter((m) => m && m.text && String(m.text).toLowerCase().includes(q)) : [];
          const hits = all.slice(-30).reverse();
          results.hidden = !q;
          results.replaceChildren(...(hits.length ? [h('p', { class: 'sub find-count', role: 'status', text: t(all.length === 1 ? 'find.count_one' : 'find.count', { n: all.length }) })] : []), ...(hits.length ? hits.map((m) => h('button', { class: 'list-row find-hit', type: 'button', 'data-id': m.id, onclick: () => {
            close();
            const row = [...getEl().querySelectorAll('.msg')].find((el) => el.getAttribute('data-id') === String(m.id));
            if (row) { if (row.scrollIntoView) row.scrollIntoView({ block: 'center' }); row.classList.add('flash'); setT(() => row.classList.remove('flash'), 1400); }
          } }, h('span', { class: 'find-text' }, h('strong', { text: (m.from && m.from.name) || '' }), ' ' + String(m.text).slice(0, 120)))) : [h('p', { class: 'sub', text: t('find.none') })]));
        } });
      sheet.append(h('h2', { text: t('menu.find') }), input, results, h('div', { class: 'sheet-actions' }, h('button', { class: 'btn', type: 'button', onclick: close, text: t('common.close') })));
      setT(() => { try { input.focus(); } catch { /* ignore */ } }, 50);
    });
  }
  function openSettings() {
    openSheet((sheet, close) => {
      const me = S.me || {};
      const toggle = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': 'false', 'aria-label': t('settings.notifications'), 'data-act': 'notif', disabled: true },
        h('span', { class: 'knob' }));
      const nb = androidBridge();
      const hintKey = nb ? 'settings.notif_native_hint' : 'settings.notif_hint';
      const note = h('p', { class: 'sub', text: t(hintKey) });
      const hideSwitch = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': 'false', 'aria-label': t('settings.hide_text'), 'data-act': 'hide-details' },
        h('span', { class: 'knob' }));
      const hideRow = h('div', { class: 'group-row' },
        h('div', { class: 'kv' }, h('span', { text: t('settings.hide_text') }), hideSwitch),
        h('p', { class: 'sub', text: t('settings.hide_text_hint') }));
      hideRow.hidden = true;
      sheet.append(
        h('h2', { text: t('settings.title') }),
        h('div', { class: 'group profile-row' },
          h('span', { class: 'profile-dot', 'aria-hidden': 'true' }, h('span', { class: 'person-ico' })),
          h('span', { class: 'profile-text' }, h('strong', { class: 'v-name', text: me.name || deviceName() }),
            h('span', { class: 'sub' }, h('span', { text: t('settings.pc_label') }), h('span', { class: 'v-pc', text: me.pcName || S.pcName || '' })))),
        h('div', { class: 'group' },
          h('div', { class: 'kv' }, h('span', { text: t('settings.connection') }), h('strong', { class: 'v-conn', text: t('conn.' + connState()) })),
          // Pause all lives here now: the loudest button on the home bar was a rare, big action.
          S.botsKnown ? h('button', { class: 'list-row', type: 'button', 'data-act': S.paused ? 'resume' : 'pause', onclick: () => { close(); if (S.paused) onResume(); else onPause(); } },
            h('span', { text: t(S.paused ? 'list.resume_row' : 'list.pause') }), h('span', { class: 'chev-r', 'aria-hidden': 'true' })) : null),
        h('div', { class: 'group' },
          h('div', { class: 'kv' }, h('h3', { text: t('settings.notifications') }), toggle),
          note, hideRow),
        // One group: Appearance (System / Light / Dark) and the Colour list under it, so "Light" and "Default" each mean one thing.
        h('div', { class: 'group look-group' }, appearanceRow(), themePicker()),
        h('div', { class: 'group lang-row' },
          h('div', { class: 'kv' }, h('span', { text: t('settings.language_row') }), h('strong', { text: t('lang.name') })),
          h('p', { class: 'sub', text: t('settings.language') })),
        h('div', { class: 'sheet-actions col' },
          h('button', { class: 'btn danger-text', type: 'button', 'data-act': 'forget', onclick: signOut, text: t('settings.forget') }),
          h('button', { class: 'btn', type: 'button', onclick: close, text: t('common.close') })),
        h('p', { class: 'sub version', text: t('settings.version', { v: me.version ? 'v' + me.version : '' }).trim() }));

      (async () => {
        const p = nb ? null : await pushReg();
        if (!nb && !p) { note.textContent = t(notifWhyNot()); return; }
        const st = nb ? androidState(nb) : null;
        let sub = null;
        if (!nb) { try { sub = await p.reg.pushManager.getSubscription(); } catch { /* ignore */ } }
        // The PC's own list is the truth: a browser subscription the PC no longer has (it was reset) reads as off.
        let prefs = null;
        try { prefs = await api('GET', '/api/push/prefs'); } catch (e) { if (isAuth(e)) return; }
        const paint = (on) => {
          toggle.setAttribute('aria-checked', on ? 'true' : 'false');
          hideRow.hidden = !(on && prefs);
          note.textContent = t(hintKey);
        };
        hideSwitch.setAttribute('aria-checked', prefs && prefs.hideDetails ? 'true' : 'false');
        const isOn = nb ? !!st.enabled && !(prefs && !prefs.subscribed) : !!sub && !(prefs && !prefs.subscribed);
        paint(isOn);
        if (nb ? st.permission === 'denied' && !isOn : p.N.permission === 'denied' && !sub) note.textContent = t('settings.notif_denied');
        toggle.disabled = false;
        hideSwitch.addEventListener('click', async () => {
          const next = hideSwitch.getAttribute('aria-checked') !== 'true';
          hideSwitch.disabled = true;
          try {
            await api('POST', '/api/push/prefs', { hideDetails: next });
            hideSwitch.setAttribute('aria-checked', next ? 'true' : 'false');
          } catch (e) {
            if (!isAuth(e)) note.textContent = errMsg(e, 'settings.notif_failed');
          } finally { hideSwitch.disabled = false; }
        });
        toggle.addEventListener('click', async () => {
          const on = toggle.getAttribute('aria-checked') === 'true';
          toggle.disabled = true;
          let made = null;
          try {
            if (nb) {
              if (on) {
                nb.disable();
                await api('POST', '/api/push/native', { enabled: false });
                paint(false);
              } else {
                const perm = await androidAsk(nb);
                if (perm !== 'granted') { note.textContent = t('settings.notif_denied'); return; }
                await api('POST', '/api/push/native', { enabled: true });
                if (!nb.enable(S.store.token)) throw new Error('bridge');
                prefs = await api('GET', '/api/push/prefs').catch(() => prefs);
                hideSwitch.setAttribute('aria-checked', prefs && prefs.hideDetails ? 'true' : 'false');
                paint(true);
                // One notification now, so the person sees it works (and where it lands).
                try { nb.show(t('settings.notif_on_title'), t('settings.notif_on_body'), '', ''); } catch { /* ignore */ }
              }
            } else if (on) {
              const cur = await p.reg.pushManager.getSubscription();
              await api('DELETE', '/api/push/subscribe');
              if (cur) await cur.unsubscribe();
              paint(false);
            } else {
              const perm = await p.N.requestPermission();
              if (perm !== 'granted') { note.textContent = t('settings.notif_denied'); return; }
              const { publicKey } = await api('GET', '/api/push/key');
              // An old subscription made with another PC key cannot be reused: start clean.
              const old = await p.reg.pushManager.getSubscription();
              if (old) await old.unsubscribe();
              made = await p.reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: b64ToBytes(publicKey) });
              const j = typeof made.toJSON === 'function' ? made.toJSON() : made;
              await api('POST', '/api/push/subscribe', { endpoint: j.endpoint, keys: { p256dh: j.keys.p256dh, auth: j.keys.auth } });
              made = null;
              prefs = await api('GET', '/api/push/prefs').catch(() => prefs);
              hideSwitch.setAttribute('aria-checked', prefs && prefs.hideDetails ? 'true' : 'false');
              paint(true);
            }
          } catch (e) {
            // The PC refused: do not keep a phone-side subscription it does not know about.
            if (made) { try { await made.unsubscribe(); } catch { /* ignore */ } }
            if (!isAuth(e)) note.textContent = errMsg(e, 'settings.notif_failed');
          } finally { toggle.disabled = false; }
        });
      })();
    });
  }

  // ---------- global events ----------
  const listeners = [];
  function on(target, type, fn) {
    if (!target || !target.addEventListener) return;
    target.addEventListener(type, fn);
    listeners.push(() => target.removeEventListener(type, fn));
  }
  if (vv) { on(vv, 'resize', onViewportEvent); on(vv, 'scroll', onViewportEvent); }
  on(win, 'resize', onViewportEvent);
  applyViewport();
  on(win, 'online', () => { paintConn(); onNetworkChange(); });
  on(win, 'offline', () => { paintConn(); onNetworkChange(); });
  on(nav.connection, 'change', onNetworkChange);
  on(win, 'popstate', () => {
    if (S.destroyed) return;
    if (S.lightbox) S.lightbox();
    for (const close of [...openSheets].reverse()) close(); // a sheet must not outlive the screen under it
    const st = win.history && win.history.state;
    S.depth = (st && st.d) || 0;
    if (!S.store || S.screen === 'unreachable') return;
    const r = parseRoute(win.location.hash);
    if (sameRoute(r, S.route)) return;
    go(r, { push: false });
  });
  // Swipe right from the left edge = Back, like the other phone apps. Not on the computer screen, where touches drive the PC.
  let edge = null;
  on(doc, 'touchstart', (e) => { const p = e.touches && e.touches[0]; edge = p && e.touches.length === 1 && p.clientX < 24 ? { x: p.clientX, y: p.clientY } : null; });
  on(doc, 'touchend', (e) => {
    const p = edge && e.changedTouches && e.changedTouches[0];
    const from = edge; edge = null;
    if (!p || !['bot', 'room', 'channel', 'space'].includes(S.screen) || openSheets.length) return;
    if (win.getSelection && String(win.getSelection())) return; // a drag that selected text is not a Back swipe
    if (p.clientX - from.x > 80 && Math.abs(p.clientY - from.y) < 60) { const up = host.querySelector('[data-act="back"]'); if (up) up.click(); }
  });
  // The Android share sheet hands text over (never sent by itself): an open chat gets it in its message box, else pick a chat from the list.
  function shareInto(v, ta) {
    v.takeShare = () => { if (!S.share) return false; ta.value = S.share; S.share = ''; const grow = () => ta.dispatchEvent(new Event('input')); grow(); setT(grow, 60); return true; }; // again once it is on screen: the box can only measure its height then
    v.takeShare();
  }
  on(nav.serviceWorker, 'message', (ev) => {
    const d = ev && ev.data;
    if (!d || d.type !== 'potato-open' || typeof d.hash !== 'string' || !S.store || S.screen === 'unreachable') return;
    const r = parseRoute(d.hash);
    if (!sameRoute(r, S.route)) go(r);
  });
  // The Android app opens the chat a tapped notification came from (same as a tap on a web push).
  win.potatoOpen = (hash) => {
    if (typeof hash !== 'string' || !/^#\/(bot|room)\/[^/?]+$/.test(hash) || !S.store || S.screen === 'unreachable') return;
    const r = parseRoute(hash);
    if (!sameRoute(r, S.route)) go(r);
  };
  win.potatoShare = (text) => {
    S.share = String(text == null ? '' : text).slice(0, 8000);
    if (!S.share.trim()) { S.share = ''; return; }
    if (S.view && S.view.takeShare && S.view.takeShare()) return;
    if (S.screen === 'list') refresh(); else if (['bot', 'room', 'computer', 'channel', 'space', 'spaces'].includes(S.screen)) go({ name: 'list' });
  };
  // The Android app calls this for its Back button: close the open sheet, else go up one screen. false = nothing left, leave the app.
  function hardwareBack() {
    const close = openSheets[openSheets.length - 1];
    if (close) { close(); return true; }
    const up = host.querySelector('[data-act="back"]');
    if (up) { up.click(); return true; }
    if (S.screen === 'spaces') { backTo({ name: 'list' }); return true; }
    return false;
  }
  win.potatoBack = hardwareBack;
  on(win, 'pagehide', () => { if (S.view && S.view.onPageHide) S.view.onPageHide(); });
  on(win, 'pageshow', (ev) => { if (ev && ev.persisted && S.view && S.view.onVisibility) S.view.onVisibility(true); });
  on(doc, 'visibilitychange', () => {
    const vis = doc.visibilityState !== 'hidden';
    S.visible = vis;
    if (S.view && S.view.onVisibility) S.view.onVisibility(vis);
    if (!S.store) return;
    postPresence(vis);
    if (!vis) {
      S.hiddenAt = now();
      S.unreadSeen = null; S.unreadPrimed = false;
      stopLoop(); stopPresence();
      return;
    }
    const away = S.hiddenAt ? now() - S.hiddenAt : 0;
    S.hiddenAt = 0;
    (async () => {
      if (away > 30000 || S.screen === 'unreachable') {
        const ok = await connect();
        if (!ok) return lostPc();
        if (S.screen === 'unreachable') return afterConnect();
      }
      await refresh();
      startLoop();
      startPresence();
    })();
  });

  // A pairing link opened while this page is already up (a pasted link, the Android app) pairs now instead of doing nothing.
  on(win, 'hashchange', () => {
    const frag = parsePairFragment(win.location.hash);
    if (!frag) return;
    S.pending = frag;
    clearFragment();
    runPair();
  });
  if (nav.serviceWorker && typeof nav.serviceWorker.register === 'function') {
    try { Promise.resolve(nav.serviceWorker.register('sw.js')).catch(() => {}); } catch { /* ignore */ }
    // A new service worker means new files: reload once so the page never runs old app.js against a new style.css or i18n.js.
    if (nav.serviceWorker.controller) {
      let reloaded = false;
      on(nav.serviceWorker, 'controllerchange', () => { if (!reloaded) { reloaded = true; win.location.reload(); } });
    }
  }

  // life-phone: the screens for Life notebooks and "Wake me when" (life.js)
  const wakeCards = createWakeCards({ h, t, api, toast, isAuth, errMsg });
  const life = createLife({
    h, t, api, now, toast, S, win, go, backBtn, topbar, connEl, spinBox, openSheet, isAuth, errMsg, wakeCards,
    isOffline: (e) => e instanceof NetError, bridge: app, askNotify: androidAsk, setT, clearT
  });

  const today = createToday({ h, t, api, go, S, face: (id) => characterEl(doc, id, 36) });
  const workflows = createWorkflows({ h, t, api, toast, S, go, backBtn, topbar, connEl, spinBox, isAuth, errMsg });

  boot();

  return {
    destroy() {
      S.destroyed = true;
      stopLoop(); stopPresence();
      if (S.view && typeof S.view.destroy === 'function') { try { S.view.destroy(); } catch { /* ignore */ } }
      listeners.forEach((f) => f());
      if (win.potatoBack === hardwareBack) delete win.potatoBack;
      delete win.potatoShare;
    }
  };
}

if (!globalThis.__POTATO_PHONE_NO_AUTOMOUNT && typeof document !== 'undefined') {
  const rootEl = document.getElementById('app');
  if (rootEl) {
    mountPhoneApp(rootEl, {
      fetch: (...a) => globalThis.fetch(...a),
      storage: globalThis.localStorage,
      location: globalThis.location,
      navigator: globalThis.navigator,
      now: () => Date.now(),
      setTimeout: (f, ms) => globalThis.setTimeout(f, ms),
      crypto: globalThis.crypto
    });
  }
}
