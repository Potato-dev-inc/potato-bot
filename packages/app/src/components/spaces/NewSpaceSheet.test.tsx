// @vitest-environment jsdom
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { NewSpaceSheet } from './NewSpaceSheet';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

afterEach(() => {
  document.body.innerHTML = '';
});

describe('NewSpaceSheet', () => {
  it('creates the space when Enter is pressed in the name box, and not while the name is empty', async () => {
    const onCreate = vi.fn(() => Promise.resolve('s1'));
    const onClose = vi.fn();
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    act(() => root.render(createElement(NewSpaceSheet, { onCreate, error: null, onClose })));
    const input = document.querySelector('input') as HTMLInputElement;
    const enter = () => act(async () => { input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); });
    await enter();
    expect(onCreate).not.toHaveBeenCalled();
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')!.set!.call(input, ' Potato club ');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    await enter();
    expect(onCreate).toHaveBeenCalledWith('Potato club');
    expect(onClose).toHaveBeenCalled();
    act(() => root.unmount());
  });
});
