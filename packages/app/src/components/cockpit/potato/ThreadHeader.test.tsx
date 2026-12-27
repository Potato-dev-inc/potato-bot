// @vitest-environment jsdom
// The bot header's daily spend: a line past half the cap, and past 80% a line with "Raise limit" that opens the
// daily-limit row in Settings. Costs are estimates, so the words say "about".
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const openSettingsAt = vi.hoisted(() => vi.fn());
vi.mock('../../../lib/openSettingsAt', () => ({ openSettingsAt }));

import { ThreadHeader, type ThreadHeaderProps } from './ThreadHeader';
import { bot } from './test-helpers';
import { DuetContext } from './HelperAvatar';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
// The segmented control in the header measures itself; jsdom has no ResizeObserver.
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
} as unknown as typeof ResizeObserver;

const CENT = 10_000_000;

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  openSettingsAt.mockClear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function render(over: Partial<ThreadHeaderProps['bot']>) {
  const props: ThreadHeaderProps = {
    bot: bot({ limitCents: 100, ...over }),
    avatar: 'mochi',
    brain: 'deepseek',
    through: false,
    onPersona: vi.fn(),
    onStop: vi.fn(),
    onStart: vi.fn(),
  };
  act(() => root.render(<ThreadHeader {...props} />));
  return host;
}

describe('ThreadHeader today line', () => {
  it('names the agent on this PC, not an agent in its computer', () => {
    const text = render({ pcAgent: 'Agy' }).textContent;
    expect(text).toContain('Agy on this PC');
    expect(text).not.toContain('in its computer');
  });

  it('stays hidden at or under half the cap', () => {
    expect(render({ usedTodayNano: 50 * CENT })?.textContent).not.toContain('Today');
  });

  it('shows today against the cap past half', () => {
    const text = render({ usedTodayNano: 60 * CENT })?.querySelector('.ck-potato-today')?.textContent;
    expect(text).toBe('Today about 60¢ of $1');
  });

  it('uses dollars with cents when the cap is not whole dollars', () => {
    const text = render({ limitCents: 250, usedTodayNano: 150 * CENT })?.querySelector('.ck-potato-today')?.textContent;
    expect(text).toBe('Today about $1.50 of $2.50');
  });

  it('has no 80% line below 80%', () => {
    expect(render({ usedTodayNano: 79 * CENT })?.querySelector('.ck-potato-limit-line')).toBeNull();
  });
});

describe('ThreadHeader with No limit', () => {
  it('shows the spend with no cap and never the Raise limit line', () => {
    const h = render({ limitOff: true, usedTodayNano: 99 * CENT });
    expect(h.querySelector('.ck-potato-today')?.textContent).toBe('Today about 99¢');
    expect(h.querySelector('.ck-potato-limit-line')).toBeNull();
    expect(h.textContent).not.toContain('Raise limit');
  });
});

describe('ThreadHeader 80% line', () => {
  it('appears at 80% with a Raise limit button for the daily-limit row', () => {
    const host2 = render({ usedTodayNano: 80 * CENT });
    const line = host2.querySelector('.ck-potato-limit-line');
    expect(line?.textContent).toContain("has used most of today's limit.");
    const button = [...(line?.querySelectorAll('button') ?? [])].find((b) => b.textContent === 'Raise limit');
    expect(button).toBeDefined();
    act(() => button!.click());
    expect(openSettingsAt).toHaveBeenCalledWith('potato', 'potato-limit');
  });
});

describe('ThreadHeader Stop and Start', () => {
  it('name the bot for a screen reader and in the tooltip', () => {
    const running = render({ name: 'Bee', brainState: 'ready' }).querySelector('.ck-potato-head-tools button.ck-btn') as HTMLButtonElement | null;
    expect(running?.getAttribute('aria-label')).toMatch(/^(Stop|Start) Bee$/);
    expect(running?.title).toContain('Bee');
  });
});

describe('ThreadHeader mood chip', () => {
  const mood = { mood: 'genki', intensity: 2, energy: 100, hunger: 30 } as never;
  it('shows the mood for the Fish pack and hides it for Professional', () => {
    expect(render({ talkPersona: 'fish', mood }).querySelector('.ck-potato-mood')).not.toBeNull();
    expect(render({ talkPersona: 'pro', mood }).querySelector('.ck-potato-mood')).toBeNull();
  });
});

describe('ThreadHeader narrow menu', () => {
  it('keeps the mood and voice switch inside one extra group that the "..." button opens, and Escape closes', () => {
    const h = render({ name: 'A very long bot name that must shorten with an ellipsis' });
    const tools = h.querySelector('.ck-potato-head-tools') as HTMLElement;
    expect(tools.querySelector('.ck-potato-head-extra [role="tablist"], .ck-potato-head-extra [role="radiogroup"], .ck-potato-head-extra button')).not.toBeNull();
    const more = h.querySelector('.ck-potato-head-more') as HTMLButtonElement;
    expect(more.getAttribute('aria-label')).toBe('More options');
    expect(more.getAttribute('aria-expanded')).toBe('false');
    act(() => more.click());
    expect(tools.classList.contains('is-open')).toBe(true);
    expect(more.getAttribute('aria-expanded')).toBe('true');
    // Focus is inside the folded tools (the mood or voice switch): Escape hands it back to the "..." button.
    (tools.querySelector('.ck-potato-head-extra button') as HTMLButtonElement).focus();
    act(() => {
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    });
    expect(tools.classList.contains('is-open')).toBe(false);
    expect(document.activeElement).toBe(more);
    expect(h.querySelector('.ck-potato-name')?.getAttribute('title')).toContain('A very long bot name');
  });

  it('closes when you press anywhere else', () => {
    const h = render({});
    act(() => (h.querySelector('.ck-potato-head-more') as HTMLButtonElement).click());
    act(() => {
      document.body.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    });
    expect(h.querySelector('.ck-potato-head-tools')?.classList.contains('is-open')).toBe(false);
  });
});

describe('ThreadHeader name', () => {
  it('opens the bot own settings when the page gives it a way', () => {
    const onOpenSettings = vi.fn();
    act(() => root.render(<ThreadHeader bot={bot({})} avatar="mochi" brain="deepseek" through={false} onPersona={vi.fn()} onStop={vi.fn()} onStart={vi.fn()} panel={{ open: false, onToggle: vi.fn(), onOpenSettings }} />));
    const name = host.querySelector<HTMLButtonElement>('.ck-potato-name button')!;
    expect(name.title).toContain('settings');
    act(() => name.click());
    expect(onOpenSettings).toHaveBeenCalledTimes(1);
  });
});

describe('ThreadHeader in the New look on a phone', () => {
  it('keeps Stop inside the "..." group while the bot runs, and the menu button says whether the list is open', () => {
    const onStop = vi.fn();
    const props = { bot: bot({ name: 'Bee', brainState: 'ready' }), avatar: 'mochi', brain: 'deepseek', through: false, onPersona: vi.fn(), onStop, onStart: vi.fn() } as ThreadHeaderProps;
    const view = (menuOpen: boolean) => (
      <DuetContext.Provider value>
        <ThreadHeader {...props} panel={{ open: false, onToggle: vi.fn(), onMenu: vi.fn(), menuOpen }} />
      </DuetContext.Provider>
    );
    act(() => root.render(view(false)));
    const stop = host.querySelector<HTMLButtonElement>('.ck-potato-head-extra .ck-potato-head-stop');
    expect(stop?.getAttribute('aria-label')).toBe('Stop Bee');
    expect(host.querySelectorAll('.ck-potato-head-tools > .ck-btn')).toHaveLength(0);
    act(() => stop!.click());
    expect(onStop).toHaveBeenCalled();
    const menu = host.querySelector('.ck-potato-head-menu')!;
    expect(menu.getAttribute('aria-expanded')).toBe('false');
    act(() => root.render(view(true)));
    expect(host.querySelector('.ck-potato-head-menu')?.getAttribute('aria-expanded')).toBe('true');
  });
});
