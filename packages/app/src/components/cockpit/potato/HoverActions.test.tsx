// @vitest-environment jsdom
// The hover bar's grey cost: "about 2¢" for a reply, "under 1¢" below a cent, nothing when there is no cost.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { HoverActions, replyCostText } from './HoverActions';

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

function render(costNano?: number) {
  act(() => root.render(<HoverActions text="hi" onReply={vi.fn()} costNano={costNano} />));
  return host.querySelector('.ck-potato-cost');
}

describe('replyCostText', () => {
  it('rounds to whole cents and always says about', () => {
    expect(replyCostText(20_000_000)).toBe('about 2¢');
    expect(replyCostText(14_000_000)).toBe('about 1¢');
    expect(replyCostText(15_000_000)).toBe('about 2¢');
    expect(replyCostText(1_500_000_000)).toBe('about $1.50');
  });

  it('says under 1¢ below a cent, including zero', () => {
    expect(replyCostText(9_999_999)).toBe('under 1¢');
    expect(replyCostText(500)).toBe('under 1¢');
    expect(replyCostText(0)).toBe('under 1¢');
  });
});

describe('HoverActions cost', () => {
  it('shows the grey estimate next to Copy and Reply', () => {
    const cost = render(20_000_000);
    expect(cost?.textContent).toBe('about 2¢');
    expect(cost?.className).toContain('ck-sub');
  });

  it('shows under 1¢ for a tiny reply', () => {
    expect(render(120_000)?.textContent).toBe('under 1¢');
  });

  it('shows nothing when the reply has no cost', () => {
    expect(render(undefined)).toBeNull();
  });
});

describe('HoverActions backup model', () => {
  it('says which backup model answered, and nothing for a main-model reply', () => {
    act(() => root.render(<HoverActions text="hi" onReply={vi.fn()} answeredBy="glm-5.3-flash" model="main-model" />));
    expect(host.querySelector('.ck-potato-cost')?.textContent).toBe('Answered by backup model glm-5.3-flash');
    expect(render(undefined)).toBeNull();
  });
});

describe('HoverActions model', () => {
  it('shows the model of a main-model reply', () => {
    act(() => root.render(<HoverActions text="hi" onReply={vi.fn()} model="main-model" />));
    expect(host.querySelector('.ck-potato-cost')?.textContent).toBe('main-model');
  });
});

describe('HoverActions copy', () => {
  it('says so when the clipboard refuses, then goes back to Copy', async () => {
    vi.useFakeTimers();
    Object.defineProperty(navigator, 'clipboard', { value: { writeText: vi.fn(async () => Promise.reject(new Error('no'))) }, configurable: true });
    act(() => root.render(<HoverActions text="hi" onReply={vi.fn()} />));
    const copy = host.querySelector<HTMLButtonElement>('button')!;
    await act(async () => copy.click());
    expect(copy.textContent).toBe('Could not copy');
    act(() => vi.advanceTimersByTime(1600));
    expect(copy.textContent).toBe('Copy');
    vi.useRealTimers();
  });
});
