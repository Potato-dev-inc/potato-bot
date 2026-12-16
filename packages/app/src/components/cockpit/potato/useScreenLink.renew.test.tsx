// @vitest-environment jsdom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ScreenFrames } from './ScreenFrames';
import { RENEW_BEFORE_MS, SLOW_CONNECT_MS, useScreenLink, type ScreenLinkView } from './useScreenLink';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const mk = (n: number, expiresMs: number) => ({ src: `http://127.0.0.1:1/v/${n}#vnc=x`, mode: 'control', expiresMs }) as never;

describe('link renewal', () => {
  beforeEach(() => vi.useFakeTimers({ now: 0 }));
  afterEach(() => vi.useRealTimers());
  it('keeps the open link while the person types in the frame, swaps when the end is near', async () => {
    const link = vi.fn().mockResolvedValueOnce(mk(1, 100_000)).mockResolvedValueOnce(mk(2, 200_000));
    const transport = { link, keep: vi.fn() } as never;
    let view!: ScreenLinkView;
    const Probe = () => {
      view = useScreenLink({ transport, botId: 'b', mode: 'control', active: true });
      return null;
    };
    const root = createRoot(document.createElement('div'));
    await act(async () => root.render(<Probe />));
    expect(view.link?.src).toContain('/v/1');
    const frame = document.createElement('iframe');
    document.body.appendChild(frame);
    (view.frame as { current: unknown }).current = frame;
    frame.focus();
    await act(async () => { await vi.advanceTimersByTimeAsync(100_000 - RENEW_BEFORE_MS + 5000); });
    expect(link).toHaveBeenCalledTimes(2);
    expect(view.link?.src).toContain('/v/1');
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(view.link?.src).toContain('/v/2');
    expect(view.note).toBeNull(); // the swap does not flash "Connecting…" over the picture
    await act(async () => root.unmount());
  });

  it('a renewed link loads in a second frame and takes over once connected, without the shown frame being replaced', async () => {
    const link = vi.fn().mockResolvedValueOnce(mk(1, 100_000)).mockResolvedValueOnce(mk(2, 200_000));
    const transport = { link, keep: vi.fn() } as never;
    let view!: ScreenLinkView;
    const Probe = () => {
      view = useScreenLink({ transport, botId: 'b', mode: 'control', active: true });
      return null;
    };
    const root = createRoot(document.createElement('div'));
    await act(async () => root.render(<Probe />));
    const firstKey = view.frames[0].key;
    await act(async () => { await vi.advanceTimersByTimeAsync(100_000 - RENEW_BEFORE_MS + 1000); });
    // The new link waits behind the shown one; the shown one is untouched.
    expect(view.frames.map((f) => f.staged)).toEqual([false, true]);
    expect(view.frames[0].key).toBe(firstKey);
    expect(view.link?.src).toContain('/v/1');
    // The waiting frame says it is connected: it becomes the shown one and keeps the key it already had.
    const waitingKey = view.frames[1].key;
    const waiting = document.createElement('iframe');
    document.body.appendChild(waiting);
    (view.stagedFrame as { current: unknown }).current = waiting;
    const shown = document.createElement('iframe');
    document.body.appendChild(shown);
    (view.frame as { current: unknown }).current = shown;
    await act(async () => {
      window.dispatchEvent(new MessageEvent('message', { origin: 'http://127.0.0.1:1', source: waiting.contentWindow, data: { type: 'pm-sbx-screen-status', status: 'connected' } }));
    });
    await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
    expect(view.frames).toHaveLength(1);
    expect(view.frames[0].key).toBe(waitingKey);
    expect(view.link?.src).toContain('/v/2');
    expect(view.note).toBeNull();
    await act(async () => root.unmount());
  });

  it('a swap while the person types in the frame moves the keyboard to the new frame', async () => {
    const link = vi.fn().mockResolvedValueOnce(mk(1, 100_000)).mockResolvedValueOnce(mk(2, 200_000));
    const transport = { link, keep: vi.fn() } as never;
    let view!: ScreenLinkView;
    const Probe = () => {
      view = useScreenLink({ transport, botId: 'b', mode: 'control', active: true });
      return <ScreenFrames view={view} className="f" title="screen" />;
    };
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    await act(async () => root.render(<Probe />));
    view.frame.current!.focus();
    expect(document.activeElement).toBe(view.frame.current);
    await act(async () => { await vi.advanceTimersByTimeAsync(100_000 - RENEW_BEFORE_MS + 1000); });
    expect(host.querySelectorAll('iframe')).toHaveLength(2);
    // Still typing: the swap waits for the end, then the new frame has the keyboard.
    await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
    expect(view.link?.src).toContain('/v/2');
    expect(host.querySelectorAll('iframe')).toHaveLength(1);
    expect(document.activeElement).toBe(host.querySelector('iframe'));
    await act(async () => root.unmount());
    host.remove();
  });

  it('says it is still connecting when the screen is slow to come up', async () => {
    const transport = { link: vi.fn().mockResolvedValue(mk(1, 3_600_000)), keep: vi.fn() } as never;
    let view!: ScreenLinkView;
    const Probe = () => {
      view = useScreenLink({ transport, botId: 'b', mode: 'view', active: true });
      return null;
    };
    const root = createRoot(document.createElement('div'));
    await act(async () => root.render(<Probe />));
    expect(view.note).toBe('Connecting…');
    await act(async () => { await vi.advanceTimersByTimeAsync(SLOW_CONNECT_MS + 100); });
    expect(view.note).toBe('Still connecting… this can take a few seconds.');
    await act(async () => root.unmount());
  });
});
