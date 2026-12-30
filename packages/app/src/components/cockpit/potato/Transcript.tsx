// The message list of a bot's thread: the rows, the lines between them (day, time, "New"), the typing row, and the
// scrolling. It follows the bottom while the person is at the bottom; reading further up is left alone, and a round
// "Jump to latest" button shows then. `followToken` goes up when the person sends, which pulls the view to the bottom
// again and takes the "New" line away.
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { PotatoBotView, PotatoMessage, PotatoTransport, PotatoVoice } from '../../../lib/potato';
import { THREAD_COPY, emitEdit, firstUnreadId, lastEditable, type ToolStep } from '../../../lib/potato-thread';
import { ChatMarkdown } from '../../chat/ChatMarkdown';
import { MessageRow } from './MessageRow';
import { useJumpTo } from './useJumpTo';
import { DaySeparator, TimeSeparator, UnreadDivider } from './Separators';
import { ThreadIcon } from './ThreadIcons';
import { ToolActivity } from './ToolActivity';
import { WorkSteps } from './WorkSteps';
import { TypingRow } from './TypingRow';
import { threadItems } from './model';
import '../../../styles/cockpit-potato-thread.css';

/** Closer than this to the bottom, a new line keeps the thread pinned to it. */
const STICK_PX = 120;

export interface TranscriptProps {
  bot: PotatoBotView;
  messages: PotatoMessage[];
  agentLabel: string;
  transport: PotatoTransport;
  onChanged: () => void;
  onOpenPane?: (paneId: string) => void;
  paneExists?: (paneId: string) => boolean;
  followToken?: number;
  /** A message to scroll to and mark for a moment. `n` makes the same message jump again. */
  jumpTo?: { id: string; n: number } | null;
  /** A brand-new bot's first message is shown above: no "Say hello" line. */
  hideEmpty?: boolean;
  now: number;
  /** Opens a link from the bot's text. Default: the system browser. */
  openLink?: (url: string) => void;
  /** The voice settings, for a reply's Speak button. */
  voice?: PotatoVoice;
  /** Sends a message as the person (a failed step's "Try again"). */
  onSendText?: (text: string) => void;
  /** Opens the bot's computer (a failed step's "Take control"). */
  onTakeControl?: () => void;
  /** A sign-in card's Take over: takes the screen, then opens the computer. */
  onTakeOver?: () => Promise<void>;
}

// Where each thread was left when it was read further up: Settings or another bot takes the page away, and coming back lands on the same line.
const leftAt = new Map<string, number>();

export function Transcript({ bot, messages, agentLabel, transport, onChanged, onOpenPane, paneExists, followToken = 0, jumpTo = null, hideEmpty = false, now, openLink, voice, onSendText, onTakeControl, onTakeOver }: TranscriptProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const [restore] = useState(() => (jumpTo ? null : (leftAt.get(bot.id) ?? null)));
  const restoring = useRef(restore);
  const skipFirst = useRef(restore !== null);
  const pinned = useRef(restore === null);
  const [away, setAway] = useState(restore !== null);
  // The handlers the rows get never change, and read the latest ones when they are used: a row that did not change is
  // not drawn again when the thread draws (a streaming reply, a new message further down).
  const live = useRef({ onChanged, onOpenLink: openLink, onTakeOver });
  live.current = { onChanged, onOpenLink: openLink, onTakeOver };
  const stable = useMemo(
    () => ({
      onChanged: () => live.current.onChanged(),
      openLink: (url: string) => live.current.onOpenLink?.(url),
      onTakeOver: () => live.current.onTakeOver?.() ?? Promise.resolve(),
    }),
    [],
  );

  // How many replies were unread when the thread was opened (opening reads them, so `bot.unread` drops to 0 at once).
  // The "New" line stays above the first of them until the person sends something or opens another bot.
  const [seen, setSeen] = useState<{ botId: string; unread: number }>({ botId: bot.id, unread: bot.unread });
  const unread = seen.botId === bot.id ? seen.unread : bot.unread;
  useEffect(() => {
    setSeen((was) => (was.botId === bot.id ? was : { botId: bot.id, unread: bot.unread }));
  }, [bot.id, bot.unread]);
  // A reply that arrives while the person reads further up counts too.
  useEffect(() => {
    if (bot.unread > 0 && !pinned.current) setSeen((was) => (was.botId === bot.id ? { botId: bot.id, unread: Math.max(was.unread, bot.unread) } : was));
  }, [bot.id, bot.unread]);
  useEffect(() => {
    if (followToken > 0) setSeen({ botId: bot.id, unread: 0 });
  }, [followToken, bot.id]);

  const unreadId = useMemo(() => firstUnreadId(messages, unread), [messages, unread]);
  const items = useMemo(() => threadItems(messages, { now, unreadId }), [messages, now, unreadId]);

  // Each run of tool steps: the step before it (its previous attempt), and whether it is Fish's latest reply (no bot
  // text after it). Only the latest reply offers Try again or Take control.
  const { before, latest } = useMemo(() => {
    const previous = new Map<string, ToolStep | null>();
    let last: ToolStep | null = null;
    let latestKey: string | null = null;
    for (const item of items) {
      if (item.type === 'activity') {
        previous.set(item.key, last);
        last = item.steps[item.steps.length - 1] ?? null;
        latestKey = item.key;
      } else if (item.type === 'bubble' && item.side === 'bot') {
        latestKey = null;
      }
    }
    return { before: previous, latest: latestKey };
  }, [items]);

  // A reply that lands while the thread is open is read out once, when it is whole (the streaming text above is hidden
  // from a screen reader, so it is not read token by token). Opening a thread reads nothing.
  const lastMessage = messages[messages.length - 1];
  const lastSeen = useRef({ botId: bot.id, id: lastMessage?.id });
  const [said, setSaid] = useState('');
  useEffect(() => {
    const was = lastSeen.current;
    lastSeen.current = { botId: bot.id, id: lastMessage?.id };
    if (was.botId !== bot.id || was.id === lastMessage?.id) return;
    setSaid(lastMessage && lastMessage.from.kind === 'bot' && lastMessage.kind === 'text' && lastMessage.text ? `${bot.name}: ${lastMessage.text.slice(0, 240)}` : '');
  }, [bot.id, bot.name, lastMessage]);

  // Try again on the latest reply: only when it is the last line of the thread, and it answers something you wrote.
  const retry = useMemo(() => {
    const last = messages[messages.length - 1];
    if (!onSendText || !last || last.from.kind !== 'bot' || last.mid || last.kind !== 'text' || last.file || last.chart || bot.typing) return null;
    const asked = [...messages].reverse().find((m) => m.from.kind === 'you' && m.text.trim() !== '');
    return asked ? { id: last.id, text: asked.text } : null;
  }, [messages, onSendText, bot.typing]);

  // Edit on your latest message: only while the bot is not working. It is sent as a new message; nothing is rewritten.
  const editId = !bot.typing && onSendText ? lastEditable(messages)?.id : undefined;
  const editLast = useCallback((text: string) => emitEdit(bot.id, text), [bot.id]);

  // The state and the thread are read one after the other, so the saved reply can land a moment before or after the streaming
  // text goes away, and the streaming text can be a chunk behind it. The stream is the start of what is saved, so it ends in the
  // same draw as a saved bot line that began with it (a Stop adds a note to the end of the line; that still begins with it). Only
  // lines that came after the stream began count. If the saved line is late, the streaming text stays up to 400 ms.
  const kept = useRef<{ botId: string; text: string; fromId: string | undefined } | null>(null);
  const [, redraw] = useState(0);
  const lastId = messages[messages.length - 1]?.id;
  const streamed = useRef(false);
  if (bot.partial) {
    // A new stream starts here when none was running at the last draw (or the bot changed).
    if (!streamed.current || !kept.current || kept.current.botId !== bot.id) kept.current = { botId: bot.id, text: bot.partial, fromId: lastId };
    else kept.current.text = bot.partial;
  }
  streamed.current = !!bot.partial;
  const saved = (text: string): boolean => {
    const from = kept.current?.fromId;
    const at = from === undefined ? -1 : messages.findIndex((m) => m.id === from);
    // The stream's starting line is gone from the window (a long thread slid): look at the newest lines only.
    const after = at >= 0 ? messages.slice(at + 1) : messages.slice(-3);
    const same = (s: string) => s.replace(/\s+/g, ' ').trim();
    const head = same(text);
    return after.some((m) => m.from.kind === 'bot' && m.kind === 'text' && same(m.text).startsWith(head));
  };
  const held = !bot.partial && kept.current && kept.current.botId === bot.id && !saved(kept.current.text) ? kept.current.text : null;
  const streaming = bot.partial ? (bot.typing && !saved(bot.partial) ? bot.partial : null) : held;
  useEffect(() => {
    if (bot.partial || !kept.current) return;
    const timer = window.setTimeout(() => {
      kept.current = null;
      redraw((n) => n + 1);
    }, 400);
    return () => window.clearTimeout(timer);
  }, [bot.partial, bot.id]);

  useEffect(() => {
    if (skipFirst.current) {
      skipFirst.current = false;
      return;
    }
    restoring.current = null;
    pinned.current = true;
    setAway(false);
  }, [bot.id, followToken]);
  useLayoutEffect(() => {
    const el = scroller.current;
    const want = restoring.current;
    if (el && want !== null && messages.length > 0) {
      restoring.current = null;
      if (el.scrollHeight - el.clientHeight >= want) {
        el.scrollTop = want;
        return;
      }
      pinned.current = true;
      setAway(false);
    }
    if (el && pinned.current) el.scrollTop = el.scrollHeight;
  }, [messages, bot.typing, streaming, followToken]);

  // The box below grows with the text, a file chip or an error strip and shrinks this list: stay on the last line then.
  useEffect(() => {
    const el = scroller.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const watch = new ResizeObserver(() => {
      if (pinned.current) el.scrollTop = el.scrollHeight;
    });
    watch.observe(el);
    return () => watch.disconnect();
  }, []);

  // "Show reply" from a routine's history and a Search chats result: scroll that message into the middle and mark it for a moment.
  useJumpTo(scroller, jumpTo, messages, () => {
    pinned.current = false;
    setAway(true);
  });

  // Cards waiting for an answer: when one is out of view, a pill says so and takes the person to it.
  const waiting = useMemo(() => items.filter((i) => (i.type === 'decision' && !i.result) || (i.type === 'card' && i.open)).map((i) => (i as { message: PotatoMessage }).message.id), [items]);
  const waitingKey = waiting.join(',');
  const [toldAbout, setToldAbout] = useState('');
  const showNeeds = away && waiting.length > 0 && toldAbout !== waitingKey;
  // Which way the waiting card is: above the visible area (up) or below it (down).
  const [needsUp, setNeedsUp] = useState(false);
  const readNeedsDir = () => {
    const box = scroller.current;
    const card = box?.querySelector<HTMLElement>('[data-needs-you]');
    setNeedsUp(!!box && !!card && card.getBoundingClientRect().top < box.getBoundingClientRect().top);
  };
  useLayoutEffect(readNeedsDir, [waitingKey, away, messages]);
  const toCard = () => {
    const el = scroller.current?.querySelector<HTMLElement>('[data-needs-you]');
    if (!el) return;
    el.scrollIntoView?.({ block: 'center', behavior: window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
    setToldAbout(waitingKey);
  };

  const toBottom = () => {
    const el = scroller.current;
    if (!el) return;
    pinned.current = true;
    setAway(false);
    const smooth = typeof el.scrollTo === 'function' && !window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    if (smooth) el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' });
    else el.scrollTop = el.scrollHeight;
  };

  return (
    <div className="ck-potato-body-wrap">
      <div
        className="ck-scroll ck-potato-body"
        ref={scroller}
        onScroll={(e) => {
          const el = e.currentTarget;
          const near = el.scrollHeight - el.scrollTop - el.clientHeight < STICK_PX;
          pinned.current = near;
          if (near) leftAt.delete(bot.id);
          else if (restoring.current === null) leftAt.set(bot.id, el.scrollTop);
          setAway(!near);
          readNeedsDir();
        }}
      >
        <ol className="ck-potato-rows" aria-label={THREAD_COPY.messages}>
          {items.map((item) => {
            switch (item.type) {
              case 'day':
                return <DaySeparator key={item.key} label={item.label} />;
              case 'time':
                return <TimeSeparator key={item.key} label={item.label} />;
              case 'unread':
                return <UnreadDivider key={item.key} />;
              case 'activity':
                return (
                  <ToolActivity
                    key={item.key}
                    steps={item.steps}
                    before={before.get(item.key) ?? null}
                    onSendText={item.key === latest ? onSendText : undefined}
                    onTakeControl={item.key === latest ? onTakeControl : undefined}
                  />
                );
              default:
                return (
                  <MessageRow
                    key={item.message.id}
                    row={item}
                    botId={bot.id}
                    botName={bot.name}
                    agentLabel={agentLabel}
                    transport={transport}
                    onChanged={stable.onChanged}
                    onOpenPane={item.message.kind === 'helper_result' ? onOpenPane : undefined}
                    paneExists={item.message.kind === 'helper_result' ? paneExists : undefined}
                    now={now}
                    openLink={openLink ? stable.openLink : undefined}
                    voice={voice}
                    onTakeOver={onTakeOver ? stable.onTakeOver : undefined}
                    onRetry={retry && retry.id === item.message.id ? () => onSendText?.(retry.text) : undefined}
                    onEdit={editId === item.message.id ? () => editLast(item.message.text) : undefined}
                  />
                );
            }
          })}
        </ol>
        {bot.work && bot.work.steps.length > 0 ? <WorkSteps run={bot.work} /> : bot.typing && !streaming && <TypingRow name={bot.name} onStop={() => void transport.stopBot(bot.id).then(onChanged, () => {})} />}
        {streaming && (
          <ol className="ck-potato-rows" aria-hidden="true">
            <li className="ck-potato-line ck-potato-line--bot is-first">
              <div className="ck-potato-bubble ck-potato-bubble--bot ck-potato-bubble--md ck-potato-bubble--live" data-testid="streaming-reply">
                <ChatMarkdown text={streaming} onOpenLink={openLink} />
              </div>
            </li>
          </ol>
        )}
        {messages.length === 0 && !bot.typing && !hideEmpty && <p className="ck-sub ck-potato-empty">{THREAD_COPY.empty(bot.name)}</p>}
      </div>
      <p className="ck-potato-sr" role="status" aria-live="polite">
        {said}
      </p>
      {showNeeds && (
        <button type="button" className="ck-potato-jump ck-potato-jump--needs" onClick={toCard}>
          <span data-testid="needs-arrow" data-dir={needsUp ? 'up' : 'down'} style={{ display: 'inline-flex', transform: needsUp ? 'rotate(180deg)' : undefined }}>
            <ThreadIcon name="arrow-down" size={13} />
          </span>
          <span>{THREAD_COPY.needsAnswer(waiting.length)}</span>
        </button>
      )}
      {away && !showNeeds && (
        <button type="button" className="ck-potato-jump" onClick={toBottom}>
          <ThreadIcon name="arrow-down" size={13} />
          <span>{THREAD_COPY.jump}</span>
        </button>
      )}
    </div>
  );
}
