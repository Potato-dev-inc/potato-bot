// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';

beforeEach(() => window.localStorage.clear());

describe('a terminal question left open by a quit', () => {
  it('is undone once at the next start, and not while it is still open', async () => {
    const first = await import('./potato-agent-choice');
    first.writeAgentChoice('fish', 'acp:codex');
    first.askAgentStart('fish', 'deepseek');
    expect(first.takeUnanswered('fish')).toBeNull();
    vi.resetModules(); // the app starts again
    const again = await import('./potato-agent-choice');
    expect(again.takeUnanswered('fish')).toEqual({ brain: 'deepseek' });
    expect(again.readAgentChoice('fish')).toBe('acp:codex');
    expect(again.takeUnanswered('fish')).toBeNull();
  });

  it('leaves nothing behind once it was answered', async () => {
    const first = await import('./potato-agent-choice');
    first.askAgentStart('owl', null);
    first.agentAskAnswered('owl');
    vi.resetModules();
    expect((await import('./potato-agent-choice')).takeUnanswered('owl')).toBeNull();
  });
});
