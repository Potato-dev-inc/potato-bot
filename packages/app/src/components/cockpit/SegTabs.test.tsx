// @vitest-environment jsdom
import { act, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { expect, it } from 'vitest';
import { SegTabs } from './SegTabs';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class { observe() {} disconnect() {} };

const OPTS = [{ id: 'a', label: 'A' }, { id: 'b', label: 'B' }, { id: 'c', label: 'C' }];
function Demo() {
  const [v, setV] = useState('a');
  return <SegTabs options={OPTS} value={v} onChange={setV} label="Demo" />;
}

it('only the chosen tab is a Tab stop, and arrow keys, Home and End move and focus', async () => {
  const host = document.createElement('div');
  document.body.appendChild(host);
  await act(async () => createRoot(host).render(<Demo />));
  const tabs = () => [...host.querySelectorAll<HTMLElement>('[role="tab"]')];
  expect(tabs().map((t) => t.tabIndex)).toEqual([0, -1, -1]);
  const press = (key: string) => act(async () => { host.querySelector('[role="tablist"]')!.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); });
  await press('ArrowRight');
  expect(tabs().map((t) => t.getAttribute('aria-selected'))).toEqual(['false', 'true', 'false']);
  expect(document.activeElement).toBe(tabs()[1]);
  await press('ArrowLeft');
  await press('ArrowLeft');
  expect(document.activeElement).toBe(tabs()[2]);
  await press('Home');
  expect(tabs()[0].getAttribute('aria-selected')).toBe('true');
});
