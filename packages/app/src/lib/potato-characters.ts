// The eight potato characters a bot can be drawn as (our own art, based on the Potato mascot: a lumpy body, wide-set dot eyes).
// Each is drawn in a 48 x 48 box in ONE colour (the bot's theme colour); the eyes, mouth and skin spots are dark ink on top.
// A bot's shape comes from its id, like its colour (lib/themes botColorIndex), so it is the same everywhere and across restarts.

export interface PotatoShape {
  name: string;
  /** The potato itself: one closed path. */
  body: string;
  /** Extra filled bits in the body colour (a tuft, a leaf, a pom-pom). */
  extra?: string;
  /** Stroked bits in the body colour (sprouts). */
  line?: string;
  /** Eye centres. */
  eyes: readonly [readonly [number, number], readonly [number, number]];
  /** Dark filled bits: the mouth. */
  mouth?: string;
  /** Faint dark bits: skin spots (a potato's own "eyes"). */
  spots?: string;
  /** A faint dark line (a hat brim, a crack). */
  seam?: string;
}

const dot = (x: number, y: number, r: number): string => `M${x - r} ${y}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0Z`;

export const POTATO_SHAPES: readonly PotatoShape[] = [
  {
    name: 'King',
    body: 'M7 28C6 19 13 14 24 14C35 14 42 19 41 29C40 38 33 42 23 42C13 42 8 36 7 28Z',
    extra: 'M17 16L18 8L22 12.5L25.5 6L29 12.5L33 8L33 16Z',
    eyes: [[17, 27], [32, 27]],
    spots: dot(36.5, 34, 1.1) + dot(11.5, 33, 0.9),
    mouth: 'M21 33C23 32 27 32 29 33C29 35.5 21 35.5 21 33Z',
  },
  {
    name: 'Russet',
    body: 'M15 20C15 12 20 7 26 8C33 9 36 15 36 23C36 28 38 31 37 36C36 42 29 44 22 43C15 42 11 38 12 32C12.5 27 15 25 15 20Z',
    line: 'M27 8.5C27 5.5 28.5 3.5 31.5 3',
    eyes: [[19, 26], [30, 26]],
    mouth: 'M22.5 31.5C23.8 32.7 25.2 32.7 26.5 31.5',
    spots: dot(30, 15, 1.2) + dot(18, 37, 1.1) + dot(31, 38, 0.9),
  },
  {
    name: 'Sweet',
    body: 'M3 28C3 20 11 15 22 15C32 15 40 17 44 21C46.5 23.5 46 27 43 29.5C38 34 31 39 21 39C11 39 3 35 3 28Z',
    eyes: [[13, 26], [25, 26]],
    mouth: 'M17 31.5C18.3 32.8 19.7 32.8 21 31.5',
    spots: dot(37, 23.5, 1.2) + dot(33, 30, 1) + dot(40, 27, 0.8),
  },
  {
    name: 'Beanie',
    body: 'M9 28C8 19 14 13 24 13C34 13 40 19 39 28C38 37 32 43 23 43C14 43 10 37 9 28Z',
    extra: dot(24, 10, 4.2),
    eyes: [[18, 30], [30, 30]],
    seam: 'M10.5 23C17 20 31 20 37.5 23',
    mouth: 'M22 36C23.3 37.2 24.7 37.2 26 36',
  },
  {
    name: 'Bean',
    body: 'M14 12C21 6 33 8 37 16C41 24 39 35 32 40C25 44 14 43 11 37C8 32 14 29 15 25C16 21 9 17 14 12Z',
    line: 'M27 9C27 6 29 4 32 4',
    eyes: [[23, 21], [33, 23]],
    spots: dot(22, 35, 1.2) + dot(29, 33, 1),
  },
  {
    name: 'Wedge',
    body: 'M15 9C20 6 29 6 34 9C36 19 37 31 35 40C29 43 19 43 13 40C11 31 13 19 15 9Z',
    eyes: [[19, 21], [29, 21]],
    mouth: 'M21 27C23 26.2 25 26.2 27 27C27 29.3 21 29.3 21 27Z',
    seam: 'M16 13C21 11.5 28 11.5 33 13',
    spots: dot(31, 35, 1.1) + dot(18, 37, 0.9),
  },
  {
    name: 'Twin',
    body: 'M4 29C4 21 10 16 18 17C22 17.5 24 19 27 17C31 13 40 13 43 19C46 26 42 33 36 33C32 33 31 35 28 38C23 43 11 43 6 37C4.5 34.5 4 32 4 29Z',
    eyes: [[12, 28], [23, 29]],
    mouth: 'M15.5 33.5C17 34.8 18.5 34.8 20 33.5',
    spots: dot(36, 21, 1.3) + dot(39, 27, 1) + dot(33, 27, 0.9),
  },
  {
    name: 'Sprout',
    body: 'M5 31C5 23 12 19 24 19C36 19 43 23 43 31C43 38 36 42 24 42C12 42 5 38 5 31Z',
    line: 'M24 20L24 12',
    extra: 'M24 13C20 13 16.5 10.5 16 6C20.5 6 23.5 9 24 13ZM24 13C24.5 9 27.5 6 32 6C31.5 10.5 28 13 24 13Z',
    eyes: [[16, 30], [32, 30]],
    mouth: 'M21.5 34C23 35 25 35 26.5 34C26.5 36.6 21.5 36.6 21.5 34Z',
  },
];

/** Which of the eight shapes a bot is: "0".."7", from its id. Mixed differently from the colour hash, so every colour meets every shape. */
export function botShapeIndex(id: string): number {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 16777619);
  h ^= h >>> 15;
  h = Math.imul(h, 0x2c1b3c6d);
  h ^= h >>> 12;
  return (h >>> 0) % POTATO_SHAPES.length;
}
