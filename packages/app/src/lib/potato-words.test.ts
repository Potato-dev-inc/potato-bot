// The word guard: the first-five-minutes screens say Helper / Team / Today / Notes / Watch / Its computer, never the old
// words (bot, wake me when, notebook, sandbox, Lend an App, Computer mode, group chat). It reads the phone's English
// strings, the t('...') literals of the Tier 1 PC files (through the coverage test's scanFile, not a raw regex), and the
// exported copy objects. A string that must keep an old word goes in ALLOW with the reason; nothing else passes.
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
// @ts-expect-error the phone page is plain JS with no types
import { en } from '../../phone/i18n.js';
import { resetLocaleForTests } from './i18n';
import { scanFile } from '../locales/zh-TW.coverage.test';
import { STARTERS, STARTER_COPY } from './potato-starters';
import { LIST_COPY } from './potato-list';
import { PANEL_COPY, PANEL_TABS, TAB_INTRO } from './potato-panel';
import { THREAD_COPY } from './potato-thread';
import { ROOM_COPY } from './potato-rooms';

const BANNED = [/\b[Bb]ots?\b(?<!Potato Bot)/, /Wake me when/i, /notebooks?/i, /sandbox/i, /Lend an App/i, /Computer mode/i, /group chat/i, /wake-?ups?/i];
// {placeholders} are variable names, not words on screen.
const bad = (s: string) => BANNED.some((re) => re.test(s.replace(/Potato Bot/g, 'Potato').replace(/{[^}]*}/g, '')));

/** Strings that keep an old word on purpose. Exact text, one reason each. */
const ALLOW: Record<string, string> = {
  // The Rust side wrote these sentences; the app maps them by their English text, so they cannot change here.
  'Give the group a name.': 'mirrors a Rust user message',
  'Use 60 characters or fewer.': 'mirrors a Rust user message',
  'Pick at least 2 bots.': 'mirrors a Rust user message',
  'A group can have up to 10 bots.': 'mirrors a Rust user message',
  'Each bot can be in a group once.': 'mirrors a Rust user message',
  'Use letters, numbers, - or _ (up to 40).': 'mirrors a Rust user message',
  // Phone sentences that quote a PC setting by its name; the PC row keeps that name until Tier 2.
  'This code was already used or has run out. On your PC open Settings > Phone and press Get a new code, then scan it with this phone. Away from home? Turn on Use my bot away from home on your PC first.': 'quotes the PC Settings row Use my bot away from home',
  "To control from this phone, turn on “Can control the bot's computer” for it in Settings > Phone on your PC.": "quotes the PC Settings row Can control the bot's computer",
  bot: "Spaces keeps its words: the small tag on a bot in a Space",
  'Pick 2 to 10 bots that still exist.': 'mirrors a Rust user message',
  'POTATO_ROOM_BOTS: Keep at least one bot on in this group.': 'the fake transport repeats a Rust user message',
  '{name} has no computer here. Turn on Sandbox in Settings > Potato Bot > Labs.': 'names the Labs row that is still called Sandbox in SandboxRows.tsx (Tier 2)',
};

const PC_TIER1 = [
  'lib/potato-list.ts', 'lib/potato-rooms.ts', 'lib/potato-panel.ts', 'lib/potato-palette.ts', 'lib/potato-starters.ts', 'lib/potato-firstrun.ts', 'lib/potato-thread.ts',
  ...['BotList', 'Welcome', 'LifeTab', 'WatchesSection', 'HelperCard', 'StarterPicker', 'NewGroupSheet', 'ThreadHeader', 'ComputerBanner'].map((n) => `components/cockpit/potato/${n}.tsx`),
];

const walk = (o: unknown, out: string[] = []): string[] => {
  if (typeof o === 'string') out.push(o);
  else if (o && typeof o === 'object') for (const v of Object.values(o)) walk(v, out);
  return out;
};

describe('the word guard', () => {
  it('phone: every English string (except persona and mood) uses the new words', () => {
    const hits = Object.entries(en as Record<string, string>)
      .filter(([k]) => !/^(persona|mood)\./.test(k))
      .filter(([, v]) => typeof v === 'string' && bad(v) && !(v in ALLOW))
      .map(([k, v]) => `${k}: ${v}`);
    expect(hits).toEqual([]);
  });

  it('phone: the old-sense helper (a local agent) is "agent", and the list says Helpers and Teams', () => {
    const p = en as Record<string, string>;
    expect(p['tool.ask_helper']).toBe('Asked an agent');
    expect([p['list.title'], p['tabs.bots'], p['list.rooms'], p['chat.computer'], p['wake.title'], p['tabs.life']]).toEqual(['Helpers', 'Helpers', 'Teams', 'Its computer', 'Watches', 'Notes']);
  });

  it('PC: every t() literal of the Tier 1 files uses the new words', () => {
    const src = join(__dirname, '..');
    const hits: string[] = [];
    for (const f of PC_TIER1) for (const h of scanFile(join(src, f))) if (bad(h.text) && !(h.text in ALLOW)) hits.push(`${h.where}  ${h.text}`);
    expect(hits).toEqual([]);
  });

  it('PC: the copy objects and the starters use the new words', () => {
    resetLocaleForTests(['en-US']);
    const all = [...walk(LIST_COPY), ...walk(STARTER_COPY), ...walk(PANEL_COPY), ...walk(THREAD_COPY), ...walk(TAB_INTRO), ...walk(ROOM_COPY), ...PANEL_TABS.map((t) => t.label), ...STARTERS.flatMap((s) => [s.name, s.doing, ...(s.notes ? [s.notes.title] : []), ...(s.watch ? [s.watch.appName] : [])])];
    expect(all.filter((s) => bad(s) && !(s in ALLOW))).toEqual([]);
    expect(STARTER_COPY.title).toBe('What should I look after?');
    expect(LIST_COPY.needsYou).toBe('Today');
  });
});
