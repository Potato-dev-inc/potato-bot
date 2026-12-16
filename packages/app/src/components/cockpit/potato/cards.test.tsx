// @vitest-environment jsdom
// The two cards: a helper request (nothing starts without Start) and the card for a bot that cannot answer.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BrainStateCard } from './BrainStateCard';
import { registerSettingsOpener } from '../../../lib/openSettingsAt';
import { HelperCard } from './HelperCard';
import { buttonByText } from './test-helpers';
import { errorSentence } from '../../../lib/potato';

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

describe('HelperCard', () => {
  const card = (over: Partial<Parameters<typeof HelperCard>[0]> = {}) => (
    <HelperCard
      name="Fish"
      task="fix the failing build"
      project="demo-a"
      agentLabel="Claude"
      open
      onStart={() => Promise.resolve()}
      onNotNow={() => Promise.resolve()}
      loadFolders={() => Promise.resolve(['demo-a', 'demo-b'])}
      {...over}
    />
  );

  it('says what the bot wants, the folder and the agent, with three buttons', () => {
    act(() => root.render(card()));
    expect(host.textContent).toContain('Fish wants to start an agent: fix the failing build');
    expect(host.textContent).toContain('Folder: demo-a');
    expect(host.textContent).toContain('Agent: Claude');
    expect([...host.querySelectorAll('button')].map((b) => b.textContent)).toEqual(['Start', 'Change folder', 'Not now']);
  });

  it('Start runs the card as it stands, with no folder of its own', async () => {
    const onStart = vi.fn(() => Promise.resolve());
    await act(async () => root.render(card({ onStart })));
    await act(async () => buttonByText(host, 'Start')!.click());
    expect(onStart).toHaveBeenCalledTimes(1);
    expect(onStart).toHaveBeenCalledWith(undefined);
  });

  it('Not now answers not now and starts nothing', async () => {
    const onStart = vi.fn(() => Promise.resolve());
    const onNotNow = vi.fn(() => Promise.resolve());
    await act(async () => root.render(card({ onStart, onNotNow })));
    await act(async () => buttonByText(host, 'Not now')!.click());
    expect(onNotNow).toHaveBeenCalledTimes(1);
    expect(onStart).not.toHaveBeenCalled();
  });

  it('Change folder lists the recent project names; the one you pick goes with Start, and picking starts nothing', async () => {
    const onStart = vi.fn(() => Promise.resolve());
    const loadFolders = vi.fn(() => Promise.resolve(['demo-a', 'demo-b', 'notes']));
    await act(async () => root.render(card({ onStart, loadFolders })));
    await act(async () => buttonByText(host, 'Change folder')!.click());
    expect(loadFolders).toHaveBeenCalledTimes(1);
    expect([...host.querySelectorAll('[aria-label="Recent folders"] button')].map((b) => b.textContent)).toEqual(['demo-a', 'demo-b', 'notes']);
    await act(async () => buttonByText(host, 'notes')!.click());
    expect(onStart).not.toHaveBeenCalled();
    expect(host.textContent).toContain('Folder: notes');
    expect(host.querySelector('[aria-label="Recent folders"]')).toBeNull();
    await act(async () => buttonByText(host, 'Start')!.click());
    expect(onStart).toHaveBeenCalledWith('notes');
  });

  it('Change folder with no recent project says so, and a second press closes the list', async () => {
    await act(async () => root.render(card({ loadFolders: () => Promise.resolve([]) })));
    await act(async () => buttonByText(host, 'Change folder')!.click());
    expect(host.textContent).toContain('No recent folders yet.');
    await act(async () => buttonByText(host, 'Change folder')!.click());
    expect(host.textContent).not.toContain('No recent folders yet.');
  });

  it('shows the sentence the app gave when Start is refused, and keeps the buttons', async () => {
    const refusal = new Error('POTATO_FOLDER_REFUSED: That folder is too broad for a helper. Choose a project folder.');
    await act(async () => root.render(card({ onStart: () => Promise.reject(refusal) })));
    await act(async () => buttonByText(host, 'Start')!.click());
    expect(host.textContent).toContain('That folder is too broad for a helper. Choose a project folder.');
    expect(host.textContent).not.toContain('POTATO_FOLDER_REFUSED');
    expect(buttonByText(host, 'Start')!.disabled).toBe(false);
  });

  it('has no buttons once somebody answered, and says the folder is not chosen when the bot named none', () => {
    act(() => root.render(card({ open: false, project: undefined })));
    expect(host.querySelectorAll('button').length).toBe(0);
    expect(host.textContent).toContain('Folder: not chosen yet');
  });
});

describe('BrainStateCard', () => {
  const base = { name: 'Fish', state: 'ready' as const, lastError: null, limitCents: 50, onStart: () => Promise.resolve(), onInstallNode: () => Promise.resolve(), onOpenSettings: () => {} };
  const show = (over: Partial<Parameters<typeof BrainStateCard>[0]>) => act(() => root.render(<BrainStateCard {...base} {...over} />));

  it('draws nothing while the bot can answer', () => {
    for (const state of ['ready', 'idle', 'starting', 'off', 'agents'] as const) {
      show({ state });
      expect(host.textContent, state).toBe('');
    }
  });

  it('asks for the DeepSeek key, and Add key opens exactly that row', () => {
    const opener = vi.fn();
    registerSettingsOpener(opener);
    show({ state: 'needs_key' });
    expect(host.textContent).toContain('Fish needs an AI key to reply. Add one to start chatting.');
    act(() => buttonByText(host, 'Add key')!.click());
    expect(opener).toHaveBeenCalledWith('potato-key');
    registerSettingsOpener(null);
  });

  it('a rejected key gives a Check key button that opens the key row (no dead end)', () => {
    const opener = vi.fn();
    registerSettingsOpener(opener);
    show({ lastError: 'PROVIDER_AUTH', onRetry: () => {}, lastAsked: 'hi' });
    expect(buttonByText(host, 'Try again')).toBeUndefined();
    act(() => buttonByText(host, 'Check key')!.click());
    expect(opener).toHaveBeenCalledWith('potato-key');
    registerSettingsOpener(null);
  });

  it('Raise limit opens the daily limit row', () => {
    const opener = vi.fn();
    registerSettingsOpener(opener);
    show({ state: 'daily_limit' });
    act(() => buttonByText(host, 'Raise limit')!.click());
    expect(opener).toHaveBeenCalledWith('potato-limit');
    registerSettingsOpener(null);
  });

  it('Repair install opens Settings > Agents on the Check my setup row', () => {
    const opener = vi.fn();
    registerSettingsOpener(opener);
    show({ state: 'missing_program' });
    act(() => buttonByText(host, 'Repair install')!.click());
    expect(opener).toHaveBeenCalledWith('setup-check');
    registerSettingsOpener(null);
  });

  it('an agent brain that is not set up says so, not that the install is broken', () => {
    show({ state: 'needs_agent' });
    expect(host.textContent).toContain('not ready yet');
    expect(host.textContent).not.toContain('missing from this install');
  });

  it('says the built-in Node.js is missing once, and Check again starts the bot again (no install button)', async () => {
    const onStart = vi.fn(() => Promise.resolve());
    show({ state: 'needs_node', onStart });
    expect(host.textContent).toContain("built-in Node.js is missing");
    expect(buttonByText(host, 'Install Node.js')).toBeUndefined();
    await act(async () => buttonByText(host, 'Check again')!.click());
    expect(onStart).toHaveBeenCalledTimes(1);
  });

  it('says why a new try did not work, in the apps own words', async () => {
    show({ state: 'needs_node', onStart: () => Promise.reject(new Error('NODE_MISSING: Still no Node.js.')) });
    await act(async () => buttonByText(host, 'Check again')!.click());
    expect(host.textContent).toContain('Still no Node.js.');
    expect(buttonByText(host, 'Check again')!.disabled).toBe(false);
  });

  it('says the day limit with the dollars', () => {
    show({ state: 'daily_limit', limitCents: 50 });
    expect(host.textContent).toContain("Fish has used today's limit ($0.50). Raise it in Settings or wait until tomorrow.");
  });

  it('says the brain stopped and Start again starts it', async () => {
    const onStart = vi.fn(() => Promise.resolve());
    show({ state: 'stopped', onStart });
    expect(host.textContent).toContain("Fish's brain stopped.");
    await act(async () => buttonByText(host, 'Start again')!.click());
    expect(onStart).toHaveBeenCalled();
  });

  it('says the last error in a plain sentence while the brain runs', () => {
    show({ state: 'ready', lastError: 'PROVIDER_DOWN' });
    expect(host.textContent).toContain('The model is not answering right now. Try again in a minute.');
  });

  it('keeps quiet about an old error while a new turn is running', () => {
    show({ state: 'ready', lastError: 'PROVIDER_AUTH', working: true });
    expect(host.textContent).toBe('');
  });

  it('says a job that stopped after work can be continued, not that the model is not answering', () => {
    show({ state: 'ready', lastError: 'JOB_STOPPED' });
    expect(host.textContent).toContain("Fish's job stopped on an error. Say continue");
    expect(host.textContent).not.toContain('not answering');
  });

  it('stays quiet for a code it does not know', () => {
    expect(errorSentence('Fish', 'SOMETHING_NEW')).toBeNull();
  });
});

describe('BrainStateCard: Try again', () => {
  const base = { name: 'Fish', state: 'ready' as const, limitCents: 50, onStart: () => Promise.resolve() };
  const show = (over: Partial<Parameters<typeof BrainStateCard>[0]>) => act(() => root.render(<BrainStateCard {...base} lastError="PROVIDER_DOWN" {...over} />));

  it('sends the last message again after an error that may pass', () => {
    const onRetry = vi.fn();
    show({ onRetry, lastAsked: 'What is BTC at?' });
    act(() => buttonByText(host, 'Try again')!.click());
    expect(onRetry).toHaveBeenCalledWith('What is BTC at?');
  });

  it('says Continue after a stopped job, and has no button for a key problem or without a message to send', () => {
    const onRetry = vi.fn();
    show({ onRetry, lastAsked: 'x', lastError: 'JOB_STOPPED' });
    act(() => buttonByText(host, 'Continue')!.click());
    expect(onRetry).toHaveBeenCalledWith('continue');
    show({ onRetry, lastAsked: 'x', lastError: 'PROVIDER_AUTH' });
    expect(buttonByText(host, 'Try again')).toBeFalsy();
    show({ onRetry, lastAsked: null });
    expect(buttonByText(host, 'Try again')).toBeFalsy();
    show({ lastAsked: 'x' });
    expect(buttonByText(host, 'Try again')).toBeFalsy();
  });
});
