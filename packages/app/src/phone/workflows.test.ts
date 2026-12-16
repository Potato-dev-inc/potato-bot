// @vitest-environment jsdom
// The phone's workflow screens: the run list, and one run whose Send card shows the real text and answers through the card route.
import { describe, expect, it, vi } from 'vitest';
// @ts-ignore -- plain JS module
import { createWorkflows } from '../../phone/workflows.js';
// @ts-ignore -- plain JS module
import { en } from '../../phone/i18n.js';

function h(tag: string, props: Record<string, unknown> | null, ...kids: unknown[]) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props ?? {})) {
    if (v == null || v === false) continue;
    if (k === 'text') el.textContent = String(v);
    else if (k.startsWith('on') && typeof v === 'function') el.addEventListener(k.slice(2), v as EventListener);
    else el.setAttribute(k, String(v));
  }
  for (const kid of kids.flat()) if (kid) el.append(kid as Node);
  return el;
}
const t = (k: string, vars: Record<string, unknown> = {}) => String((en as Record<string, string>)[k] ?? k).replace(/\{(\w+)\}/g, (_, n) => String(vars[n]));
const run = { id: 'r-1', name: 'New order', state: 'needs you', cost: { cents: 3 }, steps: [{ node: 'What is it', label: 'Question' }], next: ['Wait'], current: { node: 'Send reply', card: { id: 'card-1', text: 'It arrives Thursday.', choices: ['Send', 'Not now'], kind: 'send' } } };

function make(caps: string[]) {
  const calls: string[] = [];
  const api = vi.fn(async (method: string, path: string, body?: unknown) => {
    calls.push(`${method} ${path} ${body ? JSON.stringify(body) : ''}`.trim());
    return path.endsWith('/runs') ? { runs: [run] } : run;
  });
  const go = vi.fn();
  const w = createWorkflows({ h, t, api, toast: vi.fn(), S: { me: { caps } }, go, backBtn: () => h('span', null), topbar: (...k: unknown[]) => h('header', null, ...k), connEl: () => h('span', null), spinBox: () => h('span', null), isAuth: () => false, errMsg: () => 'err' });
  return { w, calls, go };
}
const flush = () => new Promise((r) => setTimeout(r, 0));

describe('workflow screens on the phone', () => {
  it('lists the runs and opens one', async () => {
    const { w, go } = make(['watch']);
    const v = w.buildRuns('nimbus');
    await flush();
    expect(v.el.textContent).toContain('New order');
    expect(v.el.textContent).toContain('Needs you');
    (v.el.querySelector('[data-run="r-1"]') as HTMLElement).click();
    expect(go).toHaveBeenCalledWith({ name: 'run', id: 'nimbus', run: 'r-1' });
  });

  it('shows the real text on the gate and Send posts the choice to the card route', async () => {
    const { w, calls } = make(['watch', 'answer', 'control']);
    const v = w.buildRun('nimbus', 'r-1');
    await flush();
    expect(v.el.querySelector('[data-gate="send"]')?.textContent).toContain('It arrives Thursday.');
    (v.el.querySelector('[data-choice="0"]') as HTMLElement).click();
    await flush();
    expect(calls).toContain('POST /api/bots/nimbus/cards/card-1/answer {"answer":"0"}');
  });

  it('a phone that may only watch cannot tap the gate or stop the run', async () => {
    const { w } = make(['watch']);
    const v = w.buildRun('nimbus', 'r-1');
    await flush();
    expect((v.el.querySelector('[data-choice="0"]') as HTMLButtonElement).disabled).toBe(true);
    expect((v.el.querySelector('[data-act="stop-run"]') as HTMLButtonElement).disabled).toBe(true);
  });
});
