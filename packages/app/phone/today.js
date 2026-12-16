// The Today desk above the phone's chat list: one card per helper (what it looked after, what needs a tap), what finished today,
// and the day's close note. Plain DOM, every word through textContent. The cards only open the chat; the buttons live in the chat.

export function createToday(env) {
  const { h, t, api, go, S, face } = env;

  /** Fetches `/api/today` into `S.today` (only when the PC says Today is on). A failure keeps the last answer. */
  async function load() {
    if (!(S.me && S.me.today)) { S.today = null; return; }
    try { S.today = await api('GET', '/api/today'); } catch { /* the list still draws without it */ }
  }

  function card(tp) {
    const open = () => go(tp.team ? { name: 'room', id: tp.team } : { name: 'bot', id: tp.bot });
    const title = tp.area ? `${tp.area} · ${tp.name}` : tp.name;
    return h('button', { class: 'today-card', type: 'button', 'data-topic': tp.team || tp.bot, 'data-quiet': tp.quiet ? '1' : '0', onclick: open },
      tp.team ? null : h('span', { class: 'today-face', 'aria-hidden': 'true' }, face(tp.bot)),
      h('span', { class: 'today-main' },
        h('span', { class: 'today-name', text: title }),
        h('span', { class: 'today-line', text: tp.line || t(tp.quiet ? 'today.nothing' : 'today.waiting') })),
      tp.quiet ? h('span', { class: 'today-chip', text: t('today.quiet') }) : h('span', { class: 'today-count', 'aria-label': t('today.need', { n: tp.need }), text: String(tp.need) }));
  }

  /** The block for the top of the list, or null when Today is off or there is nothing to show. */
  function section() {
    const d = S.me && S.me.today ? S.today : null;
    if (!d || !Array.isArray(d.topics) || !d.topics.length) return null;
    const need = d.topics.reduce((n, x) => n + (x.need || 0), 0);
    const kids = [h('div', { class: 'today-head' }, h('h2', { text: t('today.title') }), need ? h('span', { class: 'today-need', text: t(need === 1 ? 'today.need_one' : 'today.need', { n: need }) }) : null)];
    kids.push(h('div', { class: 'today-cards' }, ...d.topics.map(card)));
    for (const r of d.done || []) {
      kids.push(h('div', { class: 'today-done' }, h('span', { class: 'today-stamp', text: t('today.done') }), h('span', { class: 'today-done-text', text: `${r.name}: ${r.text}` })));
    }
    const c = d.close;
    if (c && Array.isArray(c.lines) && c.lines.length) {
      kids.push(h('details', { class: 'today-close' },
        h('summary', { text: t(c.day === d.day ? 'today.close' : 'today.close_prev') }),
        h('ul', {}, ...c.lines.map((l) => h('li', { text: typeof l === 'string' ? l : t('today.l.' + l.k, l.a || {}) }))),
        c.summary ? h('p', { class: 'today-sum', text: c.summary }) : null));
    }
    return h('section', { class: 'today', 'data-today': '1' }, ...kids);
  }

  return { load, section };
}
