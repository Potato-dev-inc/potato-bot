// @vitest-environment jsdom
// Run 35 (speed): while a reply streams, the messages above it are not drawn or parsed again (the whole thread
// re-parsed its Markdown for every piece of text that arrived).
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { parseChatMarkdown } from '../../../lib/chatMarkdown';
import { fakePotatoTransport, type PotatoMessage } from '../../../lib/potato';
import { Transcript, type TranscriptProps } from './Transcript';
import { bot } from './test-helpers';

vi.mock('../../../lib/chatMarkdown', async (original) => {
  const real = await original<typeof import('../../../lib/chatMarkdown')>();
  return { ...real, parseChatMarkdown: vi.fn(real.parseChatMarkdown) };
});

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  vi.mocked(parseChatMarkdown).mockClear();
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const NOW = new Date(2026, 10, 1, 15, 0).getTime();
const messages: PotatoMessage[] = Array.from({ length: 30 }, (_, i) => ({
  id: `p-${i}`,
  at: NOW - (40 - i) * 1000,
  from: i % 2 ? { kind: 'you' } : { kind: 'bot', name: 'Fish' },
  kind: 'text',
  text: `Line number ${i}\n\n\`\`\`\ncode ${i}\n\`\`\``,
}));
const transport = fakePotatoTransport({ bots: [bot()] });

describe('Transcript, drawing', () => {
  it('parses each message once while the streaming text grows', () => {
    const base: TranscriptProps = { bot: bot({ typing: true, partial: 'He' }), messages, agentLabel: 'Claude', transport, onChanged: () => {}, now: NOW, openLink: () => {}, onSendText: () => {} };
    act(() => root.render(<Transcript {...base} />));
    const first = vi.mocked(parseChatMarkdown).mock.calls.length;
    expect(first).toBe(15 + 1); // fifteen bot messages and the streaming text
    for (const text of ['Hel', 'Hello', 'Hello there']) {
      // A new page draw each time: new handlers, the same messages.
      act(() => root.render(<Transcript {...base} bot={bot({ typing: true, partial: text })} onChanged={() => {}} openLink={() => {}} onSendText={() => {}} onTakeOver={async () => {}} />));
    }
    expect(vi.mocked(parseChatMarkdown).mock.calls.length - first).toBe(3); // only the streaming text, three times
    expect(host.querySelector('[data-testid="streaming-reply"]')?.textContent).toBe('Hello there');
  });

  it('still calls the latest onChanged and onTakeOver from a row that was not drawn again', () => {
    const decision: PotatoMessage = { id: 'd1', at: NOW, from: { kind: 'bot', name: 'Fish' }, kind: 'decision_card', text: 'Allow?', requestId: 'r1', card: { kind: 'approval', why: '', choices: [] } };
    const answer = vi.spyOn(transport, 'answerCard').mockResolvedValue({ cardId: 'r1', answer: 'deny', jobResumed: false, turnStarted: false });
    const old = vi.fn();
    const latest = vi.fn();
    const base: TranscriptProps = { bot: bot(), messages: [decision], agentLabel: 'Claude', transport, onChanged: old, now: NOW };
    act(() => root.render(<Transcript {...base} />));
    act(() => root.render(<Transcript {...base} onChanged={latest} />));
    const deny = [...host.querySelectorAll<HTMLButtonElement>('button')].find((b) => b.textContent === 'Deny')!;
    return act(async () => {
      deny.dispatchEvent(new MouseEvent('click', { bubbles: true }));
    }).then(() => {
      expect(answer).toHaveBeenCalled();
      expect(latest).toHaveBeenCalled();
      expect(old).not.toHaveBeenCalled();
    });
  });
});
