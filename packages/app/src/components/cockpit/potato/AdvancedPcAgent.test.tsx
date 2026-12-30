// @vitest-environment jsdom
// An agent on this PC in the Model row: the warning words are shown, there is no set up, and the menu row can be pressed.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakeBotSettingsTransport, modelMenuItems } from '../../../lib/potato-botsettings';
import { AdvancedTab } from './AdvancedTab';
import { BrainStateCard } from './BrainStateCard';
import { ComposerModelMenu } from './ComposerModelMenu';
import { setLocalePref } from '../../../lib/i18n';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => []) }));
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

const agy = { id: 'agy', label: 'Agy', setupDone: true, onPc: true };

describe('agent on this PC', () => {
  it('shows the warning where it is picked and asks for no set up', async () => {
    const transport = fakeBotSettingsTransport({ options: { brain: 'acp', acpBrain: 'agy', acpAgents: [agy] } });
    await act(async () => root.render(<AdvancedTab bot={{ id: 'fish', name: 'Fish' }} transport={transport} defaultBrain="deepseek" />));
    await act(async () => {});
    expect(host.textContent).toContain('Its own tools are off');
    expect(host.textContent).toContain('without one it can only talk');
    expect(host.textContent).toContain('your own Agy plan');
    expect(host.textContent).not.toContain("inside the bot's computer and can use only");
    expect(host.textContent).not.toContain('Set up in its computer');
  });

  it('is a row that can be pressed when found, and says so when not', async () => {
    const options = await fakeBotSettingsTransport({ options: { acpAgents: [agy] } }).options('fish');
    expect(modelMenuItems(options, 'deepseek').find((i) => i.id === 'agent:agy')).toMatchObject({ disabled: false, hint: 'On this PC' });
    options.acpAgents = [{ ...agy, setupDone: false }];
    expect(modelMenuItems(options, 'deepseek').find((i) => i.id === 'agent:agy')).toMatchObject({ disabled: true, hint: 'Not found on this PC' });
  });
});

describe('an agent on this PC, small things', () => {
  it('has no tool switches', async () => {
    const transport = fakeBotSettingsTransport({ options: { brain: 'acp', acpBrain: 'agy', acpAgents: [agy] } });
    await act(async () => root.render(<AdvancedTab bot={{ id: 'fish', name: 'Fish', pcAgent: 'Agy' }} transport={transport} defaultBrain="deepseek" />));
    expect(host.querySelector('#ck-adv-tools')).toBeNull();
    await act(async () => root.render(<AdvancedTab bot={{ id: 'fish', name: 'Fish' }} transport={transport} defaultBrain="deepseek" />));
    expect(host.querySelector('#ck-adv-tools')).not.toBeNull();
  });

  it('has one switch for outside text, off at first, only with a computer', async () => {
    const transport = fakeBotSettingsTransport({ options: { brain: 'acp', acpBrain: 'agy', acpAgents: [agy] } });
    const tab = (key: string, t = transport) => <AdvancedTab key={key} bot={{ id: 'fish', name: 'Fish', pcAgent: 'Agy' }} transport={t} defaultBrain="deepseek" />;
    await act(async () => root.render(tab('a')));
    await act(async () => {});
    const toggle = () => host.querySelector<HTMLButtonElement>('button[aria-labelledby="ck-adv-pc-tools"]');
    expect(toggle()!.getAttribute('aria-checked')).toBe('false');
    expect(host.textContent).toContain('tries to trick the agent');
    expect(host.textContent).toContain('send this chat or the bot\'s files out');
    await act(async () => toggle()!.click());
    expect(toggle()!.getAttribute('aria-checked')).toBe('true');
    expect(transport.calls.filter((c) => c.method === 'setPcOutsideTools')).toEqual([{ method: 'setPcOutsideTools', args: ['fish', true] }]);
    await act(async () => root.render(tab('b', fakeBotSettingsTransport({ sandboxOn: false }))));
    expect(toggle()).toBeNull();
  });

  it('says on the card why an agent on this PC is not used, in both languages', async () => {
    const why = 'Agy is off until the app restarts, because it used a tool that should have been refused.';
    const card = () => <BrainStateCard name="Fish" state="needs_agent" lastError={null} limitCents={0} onStart={async () => {}} blocked={why} />;
    await act(async () => root.render(card()));
    expect(host.textContent).toContain('off until the app restarts');
    expect(host.textContent).not.toContain('not ready yet');
    setLocalePref('zh-TW');
    await act(async () => root.render(<div key="zh">{card()}</div>));
    expect(host.textContent).not.toContain('off until the app restarts');
    setLocalePref('en');
  });

  it('keeps the check on the row line, before the hint', async () => {
    const transport = fakeBotSettingsTransport({ options: { brain: 'acp', acpBrain: 'agy', acpAgents: [agy] } });
    await act(async () => root.render(<ComposerModelMenu botId="fish" defaultBrain="deepseek" defaultGoModel="" transport={transport} onChanged={() => {}} onNotify={() => {}} />));
    await act(async () => host.querySelector<HTMLButtonElement>('.ck-potato-model-btn')!.click());
    const row = host.querySelector('[aria-checked="true"]')!;
    expect([...row.children].map((c) => c.getAttribute('class'))).toEqual(['ck-potato-model-rowname', 'ck-potato-model-check', 'ck-potato-model-hint']);
  });
});
