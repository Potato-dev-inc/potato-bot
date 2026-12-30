// @vitest-environment jsdom
// A program that is not on this PC is said before Start, for a terminal as for a chat.
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { readFileSync } from 'node:fs';
import { expect, it, vi } from 'vitest';
import { ZH_TW_POTATO_CHAT } from '../../../locales/zh-TW.potato-chat';
import { StartAgentSheet } from './StartAgentSheet';
import { buttonByText } from './test-helpers';

vi.mock('../../../lib/potato-agent-chat', () => ({
  loadChatAgents: async () => [{ id: 'claude', label: 'Claude Code', install: false, missing: true, getUrl: 'https://example.test', editsWithoutAsking: false, signinHint: '' }],
}));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

it('says the program is not installed and has no Start button', async () => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  const onStart = vi.fn();
  await act(async () => root.render(<StartAgentSheet terminal program="Claude Code" agentId="claude" onStart={onStart} onCancel={() => {}} />));
  expect(document.body.textContent).toContain('Claude Code is not installed on this PC');
  expect(buttonByText(document.body, 'How to get Claude Code')).toBeTruthy();
  expect(buttonByText(document.body, 'Start')).toBeFalsy();
  act(() => root.unmount());
  host.remove();
});

it('the agents that can change things without asking say so, from their own data, in both languages', () => {
  for (const [agent, needle] of [['codex', 'runs commands'], ['claude', 'Accept edits']] as const) {
    const note = /^start_note = "(.*)"/m.exec(readFileSync(`src-tauri/src/tui/${agent}/acp.toml`, 'utf-8'))?.[1];
    expect(note, agent).toContain(needle);
    expect(ZH_TW_POTATO_CHAT[note!], agent).toBeTruthy();
  }
});

it('Start waits until the agents are known', async () => {
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  act(() => root.render(<StartAgentSheet terminal program="Claude Code" agentId="codex" onStart={() => {}} onCancel={() => {}} />));
  expect((buttonByText(document.body, 'Start') as HTMLButtonElement).disabled).toBe(true);
  await act(async () => {});
  expect((buttonByText(document.body, 'Start') as HTMLButtonElement).disabled).toBe(false);
  act(() => root.unmount());
  host.remove();
});
