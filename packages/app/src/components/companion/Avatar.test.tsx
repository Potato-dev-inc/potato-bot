// @vitest-environment jsdom
// The blink closes the eyes for a moment and opens them again; the rest of the face is the same dots all along.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { Avatar, BLINK_MAX_MS, BLINK_MIN_MS, BLINK_MS } from './Avatar';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  vi.useFakeTimers();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const dots = () => [...host.querySelectorAll('circle')].map((c) => `${c.getAttribute('cx')},${c.getAttribute('cy')}:${c.getAttribute('class')}:${c.getAttribute('opacity') ?? ''}`).sort();

describe('Avatar blink', () => {
  it('changes only the eye dots while it blinks, and puts them back', () => {
    vi.spyOn(Math, 'random').mockReturnValue(0); // the shortest wait
    act(() => root.render(<Avatar id="mochi" size={96} state="idle" />));
    const open = dots();
    act(() => void vi.advanceTimersByTime(BLINK_MIN_MS + 1));
    const closed = dots();
    expect(closed.length).toBe(open.length);
    const changed = closed.filter((d, i) => d !== open[i]);
    expect(changed.length).toBeGreaterThan(0);
    expect(changed.length).toBeLessThan(open.length / 4);
    act(() => void vi.advanceTimersByTime(BLINK_MS + 1));
    expect(dots()).toEqual(open);
  });

  it('does not blink while working', () => {
    act(() => root.render(<Avatar id="mochi" size={96} state="working" />));
    const before = dots();
    act(() => void vi.advanceTimersByTime(BLINK_MAX_MS * 3));
    expect(dots()).toEqual(before);
  });

  it('does not blink while a parent is hidden', () => {
    vi.spyOn(Math, 'random').mockReturnValue(0);
    host.hidden = true;
    act(() => root.render(<Avatar id="mochi" size={96} state="idle" />));
    const before = dots();
    act(() => void vi.advanceTimersByTime(BLINK_MIN_MS + 1));
    expect(dots()).toEqual(before);
    host.hidden = false;
    act(() => void vi.advanceTimersByTime(BLINK_MIN_MS + 1));
    expect(dots()).not.toEqual(before);
  });
});
