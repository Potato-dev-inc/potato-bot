// @vitest-environment jsdom
// The starter picker: cards from the data, "Choose" then the name step runs the create, add, save and routine calls, Blank
// makes a plain bot, and a computer-needing card shows its note and the computer's set-up button.
import { fakeSandboxTransport, type SandboxTransport } from '../../../lib/potato-sandbox';
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeCompanionTransport } from '../../../lib/companion';
import { fakePotatoTransport } from '../../../lib/potato';
import { fakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import { fakeRoutinesTransport } from '../../../lib/potato-routines';
import { STARTERS, type StarterTransports } from '../../../lib/potato-starters';
import { fakeTemplatesTransport } from '../../../lib/potato-templates';
import { StarterPicker } from './StarterPicker';

vi.mock('@tauri-apps/plugin-dialog', () => ({ save: vi.fn(), open: vi.fn() }));
import { buttonByText } from './test-helpers';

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

function setup(over: { onSetUpComputer?: () => void; sandbox?: SandboxTransport } = {}) {
  const companions = fakeCompanionTransport();
  const potato = fakePotatoTransport({ bots: [] });
  const settings = fakeBotSettingsTransport();
  const routines = fakeRoutinesTransport();
  const transports: StarterTransports = { companions, potato, settings, routines };
  const spies = {
    create: vi.spyOn(companions, 'create'),
    addBot: vi.spyOn(potato, 'addBot'),
    saveInstructions: vi.spyOn(settings, 'saveInstructions'),
    setTools: vi.spyOn(settings, 'setTools'),
    routineCreate: vi.spyOn(routines, 'create'),
  };
  const onMade = vi.fn();
  const onSetUpByHand = vi.fn();
  const onClose = vi.fn();
  return { spies, onMade, onSetUpByHand, onClose, transports, ...over };
}

const click = async (el: Element | null | undefined) => {
  await act(async () => (el as HTMLElement).click());
  await act(async () => {});
};

const card = (id: string) => host.querySelector(`article[data-starter="${id}"]`);
const showAll = () => click(host.querySelector('.ck-potato-starters-more'));
const nameField = () => host.querySelector<HTMLInputElement>('#ck-potato-helper-name')!;
const typeName = async (value: string) => {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(nameField(), value);
  await act(async () => nameField().dispatchEvent(new Event('input', { bubbles: true })));
};
const make = async (id: string) => {
  await click(card(id)!.querySelector('button.ck-potato-starter-make'));
  await click(buttonByText(host, 'Create helper'));
};

async function render(props: ReturnType<typeof setup> & { taken?: string[]; thinks?: string | null }) {
  await act(async () =>
    root.render(
      <StarterPicker
        transports={props.transports}
        onMade={props.onMade}
        onSetUpByHand={props.onSetUpByHand}
        onClose={props.onClose}
        onSetUpComputer={props.onSetUpComputer}
        sandbox={props.sandbox}
        taken={props.taken}
        thinks={props.thinks}
      />,
    ),
  );
}

describe('StarterPicker', () => {
  it('shows the ready ones first and the rest by what they need; the title has the keyboard', async () => {
    await render(setup());
    expect(document.activeElement).toBe(host.querySelector('h2'));
    expect(host.querySelectorAll('article')).toHaveLength(3);
    await showAll();
    expect([...host.querySelectorAll('[data-group]')].map((g) => g.getAttribute('data-group'))).toEqual(['computer', 'labs', 'folder']);
    const cards = host.querySelectorAll('article.ck-potato-starter');
    expect(cards).toHaveLength(STARTERS.length);
    expect([...cards].map((c) => c.querySelector('h3')?.textContent).sort()).toEqual(STARTERS.map((s) => s.name).sort());
    expect(host.textContent).toContain(STARTERS[1].doing);
  });

  it('picking a card creates the companion with the template fields, adds the bot and makes its routine', async () => {
    const props = setup();
    await render(props);
    await make('inbox-helper');
    const inbox = STARTERS[0];
    expect(props.spies.create).toHaveBeenCalledWith(expect.objectContaining({ name: inbox.name, avatar: inbox.avatar, persona: 'plain' }));
    expect(props.spies.addBot).toHaveBeenCalledTimes(1);
    expect(props.spies.saveInstructions).toHaveBeenCalledWith(expect.any(String), inbox.instructions);
    expect(props.spies.routineCreate).toHaveBeenCalledWith(expect.any(String), expect.objectContaining({ title: inbox.routine?.title }));
    expect(props.onMade).toHaveBeenCalledTimes(1);
  });

  it('Blank creates a plain bot with no instructions, tools or routine', async () => {
    const props = setup();
    await render(props);
    await make('blank');
    expect(props.spies.create).toHaveBeenCalledWith(expect.objectContaining({ name: 'Plain helper' }));
    expect(props.spies.saveInstructions).not.toHaveBeenCalled();
    expect(props.spies.setTools).not.toHaveBeenCalled();
    expect(props.spies.routineCreate).not.toHaveBeenCalled();
    expect(props.onMade).toHaveBeenCalledTimes(1);
  });

  it('a computer-needing card shows its note and the computer set-up button', async () => {
    const onSetUpComputer = vi.fn();
    await render(setup({ onSetUpComputer }));
    await showAll();
    const research = host.querySelector('article[data-starter="research-buddy"]') as HTMLElement;
    expect(research.textContent).toContain("Needs the helper's computer");
    await act(async () => buttonByText(research, 'Set up the computer')!.click());
    expect(onSetUpComputer).toHaveBeenCalledTimes(1);
    const inbox = host.querySelector('article[data-starter="inbox-helper"]') as HTMLElement;
    expect(inbox.textContent).not.toContain("Needs the helper's computer");
  });

  it.each([
    ['not set up', { state: 'not_installed' as const }, "Needs the helper's computer", true],
    ['ready', { state: 'stopped' as const }, '', false],
    ['being set up', { state: 'installing' as const }, 'is being set up', false],
    ['set up but did not start', { state: 'failed' as const }, "Needs the helper's computer", false],
  ])('a computer that is %s: what the card says', async (_name, status, says, offers) => {
    await render(setup({ onSetUpComputer: vi.fn(), sandbox: fakeSandboxTransport({ status }) }));
    await showAll();
    const research = host.querySelector('article[data-starter="research-buddy"]') as HTMLElement;
    const note = research.querySelector('.ck-potato-starter-note');
    if (says) expect(note?.textContent).toContain(says);
    else expect(note).toBeNull();
    expect(!!buttonByText(research, 'Set up the computer')).toBe(offers);
  });

  it('the name step: what it thinks with, the typed name is used, a bad or used name says so', async () => {
    const props = setup();
    await render({ ...props, taken: ['Daily planner'], thinks: 'Claude (my plan)' });
    await click(card('daily-planner')!.querySelector('button'));
    expect(props.spies.create).not.toHaveBeenCalled();
    expect(host.textContent).toContain('Claude (my plan)');
    expect(nameField().value).toBe('Daily planner 2');
    expect(document.activeElement).toBe(nameField());
    for (const [typed, says] of [['  ', 'Give your helper a name.'], ['daily PLANNER', 'You already have a helper with that name.']]) {
      await typeName(typed);
      await click(buttonByText(host, 'Create helper'));
      expect(host.querySelector('[role="alert"]')?.textContent).toBe(says);
    }
    await typeName('  Momo  ');
    await click(buttonByText(host, 'Create helper'));
    expect(props.spies.create).toHaveBeenCalledWith(expect.objectContaining({ name: 'Momo' }));
    expect(props.onMade).toHaveBeenCalledTimes(1);
  });

  it('"Set up by hand" opens the old sheet path', async () => {
    const props = setup();
    await render(props);
    await act(async () => buttonByText(host, 'Set up by hand')!.click());
    expect(props.onSetUpByHand).toHaveBeenCalledTimes(1);
  });

  it('From a template: preview with flags, the seller words apart, a list of changes after "Fit it to me", and Install with the hash it saw', async () => {
    const props = setup();
    const { transport, calls } = fakeTemplatesTransport();
    await act(async () =>
      root.render(<StarterPicker transports={props.transports} onMade={props.onMade} onSetUpByHand={props.onSetUpByHand} onClose={props.onClose} templates={transport} thinkerBotId="nimbus" />),
    );
    await click(buttonByText(host, 'From a template…'));
    const type = async (el: HTMLInputElement, value: string) => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(el, value);
      await act(async () => el.dispatchEvent(new Event('input', { bubbles: true })));
    };
    await type(host.querySelector<HTMLInputElement>('input[aria-label="Template link or code"]')!, 'https://files.example.com/x.potato-template.txt#potato-sha256=abc');
    await click(buttonByText(host, 'Open'));
    expect(calls.some((c) => c.startsWith('open https://files.example.com/'))).toBe(true);
    const preview = host.querySelector('[data-testid="template-preview"]')!;
    expect(preview.textContent).toContain('Shop helper');
    expect(preview.textContent).toContain('Needs tap');
    expect(preview.textContent).toContain('New app watch');
    // The real app comes first (package and plain name); the seller's own label is only secondary text.
    const watch = host.querySelector('[data-testid="template-watch"]')!;
    expect(watch.textContent).toContain('com.shopee.seller');
    expect(watch.textContent).toContain('The seller calls it "Shopee Seller"');
    expect(preview.textContent).toContain('Starts by itself on: watch Shopee Seller');
    expect(preview.textContent).toContain('Limits: 20 runs a day');
    expect(preview.querySelector('.ck-tpl-says')?.textContent).toContain('The seller says (not checked by Potato)');
    expect(preview.querySelector('.ck-tpl-says')?.textContent).toContain('Be kind.');
    expect(props.spies.create).not.toHaveBeenCalled();
    await type(host.querySelector<HTMLInputElement>('input[aria-label="How should it be fitted to you?"]')!, 'I sell on Ruten');
    await click(buttonByText(host, 'Fit it to me'));
    expect(calls).toContain('adapt 1 nimbus I sell on Ruten');
    const change = host.querySelector('.ck-tpl-change')!;
    expect(change.textContent).toContain('new site seller.ruten.com.tw');
    expect(change.textContent).toContain('Needs your yes');
    expect(change.querySelector('pre')?.textContent).toContain('+ sites: seller.shopee.tw, seller.ruten.com.tw');
    // Each change that adds an ability needs its own tick.
    expect(buttonByText(host, 'Approve and install')!.disabled).toBe(true);
    await click(change.querySelector('input[type="checkbox"]'));
    await click(buttonByText(host, 'Approve and install'));
    expect(props.spies.create.mock.calls[0]![0]).toMatchObject({ autoStart: false });
    expect(props.spies.create).toHaveBeenCalledOnce();
    expect(calls.find((c) => c.startsWith('install'))).toMatch(/^install 1 true h-adapt yes=1 /);
    expect(host.textContent).toContain('Helper made, paused. Do a practice run before switching on.');
  });

  it('a locked pack shows only its header and a key field; a wrong key says so; the right key shows the full preview with its flags', async () => {
    const props = setup();
    const head = { id: 'shop-helper', version: 1, name: 'Shop helper', about: 'Hello from the seller.', language: 'en', seller: 'Fake Seller' };
    const { transport, calls } = fakeTemplatesTransport({ locked: head });
    await act(async () =>
      root.render(<StarterPicker transports={props.transports} onMade={props.onMade} onSetUpByHand={props.onSetUpByHand} onClose={props.onClose} templates={transport} thinkerBotId="nimbus" />),
    );
    await click(buttonByText(host, 'From a template…'));
    const type = async (el: HTMLInputElement, value: string) => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(el, value);
      await act(async () => el.dispatchEvent(new Event('input', { bubbles: true })));
    };
    await type(host.querySelector<HTMLInputElement>('input[aria-label="Template link or code"]')!, 'https://files.example.com/x.potato-template.txt#potato-sha256=abc');
    await click(buttonByText(host, 'Open'));
    // Header only: name, seller with the "not checked" note, Locked, the key field. No steps, no preview.
    const lockedView = host.querySelector('[data-testid="template-locked"]')!;
    expect(lockedView.textContent).toContain('Shop helper');
    expect(lockedView.textContent).toContain('Locked');
    expect(lockedView.textContent).toContain('Fake Seller');
    expect(lockedView.textContent).toContain('Seller name is not checked by Potato');
    expect(host.querySelector('[data-testid="template-preview"]')).toBeNull();
    expect(host.textContent).not.toContain('Send reply');
    expect(buttonByText(host, 'Unlock')!.disabled).toBe(true);
    // A wrong key: a plain error, still no preview.
    const field = host.querySelector<HTMLInputElement>('input[aria-label="Key from the seller"]')!;
    await type(field, 'POTATO-AAAA-BBBB-CCCC');
    await click(buttonByText(host, 'Unlock'));
    expect(host.querySelector('[role="alert"]')?.textContent).toContain('That key is not right.');
    expect(host.querySelector('[data-testid="template-preview"]')).toBeNull();
    // The right key: the same full preview as a free template (every step, its flags), and Install is possible.
    await type(host.querySelector<HTMLInputElement>('input[aria-label="Key from the seller"]')!, 'potato-test-0000-0000');
    await click(buttonByText(host, 'Unlock'));
    expect(calls.filter((c) => c.startsWith('unlock 1'))).toHaveLength(2);
    const preview = host.querySelector('[data-testid="template-preview"]')!;
    expect(preview.textContent).toContain('Send reply');
    expect(preview.textContent).toContain('Needs tap');
    expect(preview.textContent).toContain('New app watch');
    expect(host.querySelector('[data-testid="template-locked"]')).toBeNull();
    expect(buttonByText(host, 'Install')!.disabled).toBe(false);
  });
});
