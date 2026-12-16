// Every English error sentence in the zh-TW list is still written by the Rust Spaces code, so a reworded sentence cannot go stale.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { spacesErrorText } from '../lib/spaces';
import { ZH_TW_SPACES_ERRORS } from './zh-TW.spaces-errors';

const RUST = join(__dirname, '../../src-tauri/src/spaces');
function rustFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? rustFiles(join(dir, e.name)) : /\.rs$/.test(e.name) && !/_tests\.rs$/.test(e.name) ? [join(dir, e.name)] : []));
}

describe('zh-TW Spaces errors', () => {
  afterEach(() => resetLocaleForTests());

  it('every key is still in the Rust Spaces code', () => {
    const rust = rustFiles(RUST).map((f) => readFileSync(f, 'utf8')).join('\n');
    for (const key of Object.keys(ZH_TW_SPACES_ERRORS)) {
      // {name} in a key may be {MAX_CHANNELS} or {e} in Rust.
      const rx = new RegExp(key.split(/\{\w+\}/).map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('[^"]*'));
      expect(rx.test(rust), key).toBe(true);
    }
  });

  it('stays English by default and translates in zh-TW, with the changing parts filled in', () => {
    expect(spacesErrorText('Write something first.')).toBe('Write something first.');
    setLocalePref('zh-TW');
    expect(spacesErrorText('Write something first.')).toBe('請先寫點東西。');
    expect(spacesErrorText('There is already a channel called #books.')).toBe('已經有一個叫 #books 的頻道了。');
    expect(spacesErrorText('This space has 20 channels. Archive one first.')).toBe('這個空間已有 20 個頻道。請先封存一個。');
    expect(spacesErrorText('This message was not accepted: too big.')).toBe('這則訊息沒有被接受：too big。');
    expect(spacesErrorText('Three invites are already open. Cancel one first.')).toContain('三個');
    expect(spacesErrorText('Something nobody wrote.')).toBe('Something nobody wrote.');
  });
});
