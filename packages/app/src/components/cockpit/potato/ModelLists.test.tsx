// @vitest-environment jsdom
// The message box's menu and the Advanced Model list show the same rows in the same order.
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { describe, expect, it, vi } from 'vitest';
import { modelMenuItems, type BotOptions } from '../../../lib/potato-botsettings';
import { AdvancedModel } from './AdvancedModel';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => []) }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const agents = [{ id: 'claude', label: 'Claude', setupDone: false }, { id: 'agy', label: 'Agy', setupDone: true, onPc: true }];
const options = (over: Partial<BotOptions>) => ({ brain: null, custom: null, sandboxOn: false, acpAgents: agents, ...over }) as BotOptions;
const menu = (o: BotOptions) => modelMenuItems(o, 'deepseek').map((i) => (i.id.startsWith('go:') ? 'go' : i.id.replace(/^agent:/, 'acp:'))).filter((v, n, all) => all.indexOf(v) === n);

describe('the two model lists', () => {
  it('have the same order, and "in its computer" only with the computer on', async () => {
    const host = document.createElement('div');
    const root = createRoot(host);
    for (const sandboxOn of [false, true]) {
      await act(async () => root.render(<AdvancedModel botId="fish" brain={null} defaultBrain="deepseek" onChange={() => {}} custom={null} onProviderChange={() => {}} acpAgents={agents} computerOn={sandboxOn} />));
      const rows = [...host.querySelector('select')!.options].map((o) => o.value);
      expect(rows).toEqual(menu(options({ sandboxOn })));
      expect(rows.includes('acp:claude')).toBe(sandboxOn);
    }
    act(() => root.unmount());
  });
});
