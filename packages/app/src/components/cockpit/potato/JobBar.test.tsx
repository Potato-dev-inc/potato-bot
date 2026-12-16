// @vitest-environment jsdom
// The job bar: the goal, the step, the elapsed time, the spend, and Stop.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PotatoJob } from '../../../lib/potato';
import { JobBar } from './JobBar';
import { buttonByText } from './test-helpers';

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

const START = 1_700_000_000_000;
const job = (over: Partial<PotatoJob> = {}): PotatoJob => ({ goal: 'Fix the failing build', step: 'Running the tests', startedMs: START, spendNano: 250_000_000, state: 'running', ...over });

describe('JobBar', () => {
  it('keeps the step on its own line so the time and spend still show in a narrow panel', () => {
    act(() => root.render(<JobBar job={job()} now={START + 83_000} onStop={() => {}} />));
    expect(host.querySelector('.ck-potato-job-step')?.textContent).toBe('Running the tests');
    expect(host.querySelector('.ck-potato-job-facts')?.textContent).toContain('1m 23s');
  });

  it('shows the goal, the step, the time it has run and the spend', () => {
    act(() => root.render(<JobBar job={job()} now={START + 83_000} onStop={() => {}} />));
    expect(host.querySelector('.ck-potato-job-goal')?.textContent).toBe('Fix the failing build');
    expect(host.querySelector('.ck-potato-job-facts')?.textContent).toBe('1m 23s · $0.25');
  });

  it('counts the working time and the steps done, not the time the PC was off', () => {
    const j = job({ workedMs: 60_000, turnStartedMs: START + 3_600_000, stepsTotal: 4 });
    act(() => root.render(<JobBar job={j} now={START + 3_630_000} onStop={() => {}} />));
    expect(host.querySelector('.ck-potato-job-facts')?.textContent).toBe('4 steps done · 1m 30s · $0.25');
    act(() => root.render(<JobBar job={{ ...j, stepsTotal: 1, turnStartedMs: null }} now={START + 9_000_000} onStop={() => {}} />));
    expect(host.querySelector('.ck-potato-job-facts')?.textContent).toBe('1 step done · 1m 0s · $0.25');
  });

  it('a waiting job says it waits for you instead of a step', () => {
    act(() => root.render(<JobBar job={job({ state: 'waiting', spendNano: 1_200_000_000 })} now={START + 5_000} onStop={() => {}} />));
    expect(host.querySelector('.ck-potato-job-facts')?.textContent).toBe('5s · $1.20');
  });

  it('a job with no step yet says it is starting', () => {
    act(() => root.render(<JobBar job={job({ step: '' })} now={START} onStop={() => {}} />));
    expect(host.querySelector('.ck-potato-job-step')?.textContent).toContain('Starting');
  });

  it('Stop calls onStop once', () => {
    const onStop = vi.fn();
    act(() => root.render(<JobBar job={job()} now={START} onStop={onStop} />));
    act(() => buttonByText(host, 'Stop')!.click());
    expect(onStop).toHaveBeenCalledTimes(1);
  });
});
