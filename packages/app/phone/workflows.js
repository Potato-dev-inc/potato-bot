// Phone screens for live workflows (Labs): a bot's runs, and one run with its open gate. Plain DOM, text only through textContent.
// A gate (Send / Ask card) is answered through the ordinary card route, so the phone needs the same ability as for any card.
const enc = encodeURIComponent;

export function createWorkflows(env) {
  const { h, t, api, toast, S, go, backBtn, topbar, connEl, spinBox, isAuth, errMsg } = env;
  const can = (cap) => !!(S.me && Array.isArray(S.me.caps) && S.me.caps.includes(cap));
  const bar = (back, title) => topbar(backBtn(back), h('div', { class: 'bar-title' }, h('h1', { text: title }), h('div', { class: 'sub-line' }, connEl())), h('div', { class: 'bar-actions' }));
  const stateWord = (s) => t('wf.state.' + String(s).replace(/ /g, '_'));

  function buildRuns(bot) {
    const scroll = h('div', { class: 'scroll lf-scroll' }, spinBox(t('common.loading')));
    const el = h('section', { class: 'screen chat life', 'data-screen': 'runs' }, bar({ name: 'bot', id: bot }, t('wf.runs')), scroll);
    const v = { el, reload: load };
    async function load() {
      try {
        const d = await api('GET', `/api/bots/${enc(bot)}/runs`);
        const runs = (d && d.runs) || [];
        scroll.replaceChildren(...(runs.length ? runs.map((r) => h('button', { class: 'list-row', type: 'button', 'data-run': r.id, onclick: () => go({ name: 'run', id: bot, run: r.id }) },
          h('span', { class: 'row-main' }, h('span', { class: 'row-title', text: r.name }), h('span', { class: 'row-sub', text: `${stateWord(r.state)}${r.current ? ' · ' + r.current.node : ''}` })))) : [h('p', { class: 'empty', text: t('wf.none') })]));
      } catch (e) { if (!isAuth(e)) scroll.replaceChildren(h('p', { class: 'empty', text: errMsg(e, 'wf.error') })); }
    }
    load();
    return v;
  }

  function buildRun(bot, run) {
    const scroll = h('div', { class: 'scroll lf-scroll' }, spinBox(t('common.loading')));
    const el = h('section', { class: 'screen chat life', 'data-screen': 'run' }, bar({ name: 'runs', id: bot }, t('wf.run')), scroll);
    const v = { el, reload: load };
    async function act(fn) { try { await fn(); await load(); } catch (e) { if (!isAuth(e)) toast(errMsg(e, 'wf.error')); } }
    async function load() {
      let r;
      try { r = await api('GET', `/api/bots/${enc(bot)}/runs/${enc(run)}`); } catch (e) { if (!isAuth(e)) scroll.replaceChildren(h('p', { class: 'empty', text: errMsg(e, 'wf.error') })); return; }
      const kids = [h('h2', { text: r.name }), h('p', { class: 'row-sub', text: `${stateWord(r.state)} · ${r.cost.cents}¢` })];
      const card = r.current && r.current.card;
      if (card) {
        // The real text of the message, exactly as it would be sent. Only a tap here (or on the PC) moves the run.
        kids.push(h('div', { class: 'lf-note', 'data-gate': card.kind }, h('p', { text: card.text }),
          h('div', { class: 'row' }, ...card.choices.map((c, i) => h('button', { class: i === 0 ? 'btn primary' : 'btn', type: 'button', 'data-choice': String(i), disabled: !can('answer') || null,
            onclick: () => act(() => api('POST', `/api/bots/${enc(bot)}/cards/${enc(card.id)}/answer`, { answer: String(i) })), text: c })))));
      }
      if (r.steps.length) kids.push(h('ol', { class: 'lf-steps' }, ...r.steps.map((s) => h('li', { text: `${s.node} → ${s.label}` }))));
      if (r.current) kids.push(h('p', { class: 'row-sub', text: t('wf.now', { node: r.current.node }) }));
      if (r.next && r.next.length) kids.push(h('p', { class: 'row-sub', text: t('wf.next', { nodes: r.next.join(', ') }) }));
      if (r.current) kids.push(h('button', { class: 'btn', type: 'button', 'data-act': 'stop-run', disabled: !can('control') || null, onclick: () => act(() => api('POST', `/api/bots/${enc(bot)}/runs/${enc(run)}/stop`, {})), text: t('wf.stop') }));
      scroll.replaceChildren(...kids);
    }
    load();
    return v;
  }

  return { buildRuns, buildRun };
}
