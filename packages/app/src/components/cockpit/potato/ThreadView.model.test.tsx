// @vitest-environment jsdom
// The model menu in the helper chat's message box: Go models, the agent, the agent's own models; none in a group chat.
import { act, type ComponentProps } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakePotatoTransport, type PotatoSettings } from '../../../lib/potato';
import { fakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import { Composer } from './Composer';
import { ThreadView } from './ThreadView';
import { ComposerModelMenu } from './ComposerModelMenu';
import { bot } from './test-helpers';
import { takeAgentStart } from '../../../lib/potato-agent-choice';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  window.localStorage.clear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const SETTINGS: PotatoSettings = { v: 1, brain: 'deepseek', defaultPersona: 'fish', dailyLimitCents: 50 };
const flush = () => act(async () => { await new Promise((r) => setTimeout(r, 0)); });
const click = (el: Element) => act(() => { el.dispatchEvent(new MouseEvent('click', { bubbles: true })); });
const row = (name: string) => [...host.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find((r) => r.textContent?.startsWith(name))!;

describe('the composer model menu', () => {
  it('switches to a Go model, then Claude, then a Claude model, and tells the page each time', async () => {
    const settings = fakeBotSettingsTransport({ options: { brain: 'go', acpAgents: [{ id: 'claude', label: 'Claude', setupDone: true }] } });
    const models = vi.fn(async () => ({ agent: 'claude', models: [{ value: 'opus', name: 'Opus', size: 'large' as const }, { value: 'sonnet', name: 'Sonnet', size: 'medium' as const }], current: 'sonnet' }));
    const saveBotModel = vi.fn(async () => {});
    const onChanged = vi.fn();
    const transport = fakePotatoTransport({ bots: [bot()] });
    act(() => root.render(<ThreadView bot={bot()} messages={[]} settings={SETTINGS} avatar="mochi" agentLabel="Claude" transport={transport} onOpenSettings={() => {}} onNotify={() => {}} onChanged={onChanged} botSettingsTransport={settings} acpModelsApi={{ models, saveBotModel }} />));
    await flush();
    const button = host.querySelector<HTMLButtonElement>('.ck-potato-model-btn')!;
    expect(button.textContent).toContain('DeepSeek V4.1 Flash');
    click(button);
    expect(host.querySelector('[role="menu"]')).not.toBeNull();
    click(row('GLM-5.3 Flash'));
    await flush();
    expect(settings.calls.some((c) => c.method === 'setGoModel' && c.args[1] === 'glm-5.3-flash')).toBe(true);
    click(host.querySelector('.ck-potato-model-btn')!);
    await flush();
    click(row('Claude'));
    await flush();
    expect(settings.calls.some((c) => c.method === 'setAcpBrain' && c.args[1] === 'claude')).toBe(true);
    expect(host.querySelector('.ck-potato-model-btn')!.textContent).toContain('Claude');
    click(host.querySelector('.ck-potato-model-btn')!);
    await flush();
    click(row('Opus'));
    await flush();
    expect(saveBotModel).toHaveBeenCalledWith(bot().id, 'claude', 'opus');
    expect(onChanged).toHaveBeenCalledTimes(3);
    expect(host.textContent).not.toContain('Now using');
  });

  const mount = (settings: ReturnType<typeof fakeBotSettingsTransport>, over: Partial<ComponentProps<typeof ThreadView>> = {}) => {
    const props = { bot: bot(), messages: [], settings: SETTINGS, avatar: 'mochi', agentLabel: 'Claude', transport: fakePotatoTransport({ bots: [bot()] }), onOpenSettings: () => {}, onNotify: () => {}, onChanged: () => {}, botSettingsTransport: settings, ...over } as ComponentProps<typeof ThreadView>;
    act(() => root.render(<ThreadView {...props} />));
    return props;
  };

  it('picking "Open in a terminal" asks the page to start the helper\'s agent', async () => {
    mount(fakeBotSettingsTransport());
    await flush();
    expect(takeAgentStart(bot().id)).toBe(false);
    click(host.querySelector('.ck-potato-model-btn')!);
    click(row('Open in a terminal'));
    await flush();
    expect(takeAgentStart(bot().id)).toBe(true);
  });

  it('opens the bot Advanced tab (the panel), not the app Settings, from a row that needs set up', async () => {
    const panelOpen = vi.fn();
    const appOpen = vi.fn();
    mount(fakeBotSettingsTransport(), { onOpenSettings: appOpen, panel: { open: false, onToggle: () => {}, onOpenSettings: panelOpen } as never });
    await flush();
    click(host.querySelector('.ck-potato-model-btn')!);
    click(row('API provider'));
    expect(panelOpen).toHaveBeenCalledTimes(1);
    expect(appOpen).not.toHaveBeenCalled();
  });

  it('reads the choices again when the page reads the bot again (the label never goes stale)', async () => {
    const settings = fakeBotSettingsTransport({ options: { brain: 'go', goModel: 'glm-5.3' } });
    const props = mount(settings);
    await flush();
    expect(host.querySelector('.ck-potato-model-btn')!.textContent).toContain('GLM-5.3');
    await settings.setGoModel('b', 'glm-5.3'); // changed in the Advanced tab
    act(() => root.render(<ThreadView {...props} bot={bot()} />));
    await flush();
    expect(host.querySelector('.ck-potato-model-btn')!.textContent).toContain('GLM-5.3');
  });

  it('waits while the bot answers, with a tooltip, so a pick cannot stop the answer', async () => {
    mount(fakeBotSettingsTransport(), { bot: bot({ typing: true }) });
    await flush();
    const button = host.querySelector<HTMLButtonElement>('.ck-potato-model-btn')!;
    expect(button.disabled).toBe(true);
    expect(button.title).toBe('Wait for it to finish');
  });

  it('moves focus into the menu, back to the button after a pick or Esc, and closes on Tab', async () => {
    mount(fakeBotSettingsTransport());
    await flush();
    const button = host.querySelector<HTMLButtonElement>('.ck-potato-model-btn')!;
    const key = (el: Element, k: string) => act(() => { el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); });
    click(button);
    expect(document.activeElement?.getAttribute('role')).toBe('combobox');
    key(document.activeElement!, 'ArrowDown');
    expect(document.activeElement?.getAttribute('role')).toBe('menuitemradio');
    key(document.activeElement!, 'ArrowDown');
    expect(document.activeElement?.textContent).toContain('DeepSeek');
    key(document.activeElement!, 'Escape');
    expect(host.querySelector('[role="menu"]')).toBeNull();
    expect(document.activeElement).toBe(button);
    click(button);
    key(document.activeElement!, 'Tab');
    expect(host.querySelector('[role="menu"]')).toBeNull();
    expect(document.activeElement).toBe(button);
    click(button);
    click(row('DeepSeek'));
    await flush();
    expect(document.activeElement).toBe(button);
  });

  const search = () => host.querySelector<HTMLInputElement>('.ck-potato-model-search')!;
  const type = (value: string) => {
    act(() => {
      const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!;
      set.call(search(), value);
      search().dispatchEvent(new Event('input', { bubbles: true }));
    });
  };
  const keyOn = (el: Element, k: string) => act(() => { el.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); });
  const names = () => [...host.querySelectorAll('[role="menuitemradio"]')].map((r) => r.textContent ?? '');

  it('has a search box that takes the focus, filters every group by label or hint, and hides empty groups', async () => {
    const agents = [{ id: 'claude', label: 'Claude', setupDone: true }];
    const models = async () => ({ agent: 'claude', models: [{ value: 'opus', name: 'Opus', size: 'large' as const }, { value: 'sonnet', name: 'Sonnet', size: 'medium' as const }], current: 'sonnet' });
    mount(fakeBotSettingsTransport({ options: { brain: 'acp', acpBrain: 'claude', acpAgents: agents } }), { acpModelsApi: { models, saveBotModel: async () => {} } });
    await flush();
    click(host.querySelector('.ck-potato-model-btn')!);
    expect(document.activeElement).toBe(search());
    expect(search().placeholder).toBe('Search models');
    expect(search().getAttribute('aria-controls')).toBe(host.querySelector('[role="menu"]')!.id);
    type('SON');
    expect(names()).toEqual(['Sonnet']);
    expect(host.querySelectorAll('[role="menu"] [role="group"]').length).toBe(1);
    type('deep');
    expect(names().every((n) => /deep/i.test(n))).toBe(true);
    expect(names().length).toBeGreaterThan(1); // DeepSeek and the Go DeepSeek models
    type('set it up');
    expect(names().some((n) => n.startsWith('API provider'))).toBe(true); // the hint matches
  });

  it('says "No models found" when nothing matches', async () => {
    mount(fakeBotSettingsTransport());
    await flush();
    click(host.querySelector('.ck-potato-model-btn')!);
    type('zzzz');
    expect(names()).toEqual([]);
    expect(host.textContent).toContain('No models found');
  });

  it('Enter picks the first match, Arrow Down goes into the list, Esc clears then closes, and reopening resets', async () => {
    const settings = fakeBotSettingsTransport();
    mount(settings);
    await flush();
    const button = host.querySelector<HTMLButtonElement>('.ck-potato-model-btn')!;
    click(button);
    type('glm-5.3');
    keyOn(search(), 'Enter');
    await flush();
    expect(settings.calls.filter((c) => c.method !== 'options').map((c) => [c.method, ...c.args])).toEqual([['setBrain', 'fish', 'go'], ['setGoModel', 'fish', 'glm-5.3']]);
    click(button);
    type('deep');
    keyOn(search(), 'ArrowDown');
    expect(document.activeElement?.getAttribute('role')).toBe('menuitemradio');
    expect(document.activeElement?.textContent).toMatch(/deep/i);
    type('x');
    keyOn(search(), 'Escape');
    expect(search().value).toBe('');
    expect(host.querySelector('[role="menu"]')).not.toBeNull();
    keyOn(search(), 'Escape');
    expect(host.querySelector('[role="menu"]')).toBeNull();
    click(button);
    expect(search().value).toBe('');
  });

  it('tells the page and an open Advanced tab when it changes the bot', async () => {
    const heard = vi.fn();
    window.addEventListener('pm:potato-model-changed', heard);
    mount(fakeBotSettingsTransport());
    await flush();
    click(host.querySelector('.ck-potato-model-btn')!);
    click(row('DeepSeek'));
    await flush();
    window.removeEventListener('pm:potato-model-changed', heard);
    expect(heard).toHaveBeenCalledTimes(1);
  });

  it('names "Default (DeepSeek)" apart from the explicit DeepSeek row', async () => {
    const settings = fakeBotSettingsTransport();
    mount(settings);
    await flush();
    const label = () => host.querySelector('.ck-potato-model-btn')!.textContent;
    expect(label()).toContain('Default (DeepSeek)');
    click(host.querySelector('.ck-potato-model-btn')!);
    click([...host.querySelectorAll<HTMLElement>('[role="menuitemradio"]')].find((r) => r.textContent === 'DeepSeek')!);
    await flush();
    expect(label()).toBe('DeepSeek');
  });

  it('keeps the model menu on the terminal agent placeholder, so the person can switch back', async () => {
    const settings = fakeBotSettingsTransport({ options: { brain: 'agents' } });
    mount(settings, { bot: bot({ brainState: 'agents' }) });
    await flush();
    expect(host.querySelector('textarea')).toBeNull();
    const button = host.querySelector<HTMLButtonElement>('.ck-potato-model-btn')!;
    expect(button.textContent).toContain('Agent on this PC');
    click(button);
    expect(host.querySelector('.ck-potato-model-menu--down')).not.toBeNull();
    click(row('DeepSeek'));
    await flush();
    expect(settings.calls.some((c) => c.method === 'setBrain' && c.args[1] === 'deepseek')).toBe(true);
  });

  it('updates the button when the model changes outside the menu (the Advanced tab, the placeholder menu)', async () => {
    const settings = fakeBotSettingsTransport({ options: { brain: 'go', goModel: 'glm-5.3' } });
    mount(settings);
    await flush();
    const label = () => host.querySelector('.ck-potato-model-btn')!.textContent;
    expect(label()).toContain('GLM-5.3');
    await settings.setGoModel('fish', 'kimi-k3'); // saved elsewhere
    expect(label()).toContain('GLM-5.3'); // nothing said yet
    act(() => {
      window.dispatchEvent(new CustomEvent('pm:potato-model-changed', { detail: 'other' }));
    });
    await flush();
    expect(label()).toContain('GLM-5.3'); // another bot
    act(() => {
      window.dispatchEvent(new CustomEvent('pm:potato-model-changed', { detail: 'fish' }));
    });
    await flush();
    expect(label()).toContain('Kimi K3');
  });

  it('returns from the TUI placeholder to a Go model with the right label', async () => {
    const settings = fakeBotSettingsTransport({ options: { brain: 'agents', goModel: 'glm-5.3' } });
    const props = mount(settings, { bot: bot({ brainState: 'agents' }) });
    await flush();
    click(host.querySelector('.ck-potato-model-btn')!);
    click(row('Kimi K3'));
    await flush();
    act(() => root.render(<ThreadView {...props} bot={bot({ brainState: 'ready' })} />));
    await flush();
    expect(host.querySelector('textarea')).not.toBeNull();
    expect(host.querySelector('.ck-potato-model-btn')!.textContent).toContain('Kimi K3');
  });

  it('is not in a group chat (a box with onSend)', async () => {
    const menu = <ComposerModelMenu botId="b" defaultBrain="deepseek" defaultGoModel="" transport={fakeBotSettingsTransport()} onChanged={() => {}} onNotify={() => {}} />;
    act(() => root.render(<Composer bot={bot()} transport={fakePotatoTransport({ bots: [bot()] })} onChanged={() => {}} onNotify={() => {}} onSend={async () => {}} modelMenu={menu} />));
    await flush();
    expect(host.querySelector('.ck-potato-model-btn')).toBeNull();
  });
});
