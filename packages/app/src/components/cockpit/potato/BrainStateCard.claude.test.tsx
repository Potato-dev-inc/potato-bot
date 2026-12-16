// @vitest-environment jsdom
// A Claude bot's key card opens the bot's own Settings (where the Claude key is), and an error the chat already told is not told twice.
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { BrainStateCard } from './BrainStateCard';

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
const base = { name: 'Fish', limitCents: 50, onStart: async () => {} };

describe('BrainStateCard on a Claude brain', () => {
  it('Add key opens the bot settings, not the app settings', () => {
    const open = vi.fn();
    act(() => root.render(<BrainStateCard {...base} state="needs_key" lastError={null} brain="anthropic" onOpenBotSettings={open} />));
    act(() => host.querySelector<HTMLButtonElement>('button')!.click());
    expect(open).toHaveBeenCalledTimes(1);
    expect(host.textContent).toContain('Add key');
  });

  it('the plan brain says what it needs and offers Set up', () => {
    const open = vi.fn();
    act(() => root.render(<BrainStateCard {...base} state="needs_key" lastError={null} brain="anthropic_plan" onOpenBotSettings={open} />));
    expect(host.textContent).toContain('needs Claude Code on this PC');
    act(() => host.querySelector<HTMLButtonElement>('button')!.click());
    expect(open).toHaveBeenCalledTimes(1);
  });

  it('a key error the chat already told shows only the button', () => {
    act(() => root.render(<BrainStateCard {...base} state="ready" lastError="PROVIDER_AUTH" brain="anthropic" onOpenBotSettings={() => {}} told />));
    expect(host.querySelector('.ck-potato-state-text')).toBeNull();
    expect(host.textContent).toContain('Check key');
    act(() => root.render(<BrainStateCard {...base} state="ready" lastError="PROVIDER_AUTH" brain="anthropic" onOpenBotSettings={() => {}} />));
    expect(host.querySelector('.ck-potato-state-text')).not.toBeNull();
  });
});
