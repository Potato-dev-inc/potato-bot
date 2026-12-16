// A bot drawn as a potato character: one of eight shapes (from its id) in its theme colour (also from its id).
// Decorative: the name is always written next to it, so the drawing is hidden from screen readers. No hooks, no timers.
import { memo, type CSSProperties, type ReactNode } from 'react';
import { POTATO_SHAPES, botShapeIndex } from '../../../lib/potato-characters';
import { botColorIndex } from '../../../lib/themes';
import { mentionWord } from '../../../lib/potato-composer';
import '../../../styles/potato-characters.css';

const EYE_RX = 2.3;
const EYE_RY = 2.8;
/** The most characters a group pile shows. */
export const CLUSTER_MAX = 4;

export interface PotatoCharacterProps {
  /** The bot's id: picks the shape and the colour. */
  id: string;
  /** Width and height in px. */
  size: number;
  /** The bot is typing: the character bobs (not under reduced motion). */
  working?: boolean;
  style?: CSSProperties;
}

export const PotatoCharacter = memo(function PotatoCharacter({ id, size, working = false, style }: PotatoCharacterProps) {
  const index = botShapeIndex(id);
  const shape = POTATO_SHAPES[index]!;
  const color = botColorIndex(id);
  return (
    <svg
      className={working ? 'pf is-working' : 'pf'}
      data-shape={index}
      data-bot={color}
      aria-hidden="true"
      focusable="false"
      width={size}
      height={size}
      viewBox="0 0 48 48"
      style={{ '--pf': `var(--bot-${color})`, ...style } as CSSProperties}
    >
      {shape.line && <path className="pf-line" d={shape.line} />}
      {shape.extra && <path className="pf-extra" d={shape.extra} />}
      <path className="pf-body" d={shape.body} />
      {shape.spots && <path className="pf-spots" d={shape.spots} />}
      {shape.seam && <path className="pf-seam" d={shape.seam} />}
      <g className="pf-eyes">
        {shape.eyes.map(([x, y], i) => (
          <ellipse key={i} className="pf-eye" cx={x} cy={y} rx={EYE_RX} ry={EYE_RY} />
        ))}
        {shape.eyes.map(([x, y], i) => (
          <circle key={`g${i}`} className="pf-glint" cx={x - 0.8} cy={y - 1} r={0.85} />
        ))}
      </g>
      {shape.mouth && <path className={shape.mouth.endsWith('Z') ? 'pf-mouth' : 'pf-mouth pf-mouth--line'} d={shape.mouth} />}
    </svg>
  );
});

/** Where each character of a pile sits, as fractions of the pile's size: [left, top, size]. Back ones first. */
const PILES: readonly (readonly (readonly [number, number, number])[])[] = [
  [],
  [[0.08, 0.08, 0.84]],
  [
    [0, 0.14, 0.64],
    [0.36, 0.24, 0.64],
  ],
  [
    [0.21, 0, 0.58],
    [0, 0.4, 0.58],
    [0.42, 0.42, 0.58],
  ],
  [
    [0.02, 0, 0.54],
    [0.44, 0.02, 0.54],
    [0, 0.44, 0.54],
    [0.46, 0.46, 0.54],
  ],
];

export interface CharacterClusterProps {
  /** The group's bots, in order. Only the first four are drawn. */
  ids: readonly string[];
  /** The pile's width and height in px (a row: each character's size). */
  size: number;
  /** A row of overlapping characters instead of a pile (a narrow place, like the chat header). */
  row?: boolean;
  /** These bots are typing. */
  working?: readonly string[];
}

/** A group as its members' characters: a little pile of up to four, overlapping. */
export function CharacterCluster({ ids, size, row = false, working }: CharacterClusterProps) {
  const shown = ids.slice(0, CLUSTER_MAX);
  if (row) {
    return (
      <span className="pf-row" aria-hidden="true" style={{ '--pf-lap': `${-Math.round(size * 0.28)}px` } as CSSProperties}>
        {shown.map((id) => (
          <PotatoCharacter key={id} id={id} size={size} working={working?.includes(id)} />
        ))}
      </span>
    );
  }
  const spots = PILES[shown.length]!;
  return (
    <span className="pf-pile" aria-hidden="true" style={{ width: size, height: size }}>
      {shown.map((id, i) => {
        const [left, top, scale] = spots[i]!;
        return <PotatoCharacter key={id} id={id} size={Math.round(size * scale)} style={{ left: `${left * 100}%`, top: `${top * 100}%` }} />;
      })}
    </span>
  );
}

const escapeRe = (s: string): string => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** Message text with each `@BotName` of these bots turned into a chip: the bot's small character, then the name. */
export function mentionChips(text: string, bots: readonly { id: string; name: string }[]): ReactNode {
  const words = new Map(bots.filter((b) => b.name.trim() !== '').map((b) => [mentionWord(b).toLowerCase(), b]));
  if (words.size === 0 || !text.includes('@')) return text;
  // Not inside a word, a mail address or a link. Longest first, so "@Research helper" is not cut short by a bot called "Research".
  const pattern = new RegExp(`(?<![\\p{L}\\p{N}_.@/])(${[...words.keys()].sort((a, b) => b.length - a.length).map(escapeRe).join('|')})(?![\\p{L}\\p{N}_])`, 'giu');
  const parts = text.split(pattern);
  if (parts.length === 1) return text;
  return parts.map((part, i) => {
    const bot = i % 2 === 1 ? words.get(part.toLowerCase()) : undefined;
    if (!bot) return part;
    return (
      <span key={i} className="ck-potato-mention" style={{ '--pf': `var(--bot-${botColorIndex(bot.id)})` } as CSSProperties}>
        <PotatoCharacter id={bot.id} size={14} />
        {part}
      </span>
    );
  });
}
