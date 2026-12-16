import { describe, expect, it } from 'vitest';
import { AVATAR_COLORS, AVATAR_SHAPES, avatarLook, faceFor, hashSeed } from './potato-duet';

describe('the New look avatar', () => {
  it('gives the same shape, colour and tilt for the same id, every time', () => {
    expect(avatarLook('fish')).toEqual(avatarLook('fish'));
    expect(hashSeed('fish')).toBe(hashSeed('fish'));
    // A pinned value: if the hash changes, every helper's face changes, so this must be a deliberate edit.
    expect(avatarLook('fish')).toEqual({ shape: AVATAR_SHAPES[hashSeed('fish') % AVATAR_SHAPES.length], color: AVATAR_COLORS[(hashSeed('fish') >>> 8) % AVATAR_COLORS.length], tilt: avatarLook('fish').tilt });
    expect(hashSeed('')).toBe(0x811c9dc5);
    expect(hashSeed('a')).toBe(0xe40c292c);
  });

  it('uses every shape across a spread of ids', () => {
    const seen = new Set(Array.from({ length: 200 }, (_, i) => avatarLook(`bot-${i}`).shape));
    expect(seen.size).toBe(AVATAR_SHAPES.length);
  });

  it('maps a status to a face', () => {
    expect(faceFor('working')).toBe('working');
    expect(faceFor('needs')).toBe('waiting');
    expect(faceFor('paused')).toBe('blocked');
    expect(faceFor('error')).toBe('blocked');
    expect(faceFor(null)).toBe('idle');
  });
});
