// The "New look" (Labs `potato_duet_enabled`): which face a helper's avatar shows and which shape and colour it gets.
// Plain functions, so the tests need no page. The avatar component only draws what these return.
import type { ListStatus } from './potato-list';

export type FaceState = 'idle' | 'working' | 'waiting' | 'thinking' | 'blocked' | 'done';

/** Working -> working, Needs your OK -> waiting, Stopped or limit or error -> blocked, else idle. */
// "Ready for review" -> done is not mapped: Ready is not a list status yet (the done face is drawn, nothing picks it).
export function faceFor(status: ListStatus | null | undefined): FaceState {
  switch (status) {
    case 'working':
      return 'working';
    case 'needs':
      return 'waiting';
    case 'error':
    case 'paused':
      return 'blocked';
    default:
      return 'idle';
  }
}

export const AVATAR_SHAPES = ['cloud', 'cat', 'bear', 'ghost', 'robot', 'bunny', 'pebble', 'drop', 'mushroom'] as const;
export type AvatarShape = (typeof AVATAR_SHAPES)[number];
/** Soft, mid-light colours: white eyes read on every one, in light and dark. */
export const AVATAR_COLORS = ['#d5795c', '#6e9a7b', '#6c8fb8', '#9480ba', '#c49a3c', '#c0708f', '#5f9ea5'] as const;
const TILTS = [-3, 2, -2, 3, -1] as const;

/** FNV-1a: the same id always gives the same number. */
export function hashSeed(seed: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < seed.length; i++) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h >>> 0;
}

/** Shape, colour and tilt of a helper, from its id (or name): stable across runs. */
export function avatarLook(seed: string): { shape: AvatarShape; color: string; tilt: number } {
  const h = hashSeed(seed);
  return { shape: AVATAR_SHAPES[h % AVATAR_SHAPES.length]!, color: AVATAR_COLORS[(h >>> 8) % AVATAR_COLORS.length]!, tilt: TILTS[(h >>> 16) % TILTS.length]! };
}
