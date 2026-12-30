// @vitest-environment jsdom
// "What should I look after?": the picker's title, and the Shop card making the helper, then its notes page and its watch
// (only when their Labs switches are on). A switch that is off skips its step and the helper is still made.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeCompanionTransport } from '../../../lib/companion';
import { fakePotatoTransport } from '../../../lib/potato';
import { fakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import { fakeRoutinesTransport } from '../../../lib/potato-routines';
import type { StarterTransports } from '../../../lib/potato-starters';
import { StarterPicker } from './StarterPicker';

vi.mock('@tauri-apps/plugin-dialog', () => ({ save: vi.fn(), open: vi.fn() }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function setup() {
  const order: string[] = [];
  const companions = fakeCompanionTransport();
  const potato = fakePotatoTransport({ bots: [] });
  const create = companions.create.bind(companions);
  companions.create = async (input) => (order.push('create'), create(input));
  const addBot = potato.addBot.bind(potato);
  potato.addBot = async (id) => (order.push('addBot'), addBot(id));
  const life = { create: vi.fn(async (_bot: string, title: string) => void order.push(`life.create ${title}`)) };
  const watch = { save: vi.fn(async (w: { appName: string; package: string }) => void order.push(`watch.save ${w.appName}|${w.package}`)) };
  const transports: StarterTransports = { companions, potato, settings: fakeBotSettingsTransport(), routines: fakeRoutinesTransport(), life, watch };
  const onMade = vi.fn();
  return { order, life, watch, transports, onMade };
}

async function render(p: ReturnType<typeof setup>, labs: { lifeOn: boolean; watchOn: boolean }) {
  await act(async () => root.render(<StarterPicker transports={p.transports} onMade={p.onMade} onSetUpByHand={() => {}} onClose={() => {}} labs={labs} />));
}
const shop = () => host.querySelector<HTMLButtonElement>('article[data-starter="shop"] button.ck-potato-starter-make')!;
const pick = async () => {
  await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-starters-more')!.click());
  await act(async () => shop().click());
  await act(async () => host.querySelector<HTMLFormElement>('.ck-potato-name-step')!.requestSubmit());
  await act(async () => {});
};

describe('StarterPicker: What should I look after?', () => {
  it('asks the question, offers the four life starters, and keeps Set up by hand', async () => {
    await render(setup(), { lifeOn: true, watchOn: true });
    expect(host.querySelector('h2')?.textContent).toBe('What should I look after?');
    expect(host.textContent).toContain('Pick one. You can change it later.');
    await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-starters-more')!.click());
    for (const id of ['shop', 'school', 'money', 'friends']) expect(host.querySelector(`article[data-starter="${id}"]`), id).not.toBeNull();
    expect(host.textContent).toContain('Set up by hand');
  });

  it('Shop makes the helper, then its notes "Shop", then a watch for "Shopee Seller" with no app yet, and says what is left', async () => {
    const p = setup();
    await render(p, { lifeOn: true, watchOn: true });
    await pick();
    expect(p.order).toEqual(['create', 'addBot', 'life.create Shop', 'watch.save Shopee Seller|']);
    expect(p.watch.save).toHaveBeenCalledWith(expect.objectContaining({ id: '', appName: 'Shopee Seller', package: '' }));
    expect(p.watch.save.mock.calls[0]![0]).not.toHaveProperty('orders');
    expect(p.onMade).toHaveBeenCalledWith(expect.any(String), 'Open Watches in the Potato Android app once to finish. Its AI reads the text of those notifications.');
  });

  it('with both Labs switches off the helper is still made, and the two steps are skipped', async () => {
    const p = setup();
    await render(p, { lifeOn: false, watchOn: false });
    await pick();
    expect(p.order).toEqual(['create', 'addBot']);
    expect(p.life.create).not.toHaveBeenCalled();
    expect(p.watch.save).not.toHaveBeenCalled();
    expect(p.onMade).toHaveBeenCalledWith(expect.any(String), 'Its notes or watch were not set up. Turn them on in Labs, then add them in its panel.');
  });

  it('with only Life notes on, the notes are made and there is no phone line', async () => {
    const p = setup();
    await render(p, { lifeOn: true, watchOn: false });
    await pick();
    expect(p.order).toEqual(['create', 'addBot', 'life.create Shop']);
    expect(p.onMade).toHaveBeenCalledWith(expect.any(String), expect.stringContaining('were not set up'));
  });

  it('with the switches off, each life card says what it needs from Labs', async () => {
    await render(setup(), { lifeOn: false, watchOn: false });
    await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-starters-more')!.click());
    const note = (id: string) => host.querySelector(`article[data-starter="${id}"] .ck-potato-starter-note`)?.textContent;
    expect(note('shop')).toBe('Needs Notes and Watches in Labs');
    expect(note('money')).toBe('Needs Notes in Labs');
    expect(note('friends')).toBe('Needs Watches in Labs');
    expect(note('blank')).toBeUndefined();
  });

  it('with the switches on, no card asks for Labs', async () => {
    await render(setup(), { lifeOn: true, watchOn: true });
    await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-starters-more')!.click());
    expect(host.querySelectorAll('article')).toHaveLength(10);
    expect(host.querySelector('article')!.parentElement!.parentElement!.textContent).not.toContain('Needs Notes in Labs');
  });

  it('a failing notes or watch step does not fail the make: one helper, a soft note, no retry needed', async () => {
    const p = setup();
    p.life.create.mockRejectedValue(new Error('boom'));
    p.watch.save.mockRejectedValue(new Error('boom'));
    await render(p, { lifeOn: true, watchOn: true });
    await pick();
    expect(p.order.filter((x) => x === 'create')).toHaveLength(1);
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(p.onMade).toHaveBeenCalledWith(expect.any(String), expect.stringContaining('were not set up'));
  });
});
