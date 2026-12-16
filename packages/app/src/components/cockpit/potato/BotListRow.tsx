// One row of the bot list: face, name, App tag, time, the last message, a status line (a pill, or the working dots),
// the mood word and an unread dot. Its "..." button and its right-click open the row menu (only when the page gave the
// list actions). In the strip only the face is left, with a dot for a bot that needs you (or a "!" for an error).
import { memo, useEffect, useState } from 'react';
import type { AvatarId } from '../../../lib/companion';
import { moodWord, type PotatoBotView } from '../../../lib/potato';
import { listStatus, listTime, LIST_COPY, needsYou, type ListStatus } from '../../../lib/potato-list';
import { listNextLine, tauriRoutinesTransport, type ListNextLine, type RoutineView, type RoutinesTransport } from '../../../lib/potato-routines';
import { previewLine } from '../../../lib/potato-thread';
import { BotAvatar, useDuet } from './HelperAvatar';
import { Glyph } from './ui/Glyph';
import { faceFor } from '../../../lib/potato-duet';
import { DotSpinner } from '../DotSpinner';
import { StatusPill } from './ui/StatusPill';
import { t } from '../../../lib/i18n';
import { botColorIndex } from '../../../lib/themes';

export interface BotListRowProps {
  bot: PotatoBotView;
  avatar: AvatarId;
  active: boolean;
  mini: boolean;
  /** A large face with the name under it (the favourites on top of the list). Like the strip, it has no second line. */
  tile?: boolean;
  now: number;
  /** The row menu exists (the page gave the list actions). */
  menu: boolean;
  /** This row's menu is open. */
  menuOpen: boolean;
  onOpen: (botId: string) => void;
  /** Opens the row menu at a point on the screen. */
  onMenu: (botId: string, x: number, y: number) => void;
  /** Where the bot's routines come from (the desktop app by default). */
  routines?: RoutinesTransport;
}

function BotListRowView({ bot, active, mini, tile = false, now, menu, menuOpen, onOpen, onMenu, routines = tauriRoutinesTransport }: BotListRowProps) {
  const status = listStatus(bot);
  const duet = useDuet();
  const statusWord = status ? LIST_COPY.status[status] : null;
  const [botRoutines, setBotRoutines] = useState<RoutineView[]>([]);
  // The strip shows no second line, so only the full row asks for the routines. A new run (lastAt) asks again.
  useEffect(() => {
    if (mini || tile) return;
    let live = true;
    routines.list(bot.id).then(
      (rows) => live && setBotRoutines(rows),
      () => live && setBotRoutines([]),
    );
    return () => {
      live = false;
    };
  }, [routines, bot.id, bot.lastAt, mini, tile]);
  const compact = mini || tile;
  const nextLine = compact ? null : listNextLine(status, botRoutines, now);
  const classes = [tile ? 'ck-potato-tile' : 'ck-row', 'ck-potato-conv', active && 'is-active', bot.unread > 0 && 'is-unread', needsYou(status) && 'is-needs'];
  return (
    <div className={`ck-potato-row-wrap${menu ? ' has-menu' : ''}${menuOpen ? ' is-menu-open' : ''}`}>
      <button
        type="button"
        className={classes.filter(Boolean).join(' ')}
        data-bot={botColorIndex(bot.id)}
        aria-current={active ? 'true' : undefined}
        aria-label={compact ? (statusWord ? t('{name}, {status}', { name: bot.name, status: statusWord }) : bot.name) : undefined}
        title={compact ? bot.name : undefined}
        onClick={() => onOpen(bot.id)}
        onContextMenu={(e) => {
          if (!menu) return;
          e.preventDefault();
          onMenu(bot.id, e.clientX, e.clientY);
        }}
      >
        <span className={tile ? 'ck-potato-tile-face' : 'ck-potato-conv-face'}>
          <BotAvatar id={bot.id} size={tile ? 46 : mini ? 30 : 36} working={bot.typing} state={faceFor(status)} />
          {compact && <StripMark status={status} unread={bot.unread} duet={duet} />}
        </span>
        {tile && <span className="ck-potato-tile-name ck-row-title">{bot.name}</span>}
        {!compact && (
          <span className="ck-potato-conv-main">
            <span className="ck-potato-conv-top">
              <span className="ck-row-title">{bot.name}</span>
              <span className="ck-potato-tag">{t('App')}</span>
              {bot.lastAt !== null && <span className="ck-potato-time">{listTime(bot.lastAt, now)}</span>}
            </span>
            <span className="ck-potato-conv-bottom">
              <span className="ck-potato-last">{bot.lastLine ? previewLine(bot.lastLine) : t('No messages yet')}</span>
              {bot.unread > 0 && <span className="ck-potato-dot" role="img" aria-label={t('{n} unread', { n: bot.unread })} />}
              {duet && active && (
                <span className="ck-potato-open-check" aria-hidden="true">
                  <Glyph name="check" size={14} />
                </span>
              )}
            </span>
            {(status || nextLine || bot.mood) && (
              <span className="ck-potato-conv-status">
                {nextLine ? <NextLine line={nextLine} /> : status && <StatusLine status={status} />}
                {bot.mood && <span className="ck-potato-mood-word">{moodWord(bot.mood.mood)}</span>}
              </span>
            )}
          </span>
        )}
      </button>
      {menu && !compact && (
        <button
          type="button"
          className="ck-potato-more"
          aria-label={LIST_COPY.more(bot.name)}
          aria-haspopup="menu"
          aria-expanded={menuOpen}
          title={LIST_COPY.more(bot.name)}
          onClick={(e) => {
            const r = e.currentTarget.getBoundingClientRect();
            onMenu(bot.id, r.right, r.bottom);
          }}
        >
          …
        </button>
      )}
    </div>
  );
}

/** A row draws again only when its bot, its look or the minute changed (the handlers the list passes are stable). */
export const BotListRow = memo(BotListRowView);

/** The strip's mark: a dot for "needs you", a ringed "!" for an error, else the unread dot. */
function StripMark({ status, unread, duet = false }: { status: ListStatus | null; unread: number; duet?: boolean }) {
  // The new look: the same ring as the list's status word, in the corner.
  if (duet && status !== 'error' && (needsYou(status) || status === 'working')) return <i className={`ck-potato-ring ck-potato-ring--corner is-${status === 'working' ? 'working' : 'needs'}`} role="img" aria-label={status ? LIST_COPY.status[status] : undefined} />;
  if (status === 'error') return <span className="ck-potato-alert-dot" role="img" aria-label={LIST_COPY.status.error}>!</span>;
  if (needsYou(status)) return <span className="ck-potato-dot ck-potato-dot--corner ck-potato-dot--needs" role="img" aria-label={LIST_COPY.status.needs} />;
  if (unread > 0) return <span className="ck-potato-dot ck-potato-dot--corner" role="img" aria-label={t('{n} unread', { n: unread })} />;
  return null;
}

/** The grey second line under the name: "Waiting for you" with the one accent dot, "Thinking...", "Paused" or "Next: ...". */
export function NextLine({ line }: { line: ListNextLine }) {
  if (useDuet() && (line.tone === 'working' || line.tone === 'needs')) return <RingWord tone={line.tone} word={line.text} />;
  if (line.tone === 'working') {
    return (
      <span className="ck-potato-status ck-potato-status--working">
        <span aria-hidden="true">
          <DotSpinner status="running" size={3} />
        </span>
        {line.text}
      </span>
    );
  }
  return (
    <span className="ck-potato-status">
      {line.tone === 'needs' && <span className="ck-potato-dot" aria-hidden="true" style={{ background: 'var(--accent)' }} />}
      {line.text}
    </span>
  );
}

/** The status line under the preview. Monochrome: weight, a pill, the dots. */
export function StatusLine({ status }: { status: ListStatus }) {
  const duet = useDuet();
  if (duet) return <RingWord tone={status} word={LIST_COPY.status[status]} />;
  switch (status) {
    case 'working':
      return (
        <span className="ck-potato-status ck-potato-status--working">
          <span aria-hidden="true">
            <DotSpinner status="running" size={3} />
          </span>
          {LIST_COPY.status.working}
        </span>
      );
    case 'needs':
      return <StatusPill tone="strong" st="wait">{LIST_COPY.status.needs}</StatusPill>;
    case 'error':
      return (
        <StatusPill tone="quiet" st="error">
          <svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
            <circle cx="8" cy="8" r="6.5" />
            <path d="M8 4.5v4.25M8 11.25v.01" />
          </svg>
          {LIST_COPY.status.error}
        </StatusPill>
      );
    case 'paused':
      return <StatusPill tone="dim" st="asleep">{LIST_COPY.status.paused}</StatusPill>;
  }
}

/** The "New look" status: a small ring and one coloured word (working: dashed ring, needs: ring with a dot). */
export function RingWord({ tone, word }: { tone: string; word: string }) {
  return (
    <span className={`ck-potato-st is-${tone}`}>
      <i className="ck-potato-ring" aria-hidden="true" />
      {word}
    </span>
  );
}
