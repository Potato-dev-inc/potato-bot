// @vitest-environment jsdom
// Picking Codex for a bot says, in one line, that it asks and that unattended work waits.
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it } from 'vitest';
import type { CompanionView } from '../../../lib/companion';
import { AdvancedModel } from './AdvancedModel';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

it('says Codex asks first, only when Codex is the agent', () => {
  const host = document.createElement('div');
  const root = createRoot(host);
  const show = (agentType: string) =>
    act(() => root.render(<AdvancedModel brain="agents" defaultBrain="agents" onChange={() => {}} botId="fish" companion={{ id: 'fish', agentType, agentLabel: agentType } as CompanionView} />));
  show('claude');
  expect(host.textContent).not.toContain('Codex asks before');
  show('codex');
  expect(host.textContent).toContain("Codex asks before it uses the bot's computer. Unattended work waits for your answer.");
  act(() => root.unmount());
});
