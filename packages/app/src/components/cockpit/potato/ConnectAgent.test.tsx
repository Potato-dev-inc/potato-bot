// @vitest-environment jsdom
// "Connect an agent": Connect Claude Desktop calls the app and says to restart; Copy setup puts the JSON on the clipboard.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ConnectAgent } from './ConnectAgent';

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
const writeText = vi.fn();

beforeEach(() => {
  mocks.invoke.mockReset();
  writeText.mockReset().mockResolvedValue(undefined);
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => root.render(<ConnectAgent />));
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function button(text: string): HTMLButtonElement {
  const found = [...host.querySelectorAll('button')].find((b) => b.textContent?.trim() === text);
  if (!found) throw new Error(`no button ${text}`);
  return found;
}

describe('ConnectAgent', () => {
  it('connects Claude Desktop and says to restart it', async () => {
    mocks.invoke.mockResolvedValue(null);
    await act(async () => button('Connect an agent').click());
    await act(async () => button('Connect Claude Desktop').click());
    expect(mocks.invoke).toHaveBeenCalledWith('potato_computer_connect_claude_desktop');
    expect(host.querySelector('[role="status"]')?.textContent).toBe('Connected. Restart Claude Desktop to use it.');
  });

  it('copies the setup for other agents', async () => {
    mocks.invoke.mockResolvedValue({ mcpServers: { 'potato-computer': { command: 'node' } } });
    await act(async () => button('Connect an agent').click());
    await act(async () => button('Copy setup for other agents').click());
    expect(writeText).toHaveBeenCalledTimes(1);
    expect(JSON.parse(writeText.mock.calls[0][0])).toEqual({ mcpServers: { 'potato-computer': { command: 'node' } } });
  });

  it('shows a plain error when the app refuses', async () => {
    mocks.invoke.mockRejectedValue('Claude Desktop\'s settings file is not valid JSON, so Potato Bot left it alone.');
    await act(async () => button('Connect an agent').click());
    await act(async () => button('Connect Claude Desktop').click());
    expect(host.querySelector('[role="status"]')?.textContent).toContain('not valid JSON');
  });
});
