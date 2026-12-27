import { expect, it } from 'vitest';
import { potatoPaneRow } from './pane-helpers';

it('passes a waiting status on to the Potato Bot page', () => {
  const row = potatoPaneRow({ info: { id: 'companion-fish', agent_type: 'codex' }, status: 'waiting_input' });
  expect(row).toEqual({ id: 'companion-fish', agentType: 'codex', title: null, lane: null, status: 'waiting_input' });
});
