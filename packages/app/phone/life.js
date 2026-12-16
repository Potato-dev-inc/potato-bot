// Phone screens for Life notebooks and "Wake me when". Plain DOM, text only through textContent (never markup).
// The page (app.js) hands in its own helpers; nothing here talks to the network except through env.api.

// What each editable section asks for: [field, kind, required].
const FIELDS = {
  todos: [['text', 'text', true], ['due', 'date']],
  people: [['name', 'text', true], ['note', 'text'], ['waitingFor', 'text']],
  dates: [['date', 'date', true], ['text', 'text', true]],
  notes: [['text', 'long', true]],
  rules: [['text', 'long', true]]
};
const enc = encodeURIComponent;

/** Android's bridge hands back JSON text; a test may hand back the object. */
function readJson(v) {
  if (typeof v === 'string') { try { return JSON.parse(v); } catch { return null; } }
  return v && typeof v === 'object' ? v : null;
}

export function createLife(env) {
  const { h, t, api, now, toast, S, win, go, backBtn, topbar, connEl, spinBox, openSheet, isAuth, isOffline, errMsg, wakeCards } = env;
  const can = (cap) => !!(S.me && Array.isArray(S.me.caps) && S.me.caps.includes(cap));

  // ---------- the Android app (bridge) ----------
  // notifAccess() -> {supported, granted, connected}; notifApps() -> [{package, label}]; openNotifAccess(); setNotifPackages(json).
  function bridge() { return env.bridge(); }
  /** 'browser' (no app) | 'old' (app without the bridge) | 'unsupported' | 'need_access' | 'need_alerts' | 'ok' */
  function notifState() {
    const b = bridge();
    if (!b) return 'browser';
    if (typeof b.notifAccess !== 'function' || typeof b.notifApps !== 'function') return 'old';
    let a = null;
    try { a = readJson(b.notifAccess()); } catch { /* treated as unsupported */ }
    if (!a || !a.supported) return 'unsupported';
    if (!a.granted) return 'need_access';
    return a.signedIn === false ? 'need_alerts' : 'ok'; // the app reads nothing until its alerts are on (that is its sign-in)
  }
  /** The one button that fixes the state, or null. */
  function fixBtn(st, cls, done) {
    if (st === 'need_access') return h('button', { class: cls, type: 'button', 'data-act': 'open-access', text: t('wake.open_settings'), onclick: () => { try { bridge().openNotifAccess(); } catch { toast(t('wake.note.old')); } } });
    if (st !== 'need_alerts') return null;
    const btn = h('button', { class: cls, type: 'button', 'data-act': 'turn-on-alerts', text: t('wake.turn_on_alerts') });
    btn.addEventListener('click', async () => {
      btn.disabled = true;
      try {
        if (await env.askNotify(bridge()) !== 'granted') { toast(t('settings.notif_denied')); return; }
        await api('POST', '/api/push/native', { enabled: true });
        if (!bridge().enable(S.store.token)) throw new Error('bridge');
        done();
      } catch (e) { if (!isAuth(e)) toast(isOffline(e) ? t('life.offline') : errMsg(e, 'settings.notif_failed')); } finally { btn.disabled = false; }
    });
    return btn;
  }
  function installedApps() {
    try {
      const l = readJson(bridge().notifApps());
      return (Array.isArray(l) ? l : []).filter((x) => x && typeof x.package === 'string' && x.package).map((x) => ({ package: x.package, label: String(x.label || x.package) }))
        .sort((a, b) => a.label.localeCompare(b.label));
    } catch { return []; }
  }
  // The PC says which apps this phone may read; the Android app is told after every load and change.
  function syncPackages(list) {
    const b = bridge();
    if (!b || typeof b.setNotifPackages !== 'function' || !Array.isArray(list)) return;
    try { b.setNotifPackages(JSON.stringify(list.filter((p) => typeof p === 'string'))); } catch { /* the app keeps its old list */ }
  }

  // ---------- small bits ----------
  const day = (iso) => {
    const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(iso || ''));
    return m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3])) : null;
  };
  const today = () => { const d = new Date(now()); return new Date(d.getFullYear(), d.getMonth(), d.getDate()); };
  function dueText(iso) {
    const d = day(iso);
    if (!d) return String(iso || '');
    const diff = Math.round((d - today()) / 864e5);
    if (diff === 0) return t('life.today');
    if (diff === 1) return t('life.tomorrow');
    try { return new Intl.DateTimeFormat(t('life.locale'), { month: 'short', day: 'numeric' }).format(d); } catch { return String(iso); }
  }
  // The PC stores `chat 2026-12-11`, `PC ...`, `phone ...` or `notification: <app> ...`.
  function fromText(source) {
    const m = /^(chat after a notification|chat|PC|phone|notification: (.+?))( \d{4}-\d{2}-\d{2})?$/.exec(source);
    return t('life.from', { source: m ? (m[2] ? t('life.src_notif', { app: m[2] }) : t('life.src_' + m[1].replace(/ .*/, '_after'))) + (m[3] || '') : source });
  }
  const overdue = (iso) => { const d = day(iso); return !!d && d < today(); };
  const section = (title, ...kids) => h('section', { class: 'lf-sec' }, h('h2', { class: 'section', text: title }), ...kids);
  const stateBox = (kind, text, button) => h('div', { class: 'retry-row lf-state', role: kind === 'error' ? 'alert' : 'status', 'data-state': kind },
    h('p', { text }), button || null);
  const retryBtn = (fn) => h('button', { class: 'btn primary', type: 'button', 'data-act': 'life-retry', text: t('common.try_again'), onclick: fn });
  const failure = (e, fn) => (isOffline(e) ? stateBox('offline', t('life.offline'), retryBtn(fn)) : stateBox('error', errMsg(e, 'life.error'), retryBtn(fn)));
  const lifeBar = (back, title, sub, ...actions) => topbar(
    backBtn(back),
    h('div', { class: 'bar-title' }, h('h1', { text: title }), sub ? h('div', { class: 'sub', text: sub }) : h('div', { class: 'sub-line' }, connEl())),
    h('div', { class: 'bar-actions' }, ...actions));
  // A labelled field for a sheet. 16px text keeps the phone from zooming in on focus.
  function field(label, control) { return h('label', { class: 'lf-field' }, h('span', { class: 'lf-label', text: label }), control); }
  // The sheet's inputs scroll into view when the keyboard opens (the page itself is resized to the visible part).
  function nearKeyboard(el) { el.addEventListener('focus', () => { try { el.scrollIntoView({ block: 'center' }); } catch { /* ignore */ } }); return el; }
  const input = (props) => nearKeyboard(h('input', { class: 'lf-input', autocomplete: 'off', enterkeyhint: 'done', ...props }));
  const area = (props) => nearKeyboard(h('textarea', { class: 'lf-input', rows: 3, autocomplete: 'off', ...props }));

  // ---------- Life: the notebook list ----------
  function buildLifeHome() {
    const v = { state: 'loading', groups: [], err: null, bots: 0 };
    const scroll = h('div', { class: 'scroll lf-scroll' }, spinBox(t('common.loading')));
    const el = h('section', { class: 'screen chat life' }, lifeBar({ name: 'list' }, t('life.title')), scroll);
    const gone = h('details', { class: 'lf-archived' });

    function row(bot, n) {
      const bits = [];
      if (n.openTodos > 0) bits.push(t(n.openTodos === 1 ? 'life.open_one' : 'life.open', { n: n.openTodos }));
      else bits.push(t('life.none_open'));
      if (n.nextDue) bits.push(t('life.next_due', { date: dueText(n.nextDue) }));
      return h('li', {}, h('button', { class: 'row lf-row', type: 'button', 'data-notebook': n.id, onclick: () => go({ name: 'notebook', sid: bot.id, id: n.id }) },
        h('span', { class: 'row-main' },
          h('span', { class: 'row-top' }, h('span', { class: 'row-name', text: n.title || t('life.untitled') })),
          n.summary ? h('span', { class: 'row-bottom' }, h('span', { class: 'row-last', text: n.summary })) : null,
          h('span', { class: 'row-bottom lf-meta' }, h('span', { class: 'row-last' + (n.nextDue && overdue(n.nextDue) ? ' lf-late' : ''), text: bits.join(' · ') })))));
    }
    function paint() {
      const keep = scroll.scrollTop;
      scroll.replaceChildren();
      if (v.state === 'loading') scroll.append(spinBox(t('common.loading')));
      else if (v.state === 'error') scroll.append(failure(v.err, load));
      else {
        if (S.watchOn) {
          scroll.append(h('button', { class: 'row lf-wake', type: 'button', 'data-act': 'wake', onclick: () => go({ name: 'watch' }) },
            h('span', { class: 'row-main' }, h('span', { class: 'row-name', text: t('wake.title') }), h('span', { class: 'row-last', text: t('wake.sub') })),
            h('span', { class: 'lf-chev', 'aria-hidden': 'true' })));
        }
        if (v.stale) scroll.append(h('div', { class: 'quiet-line', role: 'status', text: t('life.offline_saved') }));
        const active = [], archived = [];
        for (const g of v.groups) {
          const a = g.notebooks.filter((n) => n.status !== 'archived'), z = g.notebooks.filter((n) => n.status === 'archived');
          if (a.length) active.push({ bot: g.bot, list: a });
          if (z.length) archived.push({ bot: g.bot, list: z });
        }
        if (S.lifeOn && !active.length && !archived.length) scroll.append(h('div', { class: 'empty', 'data-state': 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('life.empty') })));
        const listFor = (groups) => groups.map((g) => h('div', {},
          v.bots > 1 ? h('h2', { class: 'section', text: g.bot.name }) : null,
          h('ul', { class: 'rows' }, g.list.map((n) => row(g.bot, n)))));
        scroll.append(...listFor(active));
        if (archived.length) {
          gone.replaceChildren(h('summary', { text: t('life.archived') + ' · ' + archived.reduce((n, g) => n + g.list.length, 0) }), ...listFor(archived));
          scroll.append(gone);
        }
      }
      scroll.scrollTop = keep;
    }
    async function load() {
      if (v.state !== 'ready') { v.state = 'loading'; paint(); }
      try {
        const d = await api('GET', '/api/bots');
        const bots = (d && d.bots) || [];
        v.bots = bots.length;
        let hard = null, got = 0;
        const groups = [];
        if (S.lifeOn) {
          await Promise.all(bots.map(async (bot) => {
            try {
              const r = await api('GET', `/api/bots/${enc(bot.id)}/life`);
              got++;
              if (r && Array.isArray(r.notebooks) && r.notebooks.length) groups.push({ bot, notebooks: r.notebooks });
            } catch (e) { if (isAuth(e)) throw e; if (isOffline(e)) throw e; hard = hard || e; }
          }));
        }
        if (S.lifeOn && bots.length && !got && hard) throw hard;
        groups.sort((a, b) => bots.indexOf(a.bot) - bots.indexOf(b.bot));
        v.groups = groups; v.state = 'ready'; v.stale = false;
      } catch (e) {
        if (isAuth(e)) return;
        if (v.state === 'ready' && isOffline(e)) v.stale = true; // keep what was shown, say it may be old
        else { v.state = 'error'; v.err = e; }
      }
      paint();
    }
    load();
    return { el, reload: load, update() {}, destroy() {} };
  }

  // ---------- one notebook ----------
  function buildNotebook(botId, nbId) {
    const base = `/api/bots/${enc(botId)}/life/${enc(nbId)}`;
    const v = { state: 'loading', nb: null, err: null, busy: 0, drafts: { todos: '' }, undoTimer: null };
    const scroll = h('div', { class: 'scroll lf-scroll' }, spinBox(t('common.loading')));
    const titleEl = h('h1', { text: '' });
    const undoBtn = h('button', { class: 'btn small', type: 'button', 'data-act': 'undo', text: t('life.undo'), onclick: () => undo(), disabled: true });
    const undoBar = h('div', { class: 'lf-undobar', role: 'status', hidden: true },
      h('span', { class: 'lf-undotext', text: t('life.changed') }),
      h('button', { class: 'btn small', type: 'button', 'data-act': 'undo-bar', text: t('life.undo'), onclick: () => undo() }));
    const canWrite = () => can('type');
    const head = topbar(backBtn({ name: 'life' }),
      h('div', { class: 'bar-title' }, titleEl, h('div', { class: 'sub-line' }, connEl())),
      h('div', { class: 'bar-actions' }, undoBtn));
    const el = h('section', { class: 'screen chat life notebook' }, head, scroll, undoBar);

    function flash() {
      undoBar.hidden = false;
      undoBtn.disabled = false;
      if (v.undoTimer) env.clearT(v.undoTimer);
      v.undoTimer = env.setT(() => { undoBar.hidden = true; }, 8000);
    }
    // One write. The reply is the notebook as it is now. A failure puts the screen back as the PC has it.
    // Writes go one after the other, so two quick ticks both reach the PC.
    let chain = Promise.resolve();
    function send(path, body, okText) {
      const run = chain.then(() => doSend(path, body, okText));
      chain = run.catch(() => {});
      return run;
    }
    async function doSend(path, body, okText) {
      v.busy++;
      try {
        const { notebook: nb } = (await api('POST', base + path, body)) || {};
        if (nb && Array.isArray(nb.todos)) v.nb = nb;
        paint();
        if (okText) toast(okText);
        return true;
      } catch (e) {
        if (!isAuth(e)) { toast(isOffline(e) ? t('life.offline') : errMsg(e, 'life.error_save')); load(true); }
        return false;
      } finally { v.busy--; }
    }
    const op = (o, okText) => send('/ops', o, okText).then((ok) => { if (ok) flash(); return ok; });
    async function undo() {
      if (await send('/undo', {}, t('life.undone'))) { undoBar.hidden = true; }
    }
    const tick = (todo, done) => {
      todo.done = done; paint(); // at once; the reply replaces it
      return op({ op: 'set_done', section: 'todos', id: todo.id, fields: { done } });
    };

    // A bottom sheet to add or change one line (and, for a change, remove it).
    function editSheet(sec, item) {
      openSheet((sheet, close) => {
        const ctl = {};
        const defs = FIELDS[sec];
        const rows = defs.map(([name, kind, req]) => {
          const label = t(`life.f.${sec}.${name}`);
          const val = item && item[name] != null ? String(item[name]) : '';
          const c = kind === 'long' ? area({ value: val, 'aria-label': label, maxlength: 300 })
            : input({ type: kind === 'date' ? 'date' : 'text', value: val, 'aria-label': label, maxlength: 300, enterkeyhint: 'done' });
          if (kind === 'long') c.value = val;
          ctl[name] = c;
          return field(label + (req ? '' : ' ' + t('life.optional')), c);
        });
        const save = h('button', { class: 'btn primary', type: 'button', 'data-act': 'save', text: t('common.save') });
        const doSave = async () => {
          const fields = {};
          for (const [name, , req] of defs) {
            const x = ctl[name].value.trim();
            if (req && !x) { ctl[name].focus(); return; }
            if (x || (item && item[name])) fields[name] = x; // an emptied optional field is cleared
          }
          save.disabled = true;
          close();
          await op(item ? { op: 'edit', section: sec, id: item.id, fields } : { op: 'add', section: sec, fields });
        };
        save.addEventListener('click', doSave);
        sheet.append(h('h2', { text: t(item ? `life.edit.${sec}` : `life.add.${sec}`) }), ...rows,
          h('div', { class: 'sheet-actions lf-actions' },
            item ? h('button', { class: 'btn danger-text', type: 'button', 'data-act': 'remove', text: t('common.delete'),
              onclick: () => { close(); op({ op: 'remove', section: sec, id: item.id }, t('life.removed')); } }) : h('button', { class: 'btn', type: 'button', 'data-act': 'cancel', text: t('common.cancel'), onclick: close }),
            save));
        env.setT(() => { const f = ctl[defs[0][0]]; if (f && f.focus) f.focus(); }, 60);
      });
    }
    function textSheet(titleKey, value, run) {
      openSheet((sheet, close) => {
        const c = titleKey === 'life.edit.title' ? input({ value, maxlength: 80, 'aria-label': t(titleKey) }) : area({ rows: 5, maxlength: 600, 'aria-label': t(titleKey) });
        c.value = value;
        sheet.append(h('h2', { text: t(titleKey) }), c, h('div', { class: 'sheet-actions lf-actions' },
          h('button', { class: 'btn', type: 'button', text: t('common.cancel'), onclick: close }),
          h('button', { class: 'btn primary', type: 'button', 'data-act': 'save', text: t('common.save'), onclick: () => { const x = c.value.trim(); close(); if (x !== value) run(x); } })));
      });
    }

    const meta = (bits) => { const b = bits.filter(Boolean); return b.length ? h('span', { class: 'lf-sub', text: b.join(' · ') }) : null; };
    function todoRow(td) {
      const label = t(td.done ? 'life.untick' : 'life.tick', { text: td.text });
      const box = h('button', { class: 'lf-tick', type: 'button', role: 'checkbox', 'aria-checked': td.done ? 'true' : 'false', 'aria-label': label, 'data-act': 'tick', disabled: !canWrite() || null,
        onclick: () => tick(td, !td.done) }, h('span', { class: 'lf-box', 'aria-hidden': 'true' }));
      const body = h('button', { class: 'lf-body', type: 'button', 'data-act': 'edit-todo', disabled: !canWrite() || null, onclick: () => editSheet('todos', td) },
        h('span', { class: 'lf-text' + (td.done ? ' done' : ''), text: td.text }),
        meta([td.due ? t('life.due', { date: dueText(td.due) }) : '', td.guess ? t('life.guess') : '', td.source ? fromText(td.source) : '']));
      if (td.due && !td.done && overdue(td.due)) body.classList.add('lf-late');
      return h('li', { class: 'lf-item', 'data-todo': td.id }, box, body);
    }
    function lineRow(sec, it, main, sub) {
      return h('li', { class: 'lf-item', 'data-line': it.id }, h('button', { class: 'lf-body', type: 'button', 'data-act': 'edit-' + sec, disabled: !canWrite() || null, onclick: () => editSheet(sec, it) },
        h('span', { class: 'lf-text', text: main }), sub));
    }
    const addBtn = (sec) => h('button', { class: 'btn lf-add', type: 'button', 'data-act': 'add-' + sec, disabled: !canWrite() || null, text: t(`life.add.${sec}`), onclick: () => editSheet(sec, null) });
    const empty = (key) => h('p', { class: 'lf-none', text: t(key) });

    function paint() {
      const keep = scroll.scrollTop;
      scroll.replaceChildren();
      if (v.state === 'loading') { scroll.append(spinBox(t('common.loading'))); return; }
      if (v.state === 'error') { scroll.append(failure(v.err, () => load())); return; }
      const nb = v.nb;
      titleEl.textContent = nb.title || t('life.untitled');
      if (!canWrite()) scroll.append(h('div', { class: 'quiet-line', role: 'status', 'data-state': 'readonly', text: t('life.read_only') }));
      if (v.stale) scroll.append(h('div', { class: 'quiet-line', role: 'status', text: t('life.offline_saved') }));
      // summary
      scroll.append(section(t('life.summary'),
        h('button', { class: 'lf-summary', type: 'button', 'data-act': 'edit-summary', disabled: !canWrite() || null, onclick: () => textSheet('life.edit.summary', nb.summary || '', (x) => op({ op: 'set_summary', fields: { text: x } })),
          text: nb.summary || t('life.no_summary') })));
      // to-dos: an add box at the end, so the keyboard answer is one tap and Enter
      const open = nb.todos.filter((x) => !x.done), done = nb.todos.filter((x) => x.done);
      const addRow = h('form', { class: 'lf-addrow', 'data-form': 'add-todo' });
      const draft = input({ type: 'text', placeholder: t('life.add.todos'), 'aria-label': t('life.add.todos'), maxlength: 300, value: v.drafts.todos, disabled: !canWrite() || null,
        oninput: (ev) => { v.drafts.todos = ev.target.value; go2.disabled = !ev.target.value.trim(); } });
      const go2 = h('button', { class: 'btn primary', type: 'submit', 'data-act': 'add-todo', text: t('life.add_short'), disabled: !v.drafts.todos.trim() || null });
      addRow.addEventListener('submit', async (ev) => {
        ev.preventDefault();
        const text = v.drafts.todos.trim();
        if (!text || !canWrite()) return;
        v.drafts.todos = '';
        if (!(await op({ op: 'add', section: 'todos', fields: { text } }))) { v.drafts.todos = text; paint(); }
      });
      addRow.append(draft, go2);
      scroll.append(section(t('life.todos'),
        open.length || done.length ? h('ul', { class: 'lf-list' }, [...open, ...done].map(todoRow)) : empty('life.no_todos'), addRow));
      const groups = { people: nb.people, dates: nb.dates, notes: nb.notes, rules: nb.rules };
      scroll.append(
        section(t('life.people'), nb.people.length ? h('ul', { class: 'lf-list' }, nb.people.map((p) => lineRow('people', p, p.name, meta([p.note, p.waitingFor ? t('life.waiting', { what: p.waitingFor }) : ''])))) : empty('life.no_people'), addBtn('people')),
        section(t('life.dates'), nb.dates.length ? h('ul', { class: 'lf-list' }, nb.dates.map((d) => lineRow('dates', d, d.text, meta([dueText(d.date), d.source ? fromText(d.source) : ''])))) : empty('life.no_dates'), addBtn('dates')),
        section(t('life.notes'), nb.notes.length ? h('ul', { class: 'lf-list' }, nb.notes.map((n) => lineRow('notes', n, n.text, meta([n.guess ? t('life.guess') : '', n.source ? fromText(n.source) : ''])))) : empty('life.no_notes'), addBtn('notes')),
        section(t('life.rules'), nb.rules.length ? h('ul', { class: 'lf-list' }, nb.rules.map((r) => lineRow('rules', r, r.text, null))) : empty('life.no_rules'), addBtn('rules')));
      if (nb.sources.length) {
        scroll.append(section(t('life.sources'), h('ul', { class: 'lf-list' }, nb.sources.map((s) => h('li', { class: 'lf-item' }, h('span', { class: 'lf-body static' },
          h('span', { class: 'lf-text', text: s.label || s.value }), meta([t('life.kind.' + s.kind), s.label ? s.value : '']) ))))));
      }
      // title and archive live at the bottom: rare, and away from the thumb's main path
      const arch = nb.status === 'archived';
      scroll.append(h('div', { class: 'lf-foot' },
        h('button', { class: 'btn', type: 'button', 'data-act': 'rename', disabled: !canWrite() || null, text: t('life.rename'), onclick: () => textSheet('life.edit.title', nb.title || '', (x) => x && op({ op: 'set_title', fields: { text: x } })) }),
        h('button', { class: 'btn', type: 'button', 'data-act': arch ? 'restore' : 'archive', disabled: !canWrite() || null, text: t(arch ? 'life.restore' : 'life.archive'),
          onclick: () => op({ op: arch ? 'restore' : 'archive' }, t(arch ? 'life.restored' : 'life.archived_done')) })));
      scroll.scrollTop = keep;
    }
    async function load(quiet) {
      if (v.state !== 'ready' && !quiet) { v.state = 'loading'; paint(); }
      try {
        const { notebook: nb } = (await api('GET', base)) || {};
        if (!nb || !Array.isArray(nb.todos)) throw new Error('shape');
        for (const k of ['people', 'dates', 'notes', 'sources', 'rules']) if (!Array.isArray(nb[k])) nb[k] = [];
        v.nb = nb; v.state = 'ready'; v.stale = false;
        undoBtn.disabled = !canWrite(); // the last change may be the bot's, made before this screen opened
      } catch (e) {
        if (isAuth(e)) return;
        if (v.state === 'ready' && isOffline(e)) v.stale = true;
        else if (e && e.status === 404) { go({ name: 'life' }); return; } // the notebook is gone on the PC
        else { v.state = 'error'; v.err = e; }
      }
      paint();
    }
    load();
    return { el, reload: () => (v.busy ? Promise.resolve() : load(true)), update() {}, destroy() { if (v.undoTimer) env.clearT(v.undoTimer); } };
  }

  // ---------- Wake me when ----------
  // `forBot`: opened from that bot's menu, so the form opens by itself with the bot chosen.
  function buildWatch(forBot) {
    const v = { state: 'loading', watches: [], err: null, bots: [], rooms: [], books: {} };
    const tried = new Set(); // one try per watch per visit, so a refusal cannot loop
    const scroll = h('div', { class: 'scroll lf-scroll' }, spinBox(t('common.loading')));
    const addFab = h('button', { class: 'btn primary lf-fab', type: 'button', 'data-act': 'add-watch', text: t('wake.add'), disabled: !can('control') || null, onclick: () => formSheet() });
    const el = h('section', { class: 'screen chat life watchscreen' }, lifeBar({ name: 'life' }, t('wake.title')), scroll, addFab);

    const botName = (id) => { const b = v.bots.find((x) => x.id === id); return v.bots.length > 1 && b ? b.name : ''; };
    function banner() {
      const st = notifState();
      if (st === 'ok') return null;
      const box = h('div', { class: 'lf-note', role: 'status', 'data-note': st });
      box.append(h('p', { text: t('wake.note.' + st) }));
      const fix = fixBtn(st, 'btn', () => load(true));
      if (fix) box.append(fix);
      return box;
    }
    function watchRow(w) {
      const sw = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': w.enabled ? 'true' : 'false', 'aria-label': t('wake.switch', { app: w.appName }), 'data-act': 'toggle', disabled: !can('control') || null },
        h('span', { class: 'knob' }));
      sw.addEventListener('click', async () => {
        const next = !w.enabled;
        w.enabled = next; sw.setAttribute('aria-checked', next ? 'true' : 'false'); sw.disabled = true;
        try { const saved = await api('POST', `/api/watches/${enc(w.id)}`, { enabled: next }); if (saved && saved.id) Object.assign(w, saved); await load(true); }
        catch (e) { if (!isAuth(e)) { toast(isOffline(e) ? t('life.offline') : errMsg(e, 'life.error_save')); load(true); } }
      });
      const max = w.maxPerDay || 20;
      const bits = [w.package ? '' : t('wake.no_pkg'), w.room ? w.roomName || '' : botName(w.bot), w.notebook ? t('wake.into', { name: notebookName(w) }) : '', w.keywords && w.keywords.length ? t('wake.words_chip', { words: w.keywords.join(', ') }) : '']
        .filter(Boolean);
      const today = [t('wake.today', { n: w.wokeToday || 0, max }), ...[['dismissed', w.dismissedToday], ['asked', w.askedToday], ['worked', w.workedToday]].filter(([, n]) => n > 0).map(([k, n]) => t('wake.' + k, { n }))];
      const stop = w.nobody ? t('wake.nobody') : (w.wokeToday || 0) >= max ? t('wake.limit') : w.botLimit ? t('wake.bot_limit') : '';
      const what = w.orders ? t('wake.row_orders', { orders: w.orders }) : w.job ? t('wake.row_job', { job: w.job }) : t('wake.row_plain');
      const del = h('button', { class: 'lf-del', type: 'button', 'data-act': 'delete-watch', 'aria-label': t('wake.delete_aria', { app: w.appName }), disabled: !can('control') || null, text: t('common.delete'),
        onclick: () => openSheet((sheet, close) => sheet.append(h('h2', { text: t('wake.delete_title', { app: w.appName }) }), h('p', { text: t('wake.delete_body') }),
          h('div', { class: 'sheet-actions lf-actions' }, h('button', { class: 'btn', type: 'button', text: t('common.cancel'), onclick: close }),
            h('button', { class: 'btn primary danger', type: 'button', 'data-act': 'confirm-delete', text: t('common.delete'), onclick: async () => {
              close();
              try { await api('DELETE', `/api/watches/${enc(w.id)}`); await load(true); toast(t('wake.deleted')); } catch (e) { if (!isAuth(e)) toast(isOffline(e) ? t('life.offline') : errMsg(e, 'life.error_save')); }
            } })))) });
      return h('li', { class: 'lf-item lf-watch', 'data-watch': w.id, 'data-on': w.enabled ? '1' : '0' },
        h('span', { class: 'lf-body static' }, h('span', { class: 'lf-text', text: w.appName || w.package }), h('span', { class: 'lf-sub lf-what', text: what }), bits.length ? h('span', { class: 'lf-sub', text: bits.join(' · ') }) : null,
          h('span', { class: 'lf-sub', 'data-today': '', text: today.join(' · ') }), stop ? h('span', { class: 'lf-sub lf-late', role: 'status', 'data-stop': '', text: stop }) : null,
          h('span', { class: 'lf-acts' }, h('button', { class: 'lf-del lf-change', type: 'button', 'data-act': 'edit-watch', 'aria-label': t('wake.change_aria', { app: w.appName }), disabled: !can('control') || null, text: t('wake.change'), onclick: () => formSheet(w) }), del)), sw);
    }
    const notebookName = (w) => { const l = (v.books[w.bot] || []).find((n) => n.id === w.notebook); return l ? l.title : w.notebook; };
    function paint() {
      const keep = scroll.scrollTop;
      scroll.replaceChildren();
      addFab.hidden = v.state !== 'ready';
      if (v.state === 'loading') scroll.append(spinBox(t('common.loading')));
      else if (v.state === 'error') scroll.append(failure(v.err, () => load()));
      else {
        const b = banner();
        if (b) scroll.append(b);
        if (!can('control')) scroll.append(h('div', { class: 'quiet-line', role: 'status', 'data-state': 'readonly', text: t('wake.read_only') }));
        if (v.stale) scroll.append(h('div', { class: 'quiet-line', role: 'status', text: t('life.offline_saved') }));
        if (!v.watches.length) scroll.append(h('div', { class: 'empty', 'data-state': 'empty' }, h('div', { class: 'empty-ico', 'aria-hidden': 'true' }), h('p', { text: t('wake.empty') })));
        else scroll.append(h('ul', { class: 'lf-list watches' }, v.watches.map(watchRow)));
      }
      scroll.scrollTop = keep;
    }
    async function load(quiet) {
      if (v.state !== 'ready' && !quiet) { v.state = 'loading'; paint(); }
      try {
        const [d, bots] = await Promise.all([api('GET', '/api/watches'), api('GET', '/api/bots').catch(() => null)]);
        v.watches = (d && Array.isArray(d.watches)) ? d.watches : [];
        v.bots = (bots && bots.bots) || v.bots; v.rooms = (bots && bots.rooms) || v.rooms;
        syncPackages(d && d.packages);
        await Promise.all([...new Set(v.watches.filter((w) => w.notebook).map((w) => w.bot))].map(notebooksOf)); // so a row names its notebook, not its id
        v.state = 'ready'; v.stale = false;
      } catch (e) {
        if (isAuth(e)) return;
        if (v.state === 'ready' && isOffline(e)) v.stale = true;
        else { v.state = 'error'; v.err = e; }
      }
      paint();
      if (v.state === 'ready') fillPackages();
      if (v.state === 'ready' && forBot) { const id = forBot; forBot = ''; if (can('control')) formSheet(null, id); }
    }
    // A watch made in chat has no app yet: when exactly one installed app has its name, set it. Otherwise it stays for the picker.
    async function fillPackages() {
      const b = bridge();
      if (!b || typeof b.notifFindApps !== 'function' || notifState() !== 'ok' || !can('control')) return;
      let did = false;
      for (const w of v.watches.filter((x) => !x.package && !tried.has(x.id))) {
        tried.add(w.id);
        let found = null;
        try { found = readJson(b.notifFindApps(w.appName)); } catch { /* old or failing helper: the picker stays */ }
        const one = Array.isArray(found) && found.length === 1 && found[0] && typeof found[0].package === 'string' && found[0].package ? found[0] : null;
        if (!one) continue;
        try { await api('POST', `/api/watches/${enc(w.id)}`, { package: one.package, appName: one.label || w.appName }); did = true; } catch (e) { if (isAuth(e)) return; }
      }
      if (did) load(true); // load() tells the Android app the new list of apps
    }
    async function notebooksOf(bot) {
      if (!S.lifeOn) return [];
      if (!v.books[bot]) { try { const r = await api('GET', `/api/bots/${enc(bot)}/life`); v.books[bot] = (r && r.notebooks) || []; } catch { v.books[bot] = []; } }
      return v.books[bot];
    }

    // Add (`w` empty): the app and who wakes are enough. Change (`w`): everything but those two. Picking an app needs the Android app.
    function formSheet(w, forId) {
      openSheet((sheet, close) => {
        const st = w ? 'ok' : notifState();
        sheet.append(h('h2', { text: w ? t('wake.change_title', { app: w.appName }) : t('wake.form_title') }));
        if (st !== 'ok') {
          sheet.append(h('p', { 'data-note': st, text: t('wake.note.' + st) }));
          const fix = fixBtn(st, 'btn primary', () => { close(); load(true); });
          if (fix) sheet.append(fix);
          sheet.append(h('div', { class: 'sheet-actions lf-actions' }, h('button', { class: 'btn', type: 'button', text: t('common.close'), onclick: close })));
          return;
        }
        const pick = { pkg: w ? w.package : '', label: w ? w.appName : '' };
        const who = new Set(w ? [] : [forId || (v.bots[0] && v.bots[0].id)].filter(Boolean).map((id) => 'bot:' + id)); // bot:<id> or room:<id>
        const save = h('button', { class: 'btn primary', type: 'button', 'data-act': 'save-watch', text: t('common.save'), disabled: true });
        const update = () => { save.disabled = !w && (!pick.pkg || !who.size); };

        const top = [];
        if (!w) {
          const apps = installedApps();
          const filter = input({ type: 'search', placeholder: t('wake.search_apps'), 'aria-label': t('wake.search_apps'), enterkeyhint: 'search' });
          const list = h('ul', { class: 'lf-apps', role: 'listbox', 'aria-label': t('wake.app') });
          const paintApps = () => {
            const q = filter.value.trim().toLowerCase();
            const shown = apps.filter((a) => !q || a.label.toLowerCase().includes(q));
            list.replaceChildren(...(shown.length ? shown : [null]).map((a) => a ? h('li', {}, h('button', { class: 'lf-app', type: 'button', role: 'option', 'data-pkg': a.package, 'aria-selected': pick.pkg === a.package ? 'true' : 'false', text: a.label,
              onclick: () => { pick.pkg = a.package; pick.label = a.label; list.querySelectorAll('.lf-app').forEach((b) => b.setAttribute('aria-selected', b.getAttribute('data-pkg') === a.package ? 'true' : 'false')); update(); } })) : h('li', { class: 'lf-none', text: t(apps.length ? 'wake.no_match' : 'wake.no_apps') })));
          };
          filter.addEventListener('input', paintApps);
          paintApps();
          const chip = (key, name) => {
            const b = h('button', { class: 'lf-chip', type: 'button', 'data-who': key, 'aria-pressed': who.has(key) ? 'true' : 'false', text: name });
            b.addEventListener('click', () => { if (who.has(key)) who.delete(key); else who.add(key); b.setAttribute('aria-pressed', who.has(key) ? 'true' : 'false'); update(); fillBooks(); });
            return b;
          };
          top.push(field(t('wake.app'), filter), list,
            h('div', { class: 'lf-field' }, h('span', { class: 'lf-label', text: t('wake.who') }),
              h('div', { class: 'lf-chips', role: 'group', 'aria-label': t('wake.who') }, v.bots.map((b) => chip('bot:' + b.id, b.name)), v.rooms.map((r) => chip('room:' + r.id, t('wake.group_chip', { name: r.name }))))));
        }

        const orders = area({ rows: 2, maxlength: 500, placeholder: t('wake.orders_hint'), 'aria-label': t('wake.orders') });
        if (w && w.orders) orders.value = w.orders;
        const asks = [];
        if (w && w.job && !w.orders) {
          // An older watch asks first. Its owner may turn that text into an order.
          asks.push(h('p', { class: 'lf-hint', text: t('wake.row_job', { job: w.job }) }), h('button', { class: 'btn', type: 'button', 'data-act': 'job-to-orders', text: t('wake.no_asking'), onclick: (ev) => { orders.value = w.job; ev.currentTarget.dataset.used = '1'; ev.currentTarget.disabled = true; } }));
        }

        const words = input({ type: 'text', placeholder: t('wake.words_hint'), 'aria-label': t('wake.words'), maxlength: 300 });
        const from = input({ type: 'time', 'aria-label': t('wake.quiet_from') });
        const to = input({ type: 'time', 'aria-label': t('wake.quiet_to') });
        const max = input({ type: 'number', inputmode: 'numeric', min: 1, max: 50, placeholder: '20', 'aria-label': t('wake.max') });
        const book = h('select', { class: 'lf-input', 'aria-label': t('wake.notebook') }, h('option', { value: '', text: t('wake.no_notebook') }));
        const bookField = field(t('wake.notebook'), book);
        if (w) { words.value = (w.keywords || []).join(', '); from.value = w.quietFrom || ''; to.value = w.quietTo || ''; max.value = String(w.maxPerDay || 20); }
        // A notebook belongs to one bot.
        const oneBot = () => { if (w) return w.bot; const k = [...who]; return k.length === 1 && k[0].startsWith('bot:') ? k[0].slice(4) : ''; };
        async function fillBooks() {
          const id = oneBot();
          const l = id ? await notebooksOf(id) : [];
          if (id !== oneBot()) return;
          bookField.hidden = !l.length;
          book.replaceChildren(h('option', { value: '', text: t('wake.no_notebook') }), ...l.filter((n) => n.status !== 'archived').map((n) => h('option', { value: n.id, text: n.title })));
          if (w && w.notebook) book.value = w.notebook;
        }
        bookField.hidden = true;
        fillBooks();

        save.addEventListener('click', async () => {
          save.disabled = true;
          const keywords = words.value.split(/[,，、\n]/).map((x) => x.trim()).filter(Boolean).slice(0, 10);
          const n = Math.min(50, Math.max(1, Math.round(Number(max.value) || 20)));
          const used = sheet.querySelector('[data-act="job-to-orders"][data-used]');
          // Adding sends only what was filled in, so an app that is there already keeps the rest of its settings.
          const body = w
            ? { orders: orders.value.trim(), keywords, quietFrom: from.value || null, quietTo: to.value || null, maxPerDay: n, ...(bookField.hidden ? {} : { notebook: book.value || null }), ...(used && orders.value.trim() ? { job: '' } : {}) }
            : { package: pick.pkg, appName: pick.label, enabled: true, ...(orders.value.trim() ? { orders: orders.value.trim() } : {}), ...(keywords.length ? { keywords } : {}), ...(from.value && to.value ? { quietFrom: from.value, quietTo: to.value } : {}),
              ...(max.value ? { maxPerDay: n } : {}), ...(!bookField.hidden && book.value ? { notebook: book.value } : {}) };
          try {
            if (w) await api('POST', `/api/watches/${enc(w.id)}`, body);
            // One watch each: every bot looks on its own. Saving the same one twice changes it, so a retry after a failure is safe.
            else for (const key of who) { const i = key.indexOf(':'); await api('POST', '/api/watches', { [key.slice(0, i)]: key.slice(i + 1), ...body }); }
            close(); await load(true); toast(t('wake.saved'));
          } catch (e) { save.disabled = false; if (!isAuth(e)) toast(isOffline(e) ? t('life.offline') : errMsg(e, 'life.error_save')); }
        });
        const more = h('details', { class: 'lf-more' }, h('summary', { text: t('wake.more') }),
          h('div', { class: 'lf-morebox' }, field(t('wake.words'), words), h('div', { class: 'lf-two' }, field(t('wake.quiet_from'), from), field(t('wake.quiet_to'), to)), field(t('wake.max'), max), bookField));
        sheet.append(h('p', { class: 'lf-hint', 'data-privacy': '', text: t('wake.privacy') }), ...top, field(t('wake.orders') + ' ' + t('life.optional'), orders), ...asks, h('p', { class: 'lf-hint', text: t('wake.orders_note') }), ...[wakeCards && w ? wakeCards.rulesBlock(w, () => load(true)) : null].filter(Boolean), more,
          h('div', { class: 'sheet-actions lf-actions' }, h('button', { class: 'btn', type: 'button', 'data-act': 'cancel', text: t('common.cancel'), onclick: close }), save));
        update();
      });
    }
    load();
    return { el, reload: () => load(true), update() {}, destroy() {} };
  }

  return { buildLifeHome, buildNotebook, buildWatch };
}
