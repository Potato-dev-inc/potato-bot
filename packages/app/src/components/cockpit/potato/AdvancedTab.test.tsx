// @vitest-environment jsdom
// The Advanced tab of the bot panel on the fake engine: the sections in order, the Model row, the instruction history with
// Restore, the tool switches (the computer one only with the sandbox on), Rename, Export chat, and Delete with the name typed.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { save } from '@tauri-apps/plugin-dialog';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeBotSettingsTransport, MODEL_CHANGED_EVENT, type FakeBotSettingsTransport } from '../../../lib/potato-botsettings';
import { AdvancedTab } from './AdvancedTab';
import { MemoryTab } from './MemoryTab';
import { buttonByText } from './test-helpers';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ save: vi.fn(async () => 'C:\\Users\\me\\Documents\\chat.md') }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  vi.mocked(save).mockClear();
  invoke.mockReset();
  invoke.mockImplementation(async (command: string) => {
    switch (command) {
      case 'potato_notify_get':
        return 'reply';
      case 'potato_open_work_list':
        return { items: [], helpers: [] };
      case 'potato_open_work_add':
        return { id: 'ow-00000001', text: 'Call Sam', done: false };
      case 'potato_memory_list':
        return [];
      default:
        throw new Error(`unexpected command ${command}`);
    }
  });
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

async function flush() {
  await act(async () => {});
}

async function mount(transport: FakeBotSettingsTransport, extra: Partial<Parameters<typeof AdvancedTab>[0]> = {}) {
  await act(async () => root.render(<AdvancedTab bot={{ id: 'fish', name: 'Fish' }} transport={transport} defaultBrain="deepseek" {...extra} />));
  await flush();
}

async function mountMemory() {
  await act(async () => root.render(<MemoryTab botId="fish" active />));
  await flush();
}

async function click(el: Element | null | undefined) {
  if (!el) throw new Error('nothing to click');
  await act(async () => (el as HTMLElement).click());
  await flush();
}

async function typeIn(el: HTMLInputElement | HTMLTextAreaElement, value: string) {
  const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  await act(async () => {
    Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(el, value);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await flush();
}

async function pick(select: HTMLSelectElement, value: string) {
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!.call(select, value);
    select.dispatchEvent(new Event('change', { bubbles: true }));
  });
  await flush();
}

const titles = () => [...host.querySelectorAll('.ck-potato-adv-title, .ck-potato-psec-title')].map((h) => h.textContent);
const textarea = () => host.querySelector<HTMLTextAreaElement>('textarea')!;
const switchNamed = (label: string) => {
  const row = [...host.querySelectorAll('.ck-potato-adv-switch-row')].find((r) => r.querySelector('.ck-potato-adv-switch-label')?.textContent === label);
  return row?.querySelector<HTMLButtonElement>('button[role="switch"]') ?? null;
};
const sheet = () => host.querySelector<HTMLElement>('[role="alertdialog"]');

describe('the Advanced tab', () => {
  it('shows its sections in four groups: Name, Instructions, Model; Tools to Always allowed; Notifications and Read replies aloud; then the bot', async () => {
    await mount(fakeBotSettingsTransport());
    expect(titles()).toEqual(['Name', 'Instructions', 'Model', 'Tools', 'Sites', 'When to ask', 'Always allowed', 'Notifications', 'Read replies aloud', 'Bot']);
    expect([...host.querySelectorAll('.ck-potato-adv-group')].map((h) => h.textContent)).toEqual(['About this helper', 'What it may do', 'Alerts and voice', 'This helper']);
  });

  it('reads Notifications for this bot from its own command; Memory and Open work live on the Memory tab', async () => {
    await mount(fakeBotSettingsTransport());
    expect(invoke).toHaveBeenCalledWith('potato_notify_get', { botId: 'fish' });
    expect(invoke).not.toHaveBeenCalledWith('potato_memory_list', expect.anything());
    await mountMemory();
    expect(invoke).toHaveBeenCalledWith('potato_open_work_list', { botId: 'fish' });
    expect(invoke).toHaveBeenCalledWith('potato_memory_list', { botId: 'fish' });
    expect(titles()).toEqual(['Memory', 'Open work']);
  });

  it('adds an open-work item through the add command with the bot id and the text', async () => {
    await mountMemory();
    await click(host.querySelector('button[aria-label="Add an item"]'));
    const input = host.querySelector<HTMLInputElement>('.ck-potato-add-input')!;
    await typeIn(input, 'Call Sam');
    await act(async () => {
      input.closest('form')!.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }));
    });
    await flush();
    expect(invoke).toHaveBeenCalledWith('potato_open_work_add', { botId: 'fish', text: 'Call Sam' });
  });

  it('chooses the bot brain, and "Use the default" goes back to the Settings brain', async () => {
    const transport = fakeBotSettingsTransport();
    await mount(transport);
    const select = host.querySelector<HTMLSelectElement>('select')!;
    expect(select.value).toBe('default');
    await pick(select, 'go');
    expect(transport.calls.find((c) => c.method === 'setBrain')!.args).toEqual(['fish', 'go']);
    await pick(host.querySelector<HTMLSelectElement>('select')!, 'default');
    expect(transport.calls.filter((c) => c.method === 'setBrain').at(-1)!.args).toEqual(['fish', null]);
  });

  it('lets a bot on the Go plan pick its own model, and "Use the default" goes back to the Settings model', async () => {
    const transport = fakeBotSettingsTransport();
    await mount(transport, { defaultBrain: 'go' });
    const select = host.querySelector<HTMLSelectElement>('select[aria-label="Go model"]')!;
    expect(select.value).toBe('');
    expect(select.options[0].textContent).toBe('Use the default (DeepSeek V4.1 Flash 1017)');
    expect([...select.options].map((o) => o.value)).toContain('glm-5.3');
    await pick(select, 'glm-5.3');
    expect(transport.calls.find((c) => c.method === 'setGoModel')!.args).toEqual(['fish', 'glm-5.3']);
    expect(host.querySelector<HTMLSelectElement>('select[aria-label="Go model"]')!.value).toBe('glm-5.3');
    await pick(host.querySelector<HTMLSelectElement>('select[aria-label="Go model"]')!, '');
    expect(transport.calls.filter((c) => c.method === 'setGoModel').at(-1)!.args).toEqual(['fish', null]);
  });

  it('shows no Go model choice for a bot on another brain', async () => {
    await mount(fakeBotSettingsTransport());
    expect(host.querySelector('select[aria-label="Go model"]')).toBeNull();
  });

  it('names the default brain in the first choice', async () => {
    await mount(fakeBotSettingsTransport(), { defaultBrain: 'go' });
    expect(host.querySelector('option')!.textContent).toBe('Use the default (OpenCode Go)');
  });

  it('turns the tool switches on and off, and shows the computer switch only with the sandbox on', async () => {
    const transport = fakeBotSettingsTransport({ sandboxOn: false });
    await mount(transport);
    expect(switchNamed('Computer')).toBeNull();
    expect(switchNamed('Local agents')!.getAttribute('aria-checked')).toBe('true');
    await click(switchNamed('Local agents'));
    expect(transport.calls.find((c) => c.method === 'setTools')!.args).toEqual(['fish', { helpers: false, computer: true, web: true }]);
    expect(switchNamed('Local agents')!.getAttribute('aria-checked')).toBe('false');
  });

  it('shows the computer switch when the sandbox is on', async () => {
    await mount(fakeBotSettingsTransport({ sandboxOn: true }));
    expect(switchNamed('Computer')).not.toBeNull();
    expect(switchNamed('Web reading')).not.toBeNull();
  });

  it('saves an instruction as a version, then restores an older one from the history', async () => {
    let clock = 1_000;
    const transport = fakeBotSettingsTransport({ now: () => clock });
    await mount(transport);
    const saveButton = buttonByText(host, 'Save')!;
    expect(saveButton.disabled).toBe(true);
    await typeIn(textarea(), 'Be brief.');
    expect(buttonByText(host, 'Save')!.disabled).toBe(false);
    await click(buttonByText(host, 'Save'));
    expect(transport.calls.find((c) => c.method === 'saveInstructions')!.args).toEqual(['fish', 'Be brief.']);
    expect(host.querySelector('[role="status"]')!.textContent).toBe('Saved.');

    clock += 10;
    await typeIn(textarea(), 'Be long and kind.');
    await click(buttonByText(host, 'Save'));
    await click(buttonByText(host, 'History'));
    const rows = [...host.querySelectorAll('.ck-potato-adv-version')];
    expect(rows).toHaveLength(2);
    expect(rows[0].querySelector('.ck-potato-adv-pill')!.textContent).toBe('In use');
    expect(rows[1].querySelector('.ck-potato-adv-version-text')!.textContent).toBe('Be brief.');
    await click(buttonByText(host, 'Restore'));
    expect(transport.calls.find((c) => c.method === 'restoreInstructions')!.args[0]).toBe('fish');
    expect(textarea().value).toBe('Be brief.');
    expect(host.querySelector('[role="status"]')!.textContent).toBe('Restored.');
    expect(host.querySelectorAll('.ck-potato-adv-version')).toHaveLength(3);
  });

  it('counts the characters near the limit and does not save over it', async () => {
    await mount(fakeBotSettingsTransport());
    await typeIn(textarea(), 'a'.repeat(4001));
    expect(host.querySelector('.ck-potato-adv-count')!.textContent).toBe('4001 / 4000');
    expect(buttonByText(host, 'Save')!.disabled).toBe(true);
  });

  it('shows a plain sentence when a save fails', async () => {
    await mount(fakeBotSettingsTransport({ fail: { saveInstructions: 'Could not save that.' } }));
    await typeIn(textarea(), 'Hello.');
    await click(buttonByText(host, 'Save'));
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('Could not save that.');
  });

  it('says why the tab could not load and offers Try again', async () => {
    const transport = fakeBotSettingsTransport({ fail: { options: 'The engine is not answering.' } });
    await mount(transport);
    expect(host.querySelector('[role="alert"]')!.textContent).toBe('The engine is not answering.');
    const before = transport.calls.filter((c) => c.method === 'options').length;
    await click(buttonByText(host, 'Try again'));
    expect(transport.calls.filter((c) => c.method === 'options').length).toBe(before + 1);
  });

  it('shows Saving… on the name button while the rename runs', async () => {
    const transport = fakeBotSettingsTransport();
    let release: () => void = () => {};
    transport.rename = () => new Promise<void>((resolve) => (release = resolve)) as never;
    await mount(transport);
    await typeIn(host.querySelector<HTMLInputElement>('input[aria-label="Bot name"]')!, 'Nimbus');
    await click(buttonByText(host, 'Save name'));
    expect(buttonByText(host, 'Saving…')).toBeTruthy();
    await act(async () => release());
    await flush();
    expect(buttonByText(host, 'Saving…')).toBeFalsy();
  });

  it('says Saved under the provider boxes after a changed Base URL is saved', async () => {
    await mount(fakeBotSettingsTransport({ options: { brain: 'custom' } }));
    const url = host.querySelector<HTMLInputElement>('input[aria-label="Provider base URL"]')!;
    await typeIn(url, 'https://openrouter.ai/api/v1');
    await act(async () => url.dispatchEvent(new FocusEvent('focusout', { bubbles: true })));
    await flush();
    expect(host.textContent).toContain('Saved');
  });

  it('renames the bot and tells the page to read it again', async () => {
    const transport = fakeBotSettingsTransport();
    const changed = vi.fn();
    await mount(transport, { onChanged: changed });
    const input = host.querySelector<HTMLInputElement>('input[aria-label="Bot name"]')!;
    expect(input.value).toBe('Fish');
    await typeIn(input, 'Nimbus');
    await click(buttonByText(host, 'Save name'));
    expect(transport.calls.find((c) => c.method === 'rename')!.args).toEqual(['fish', 'Nimbus']);
    expect(changed).toHaveBeenCalledTimes(1);
  });

  it('exports the chat through the save dialog and writes the file the engine kept', async () => {
    const transport = fakeBotSettingsTransport({ markdown: '# Chat with Fish' });
    await mount(transport);
    await click(buttonByText(host, 'Export chat'));
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ filters: [{ name: 'Markdown', extensions: ['md'] }] }));
    expect(transport.calls.find((c) => c.method === 'saveExport')!.args).toEqual(['tok-fake', 'C:\\Users\\me\\Documents\\chat.md']);
    expect(host.querySelector('[role="status"]')!.textContent).toContain('chat.md');
  });

  it('deletes only when the name is typed, then tells the page', async () => {
    const transport = fakeBotSettingsTransport({ name: 'Fish' });
    const changed = vi.fn();
    await mount(transport, { onChanged: changed });
    await click(buttonByText(host, 'Move to Recently deleted'));
    expect(sheet()).not.toBeNull();
    expect(sheet()!.querySelector('h2')!.textContent).toBe('Delete Fish?');
    const confirm = buttonByText(host, 'Delete')!;
    expect(confirm.disabled).toBe(true);
    await typeIn(sheet()!.querySelector('input[type="text"]')!, 'fis');
    expect(buttonByText(host, 'Delete')!.disabled).toBe(true);
    await typeIn(sheet()!.querySelector('input[type="text"]')!, 'Fish');
    await click(buttonByText(host, 'Delete'));
    expect(transport.calls.find((c) => c.method === 'remove')!.args).toEqual(['fish', 'Fish', false]);
    expect(changed).toHaveBeenCalledTimes(1);
    expect(sheet()).toBeNull();
  });

  it('deletes the companion too only when its box is ticked', async () => {
    const transport = fakeBotSettingsTransport({ name: 'Fish' });
    await mount(transport);
    await click(buttonByText(host, 'Move to Recently deleted'));
    const box = sheet()!.querySelector('input[type="checkbox"]') as HTMLInputElement;
    expect(box.checked).toBe(false);
    await click(box);
    await typeIn(sheet()!.querySelector('input[type="text"]')!, 'Fish');
    await click(buttonByText(host, 'Delete'));
    expect(transport.calls.find((c) => c.method === 'remove')!.args).toEqual(['fish', 'Fish', true]);
  });

  it('offers Undo in the toast after a delete', async () => {
    const transport = fakeBotSettingsTransport({ name: 'Fish' });
    const notify = vi.fn();
    await mount(transport, { onNotify: notify });
    await click(buttonByText(host, 'Move to Recently deleted'));
    await typeIn(sheet()!.querySelector('input[type="text"]')!, 'Fish');
    await click(buttonByText(host, 'Delete'));
    expect(notify).toHaveBeenCalledWith('Fish is in Recently deleted for 7 days.', expect.objectContaining({ label: 'Undo' }));
  });

  it('keeps the sheet open and says why when the delete is refused', async () => {
    const transport = fakeBotSettingsTransport({ name: 'Fish', fail: { remove: 'Could not delete the helper.' } });
    await mount(transport);
    await click(buttonByText(host, 'Move to Recently deleted'));
    await typeIn(sheet()!.querySelector('input[type="text"]')!, 'Fish');
    await click(buttonByText(host, 'Delete'));
    expect(sheet()).not.toBeNull();
    expect(sheet()!.querySelector('[role="alert"]')!.textContent).toBe('Could not delete the helper.');
  });

  it('shows the saved "When to ask" level checked, and picking Full saves it through setLevel', async () => {
    const transport = fakeBotSettingsTransport();
    await mount(transport);
    const radio = (value: string) => host.querySelector<HTMLInputElement>(`input[name="ck-ask-level"][value="${value}"]`)!;
    expect(radio('ask_when_risky').checked).toBe(true);
    expect(radio('full').checked).toBe(false);
    await click(radio('full'));
    expect(transport.calls.find((c) => c.method === 'setLevel')!.args).toEqual(['fish', 'full']);
    expect(radio('full').checked).toBe(true);
  });

  it('reads the settings again when the chat box model menu changes this bot', async () => {
    const t = fakeBotSettingsTransport({ options: { brain: 'go', goModel: 'glm-5.3' } });
    await mount(t);
    const reads = () => t.calls.filter((c) => c.method === 'options').length;
    const before = reads();
    await act(async () => {
      window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: 'other' }));
    });
    expect(reads()).toBe(before);
    await act(async () => {
      window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: 'fish' }));
    });
    expect(reads()).toBe(before + 1);
  });

  it('tells the chat box when a model is saved here', async () => {
    const t = fakeBotSettingsTransport({ options: { brain: 'go' } });
    await mount(t);
    const heard = vi.fn();
    window.addEventListener(MODEL_CHANGED_EVENT, heard);
    const select = [...host.querySelectorAll('select')].find((s) => [...s.options].some((o) => o.value === 'kimi-k3'))!;
    await act(async () => {
      const set = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value')!.set!;
      set.call(select, 'kimi-k3');
      select.dispatchEvent(new Event('change', { bubbles: true }));
    });
    window.removeEventListener(MODEL_CHANGED_EVENT, heard);
    expect(heard).toHaveBeenCalled();
  });
});
