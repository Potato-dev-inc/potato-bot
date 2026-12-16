// @vitest-environment jsdom
// Settings inside the cockpit: Esc and the Back button both return to the chats.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('../../hooks/useProjectPath', () => ({ useProjectPath: () => ({ projectPath: '', setProjectPath: () => undefined }) }));
vi.mock('../SettingsPanel', () => ({
  SettingsPanel: ({ onClose }: { onClose: () => void }) => (
    <button type="button" className="st-back" onClick={onClose}>
      Chats
    </button>
  ),
}));

import { SettingsView } from './SettingsView';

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

describe('SettingsView way back', () => {
  it('Esc goes back to the chats', () => {
    const onBack = vi.fn();
    act(() => root.render(<SettingsView onBack={onBack} />));
    act(() => void window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })));
    expect(onBack).toHaveBeenCalledTimes(1);
  });
  it('the Back button goes back', () => {
    const onBack = vi.fn();
    act(() => root.render(<SettingsView onBack={onBack} />));
    act(() => host.querySelector<HTMLButtonElement>('.st-back')!.click());
    expect(onBack).toHaveBeenCalledTimes(1);
  });
});
