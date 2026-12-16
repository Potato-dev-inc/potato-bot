// A helper's face in the "New look": one soft shape (picked from its id) with two big white eyes that show its state.
// Decorative like PotatoCharacter: the name is always written next to it. No hooks, no timers, no animation.
import { createContext, memo, useContext, type CSSProperties, type ReactNode } from 'react';
import { avatarLook, type AvatarShape, type FaceState } from '../../../lib/potato-duet';
import { PotatoCharacter } from './PotatoCharacter';
import '../../../styles/potato-duet.css';

/** True while the Labs switch "New look" is on (the page provides it). */
export const DuetContext = createContext(false);
export const useDuet = (): boolean => useContext(DuetContext);

const INK = '#2a2622';

const SHAPES: Record<AvatarShape, ReactNode> = {
  cloud: <path fill="currentColor" d="M9.5 28a7.5 7.5 0 0 1-2.3-14.6 9 9 0 0 1 17.6 0A7.5 7.5 0 0 1 22.5 28z" />,
  cat: <path fill="currentColor" stroke="currentColor" strokeWidth="2" strokeLinejoin="round" d="M5 4.5l7 4.5h8l7-4.5V19a11 9.5 0 0 1-22 0z" />,
  bear: (
    <g fill="currentColor">
      <circle cx="7.5" cy="8" r="4.5" />
      <circle cx="24.5" cy="8" r="4.5" />
      <circle cx="16" cy="17.5" r="12" />
    </g>
  ),
  ghost: <path fill="currentColor" d="M5 29.5V14.5a11 11 0 0 1 22 0v15l-3.7-3-3.6 3-3.7-3-3.7 3-3.6-3z" />,
  robot: (
    <g fill="currentColor">
      <rect x="5" y="8" width="22" height="20.5" rx="6.5" />
      <rect x="2" y="14.5" width="4" height="7" rx="2" />
      <rect x="26" y="14.5" width="4" height="7" rx="2" />
      <rect x="15" y="3.5" width="2" height="6" />
      <circle cx="16" cy="3.5" r="2.3" />
    </g>
  ),
  bunny: (
    <g fill="currentColor">
      <ellipse cx="11" cy="7" rx="3.2" ry="6.5" />
      <ellipse cx="21" cy="7" rx="3.2" ry="6.5" />
      <ellipse cx="16" cy="19" rx="12" ry="10.5" />
    </g>
  ),
  pebble: <rect x="3" y="4" width="26" height="25" rx="11" fill="currentColor" />,
  drop: <path fill="currentColor" d="M16 2.5C16 2.5 5 14 5 20.5a11 11 0 0 0 22 0C27 14 16 2.5 16 2.5z" />,
  mushroom: (
    <g fill="currentColor">
      <path d="M16 3C8 3 2.5 9 2.5 15.5c0 2 1.5 3 3.5 3h20c2 0 3.5-1 3.5-3C29.5 9 24 3 16 3z" />
      <rect x="10" y="16" width="12" height="12.5" rx="4" />
    </g>
  ),
};

const WHITE_EYES = (r: number) => (
  <>
    <circle cx="11.2" cy="16.5" r={r} fill="#fff" />
    <circle cx="20.8" cy="16.5" r={r} fill="#fff" />
  </>
);
const pupils = (dx: number, dy: number, r = 2.3) => (
  <>
    <circle cx={11.2 + dx} cy={16.5 + dy} r={r} fill={INK} />
    <circle cx={20.8 + dx} cy={16.5 + dy} r={r} fill={INK} />
  </>
);

const EYES: Record<FaceState, ReactNode> = {
  idle: (
    <>
      {WHITE_EYES(4.6)}
      {pupils(0.6, 0.8)}
    </>
  ),
  working: (
    <>
      {WHITE_EYES(4.6)}
      {pupils(2.2, 0)}
    </>
  ),
  waiting: (
    <>
      {WHITE_EYES(4.6)}
      {pupils(0, 1.6)}
      <path fill="currentColor" d="M5.8 17a5.4 5.4 0 0 1 10.8 0zM15.4 17a5.4 5.4 0 0 1 10.8 0z" />
    </>
  ),
  thinking: (
    <>
      {WHITE_EYES(4.6)}
      {pupils(1.2, -2)}
      <g fill="currentColor">
        <circle cx="27.5" cy="5.5" r="2.4" />
        <circle cx="31" cy="1.5" r="1.5" />
      </g>
    </>
  ),
  blocked: (
    <>
      {WHITE_EYES(5.3)}
      {pupils(0, 0, 1.7)}
      <circle cx="26" cy="26" r="5.5" fill="#d8473a" stroke="#fff" strokeWidth="1.2" />
      <path d="M26 22.8v3.6M26 28.9v.1" stroke="#fff" strokeWidth="1.9" strokeLinecap="round" />
    </>
  ),
  done: <path d="M7.2 18.2q4-5.6 8 0M16.8 18.2q4-5.6 8 0" fill="none" stroke="#fff" strokeWidth="2.5" strokeLinecap="round" />,
};

export interface HelperAvatarProps {
  /** The helper's id (or name): picks the shape and the colour. */
  id: string;
  /** Width and height in px (16 to 64). */
  size?: number;
  state?: FaceState;
}

export const HelperAvatar = memo(function HelperAvatar({ id, size = 32, state = 'idle' }: HelperAvatarProps) {
  const { shape, color, tilt } = avatarLook(id);
  return (
    <svg className="ck-potato-ava" data-shape={shape} data-face={state} aria-hidden="true" focusable="false" width={size} height={size} viewBox="0 0 32 32" style={{ color, rotate: `${tilt}deg` } as CSSProperties}>
      {SHAPES[shape]}
      {EYES[state]}
    </svg>
  );
});

/** The avatar a bot gets: the new face while "New look" is on, the potato character otherwise. */
export function BotAvatar({ id, size, working, state }: { id: string; size: number; working?: boolean; state?: FaceState }) {
  return useDuet() ? <HelperAvatar id={id} size={size} state={state ?? (working ? 'working' : 'idle')} /> : <PotatoCharacter id={id} size={size} working={working} />;
}
