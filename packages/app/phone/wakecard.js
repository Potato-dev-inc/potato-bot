// The live card of "Wake me when" in a bot's chat, and the rules list of a watch's settings. Plain DOM; every word from a notification
// goes in through textContent, never as markup. The buttons come from a fixed set: a label for each name below, and a name the page
// does not know is not drawn at all, so nothing a notification says can add a button.

const enc = encodeURIComponent;
const BUTTONS = ['look', 'reply', 'dismiss', 'do'];
const SHOW_ROWS = 6;

export function createWakeCards(env) {
  const { h, t, api, toast, isAuth, errMsg } = env;
  const clock = (ms) => { try { return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false }); } catch { return ''; } };

  function build(botId, card, refresh) {
    const post = async (act, box) => {
      box.setAttribute('aria-busy', 'true');
      box.querySelectorAll('button').forEach((b) => { b.disabled = true; });
      try { await api('POST', `/api/bots/${enc(botId)}/live/${enc(card.id)}/${act}`, {}); } catch (e) { if (!isAuth(e)) toast(errMsg(e, 'err.answer')); }
      refresh();
    };
    const btn = (box, act, label, cls) => h('button', { class: 'btn wl-btn ' + (cls || ''), type: 'button', 'data-act': act, text: label, onclick: () => post(act, box) });

    if (card.dismissed) {
      const box = h('section', { class: 'wl wl-stamp', 'data-live': card.id, 'data-state': 'dismissed' });
      const ig = card.dismissed.ignored ? ' · ' + t('wl.ignored', { n: card.dismissed.ignored }) : '';
      box.append(h('div', { class: 'wl-line' },
        h('span', { class: 'wl-mark', text: t('wl.dismissed') }),
        h('span', { class: 'wl-said', text: t('wl.cleared', { app: card.app, n: card.dismissed.count }) + ig + ' · ' + clock(card.dismissed.at) }),
        card.dismissed.used ? null : btn(box, 'undo', t('wl.undo'), 'wl-link')));
      if (card.offer) {
        box.append(h('div', { class: 'wl-offer', 'data-offer': card.offer.value },
          h('span', { text: t('wl.offer', { app: card.app, kind: String(card.offer.value) }) }),
          btn(box, 'rule_yes', t('wl.yes')), btn(box, 'rule_no', t('wl.no'), 'wl-link')));
      }
      return box;
    }

    const box = h('section', { class: 'wl', 'data-live': card.id, 'data-state': 'open' });
    const n = (card.rows || []).length + (card.hidden || 0) + (card.more || 0);
    box.append(h('div', { class: 'wl-top' }, h('span', { class: 'wl-app', text: card.app }), h('span', { class: 'wl-count', text: t('wl.new', { n }) })));
    if (card.headline) box.append(h('p', { class: 'wl-head', text: card.headline }));
    if (card.summary) box.append(h('p', { class: 'wl-sum', text: card.summary }));
    const rows = (card.rows || []).filter((r) => !r.fold);
    const folded = (card.rows || []).length - rows.length;
    const list = h('ul', { class: 'wl-rows' });
    const hiddenRows = rows.slice(0, Math.max(0, rows.length - SHOW_ROWS));
    if (hiddenRows.length || card.more) list.append(h('li', { class: 'wl-fold' }, h('span', { text: t('wl.earlier', { n: hiddenRows.length + (card.more || 0) }) })));
    rows.slice(-SHOW_ROWS).forEach((r) => list.append(h('li', { class: 'wl-row', 'data-row': r.id }, h('span', { class: 'wl-time', text: clock(r.at) }), h('span', { class: 'wl-text', text: r.line }))));
    if (folded) list.append(h('li', { class: 'wl-fold', 'data-fold': 'promo' }, h('span', { text: t('wl.promos', { n: folded }) })));
    if (card.hidden) list.append(h('li', { class: 'wl-fold', 'data-fold': 'hidden' }, h('span', { text: t('wl.hidden', { n: card.hidden }) })));
    box.append(list);
    const acts = h('div', { class: 'wl-acts' });
    (card.buttons || []).filter((b) => BUTTONS.includes(b)).forEach((b) => acts.append(btn(box, b, t('wl.' + b), b === 'look' ? 'primary' : '')));
    box.append(acts);
    return box;
  }

  /** All the live cards of a chat. `refresh` re-reads the chat after a press. */
  function buildAll(botId, list, refresh) {
    return (Array.isArray(list) ? list : []).map((c) => build(botId, c, refresh));
  }

  /** The rules a watch learned, each with a switch: turning it off removes the rule, and the app wakes for that kind again. */
  function rulesBlock(w, changed) {
    const rules = Array.isArray(w && w.rules) ? w.rules : [];
    if (!rules.length) return null;
    const box = h('div', { class: 'lf-field wl-rules', 'data-rules': '' }, h('span', { class: 'lf-label', text: t('wl.rules') }));
    rules.forEach((r) => {
      const sw = h('button', { class: 'wl-switch', type: 'button', role: 'switch', 'aria-checked': 'true', 'aria-label': t('wl.rule_off', { kind: String(r.value) }), 'data-rule': r.id });
      sw.addEventListener('click', async () => {
        sw.disabled = true;
        try { await api('POST', `/api/watches/${enc(w.id)}`, { removeRules: [r.id] }); sw.setAttribute('aria-checked', 'false'); row.hidden = true; if (changed) changed(); } catch (e) { sw.disabled = false; if (!isAuth(e)) toast(errMsg(e, 'life.error_save')); }
      });
      const row = h('div', { class: 'wl-rule' }, h('span', { class: 'wl-rule-text', text: t('wl.rule', { kind: String(r.value) }) }), sw);
      box.append(row);
    });
    return box;
  }

  return { build, buildAll, rulesBlock };
}
