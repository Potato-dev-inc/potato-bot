// @vitest-environment jsdom
// The live step list inside the real Transcript: the thinking row for a plain turn, then the list going running, done,
// folded as the app reports it, and the X when the turn failed.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fakePotatoTransport } from '../../../lib/potato';
import type { WorkRunView, WorkStepView } from '../../../lib/potato-work';
import { Transcript } from './Transcript';
import { bot, msg, you } from './test-helpers';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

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

const NOW = new Date(2026, 10, 1, 15, 0).getTime();
const s = (id: string, tool: string, status: WorkStepView['status'], a: number, b: number | null = null): WorkStepView => ({ id, tool, status, startedMs: a, endedMs: b, log: [] });
const draw = (over: Parameters<typeof bot>[0]) =>
  act(() =>
    root.render(
      <Transcript bot={bot(over)} messages={[]} agentLabel="Claude" transport={fakePotatoTransport({ bots: [bot()] })} onChanged={() => {}} now={NOW} openLink={() => {}} />,
    ),
  );
const title = () => host.querySelector('.ck-work-title')?.textContent?.replace(/ /g, ' ');

describe('Transcript with live steps', () => {
  it('shows only the thinking row for a plain chat turn, then the list as steps arrive, then the fold', () => {
    draw({ typing: true, work: null });
    expect(host.textContent).toContain('Fish is typing…');
    expect(host.querySelector('[data-testid="work-steps"]')).toBeNull();

    const running: WorkRunView = { startedMs: NOW - 5000, steps: [s('a', 'computer_observe', 'running', NOW - 5000)], failed: false, endedMs: null };
    draw({ typing: true, work: running });
    expect(host.textContent).not.toContain('is typing');
    expect(title()).toBe('Looked at the screen');
    expect(host.querySelectorAll('.ck-work-arc')).toHaveLength(1);

    const second: WorkRunView = { ...running, steps: [s('a', 'computer_observe', 'done', NOW - 5000, NOW - 3000), s('b', 'browser_navigate', 'running', NOW - 3000)] };
    draw({ typing: true, work: second });
    expect(title()).toBe('Opened a page');
    expect(host.querySelectorAll('.ck-work-step')).toHaveLength(2);
    expect(host.querySelector('.ck-work-step.is-done .ck-work-time')?.textContent).toBe('2s');

    const done: WorkRunView = { ...second, steps: second.steps.map((x) => ({ ...x, status: 'done' as const, endedMs: NOW })), endedMs: NOW };
    draw({ typing: false, work: done });
    expect(title()).toBe('Worked for 5s · 2 steps');
    expect(host.querySelector('.ck-work-list')).toBeNull();
    act(() => host.querySelector<HTMLButtonElement>('.ck-work-head')!.click());
    expect(host.querySelectorAll('.ck-work-step')).toHaveLength(2);
  });

  it('shows the X on the step a failed job stopped at', () => {
    const failed: WorkRunView = {
      startedMs: NOW - 4000,
      steps: [s('a', 'computer_observe', 'done', NOW - 4000, NOW - 3000), s('b', 'computer_act', 'error', NOW - 3000, NOW - 2000)],
      failed: true,
      endedMs: null,
    };
    draw({ typing: false, work: failed });
    expect(title()).toBe('Stopped at: Used the mouse and keyboard');
    expect(host.querySelector('.ck-work-step.is-error')).not.toBeNull();
  });

  it('shows a message the bot wrote mid-work above the live step list, after the request', () => {
    const running: WorkRunView = { startedMs: NOW - 5000, steps: [s('a', 'computer_observe', 'done', NOW - 5000, NOW - 3000), s('b', 'browser_navigate', 'running', NOW - 3000)], failed: false, endedMs: null };
    const mid = msg({ text: 'I will open the page and check the price.' });
    act(() =>
      root.render(
        <Transcript bot={bot({ typing: true, work: running })} messages={[you('find the price'), mid]} agentLabel="Claude" transport={fakePotatoTransport({ bots: [bot()] })} onChanged={() => {}} now={NOW} openLink={() => {}} />,
      ),
    );
    const text = host.textContent ?? '';
    expect(text.indexOf('find the price')).toBeGreaterThanOrEqual(0);
    expect(text.indexOf('I will open the page')).toBeGreaterThan(text.indexOf('find the price'));
    const list = host.querySelector('[data-testid="work-steps"]')!;
    const line = [...host.querySelectorAll('*')].find((el) => el.children.length === 0 && el.textContent?.includes('I will open the page'))!;
    // the message comes before the live list in the page
    expect(line.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(host.textContent).not.toContain('is typing');
  });

  it('shows the reply as it is written (instead of the typing row), and the saved reply replaces it', () => {
    draw({ typing: true, work: null, partial: 'Hello, the sky is blue because' });
    expect(host.querySelector('[data-testid="streaming-reply"]')?.textContent).toContain('the sky is blue because');
    expect(host.textContent).not.toContain('is typing');
    draw({ typing: true, work: null, partial: 'Hello, the sky is blue because light scatters.' });
    expect(host.querySelector('[data-testid="streaming-reply"]')?.textContent).toContain('light scatters.');
    // The state is read before the thread: the streamed text stays until the saved reply is in the thread (no blink).
    draw({ typing: true, work: null, partial: null });
    expect(host.querySelector('[data-testid="streaming-reply"]')?.textContent).toContain('light scatters.');
    expect(host.textContent).not.toContain('is typing');
    act(() =>
      root.render(
        <Transcript bot={bot({ typing: false, work: null, partial: null })} messages={[msg({ text: 'Hello, the sky is blue because light scatters.' })]} agentLabel="Claude" transport={fakePotatoTransport({ bots: [bot()] })} onChanged={() => {}} now={NOW} openLink={() => {}} />,
      ),
    );
    expect(host.querySelector('[data-testid="streaming-reply"]')).toBeNull();
    expect(host.textContent).toContain('light scatters.');
  });

  it('never draws the streamed text and the saved reply together, even when the stream is a chunk behind', () => {
    const SAVED = 'Tea is really just leaves in hot water.';
    const LAGGING = 'Tea is really just leaves';
    const withThread = (over: Parameters<typeof bot>[0], messages: ReturnType<typeof msg>[]) =>
      act(() => root.render(<Transcript bot={bot({ work: null, ...over })} messages={messages} agentLabel="Claude" transport={fakePotatoTransport({ bots: [bot()] })} onChanged={() => {}} now={NOW} openLink={() => {}} />));
    const bubbles = (text: string) => [...host.querySelectorAll('.ck-potato-bubble')].filter((b) => b.textContent?.includes(text)).length;
    const asked = msg({ id: 'q1', from: { kind: 'you' }, text: 'about tea' });
    // 1. the thread is read before the state: the saved reply is in, the stream (one chunk short) is still on
    withThread({ typing: true, partial: LAGGING }, [asked]);
    expect(bubbles(LAGGING)).toBe(1);
    withThread({ typing: true, partial: LAGGING }, [asked, msg({ id: 'a1', text: SAVED })]);
    expect(bubbles(LAGGING)).toBe(1);
    expect(host.querySelector('[data-testid="streaming-reply"]')).toBeNull();
    // 2. the state is read first: the stream is gone, the held text must not stay next to the saved reply that lands
    withThread({ typing: true, partial: 'Next answer, long' }, [asked, msg({ id: 'a1', text: SAVED })]);
    withThread({ typing: true, partial: null }, [asked, msg({ id: 'a1', text: SAVED })]);
    expect(host.querySelector('[data-testid="streaming-reply"]')).not.toBeNull();
    withThread({ typing: false, partial: null }, [asked, msg({ id: 'a1', text: SAVED }), msg({ id: 'a2', text: 'Next answer, long enough.' })]);
    expect(host.querySelector('[data-testid="streaming-reply"]')).toBeNull();
    expect(bubbles('Next answer, long')).toBe(1);
    // 3. a long thread: the window holds the same number of lines before and after the reply
    withThread({ typing: true, partial: 'Third answer, one chunk' }, [msg({ id: 'b0', text: 'old' }), msg({ id: 'a2', text: 'Next answer, long enough.' })]);
    withThread({ typing: false, partial: null }, [msg({ id: 'a2', text: 'Next answer, long enough.' }), msg({ id: 'a3', text: 'Third answer, one chunk more.' })]);
    expect(host.querySelector('[data-testid="streaming-reply"]')).toBeNull();
    expect(bubbles('Third answer, one chunk')).toBe(1);
  });

  it('a Stop leaves the partial text with a note added; the live text and the saved line are never both drawn', () => {
    const withThread = (over: Parameters<typeof bot>[0], messages: ReturnType<typeof msg>[]) =>
      act(() => root.render(<Transcript bot={bot({ work: null, ...over })} messages={messages} agentLabel="Claude" transport={fakePotatoTransport({ bots: [bot()] })} onChanged={() => {}} now={NOW} openLink={() => {}} />));
    const asked = msg({ id: 'q1', from: { kind: 'you' }, text: 'a long essay' });
    withThread({ typing: true, partial: 'Let me think about the first part' }, [asked]);
    withThread({ typing: true, partial: null }, [asked]);
    expect(host.querySelector('[data-testid="streaming-reply"]')).not.toBeNull();
    withThread({ typing: false, partial: null }, [asked, msg({ id: 'a1', text: 'Let me think about the first part of it.\n\n(Stopped before it finished.)' })]);
    expect(host.querySelector('[data-testid="streaming-reply"]')).toBeNull();
    expect([...host.querySelectorAll('.ck-potato-bubble')].filter((b) => b.textContent?.includes('Let me think about the first part')).length).toBe(1);
  });

  it('drops the held streamed text after a moment when no reply is saved (a tool round)', () => {
    vi.useFakeTimers();
    try {
      draw({ typing: true, work: null, partial: 'I will look it up' });
      draw({ typing: true, work: null, partial: null });
      expect(host.querySelector('[data-testid="streaming-reply"]')).not.toBeNull();
      act(() => void vi.advanceTimersByTime(450));
      expect(host.querySelector('[data-testid="streaming-reply"]')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
