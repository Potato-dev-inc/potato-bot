// Starter helpers (F-2): ready-made recipes for the "What should I look after?" picker. The recipes are data files in
// src/data/potato-starters/ (JSON, one per card, checked here with zod). They hold a name, a face, one sentence
// of what the helper does, instructions, the three tool switches and one routine. They never hold secrets or memory.
// `makeStarterBot` uses the existing calls only: companion create, bot add, instructions save, tools set, routine create.
import { z } from 'zod';
import { localized, t } from './i18n';
import { helperAgentType, type AvatarId, CompanionPersona, CompanionTransport, CompanionView } from './companion';
import type { PotatoTransport } from './potato';
import { INSTRUCTIONS_MAX, type BotSettingsTransport, type ToolSwitches } from './potato-botsettings';
import type { RoutineInput, RoutinesTransport } from './potato-routines';

const AVATAR_IDS = ['mochi', 'bit', 'nib', 'tofu', 'lumen', 'hoot', 'sprout', 'kit'] as const;
const TIME = /^([01]\d|2[0-3]):[0-5]\d$/;

const scheduleSchema = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('hourly') }).strict(),
  z.object({ kind: z.literal('daily'), time: z.string().regex(TIME) }).strict(),
  z.object({ kind: z.literal('weekdays'), time: z.string().regex(TIME) }).strict(),
  z.object({ kind: z.literal('everyMinutes'), minutes: z.number().int().min(15).max(1440) }).strict(),
  z.object({ kind: z.literal('cron'), expr: z.string().min(9).max(40) }).strict(),
]);

export const starterSchema = z
  .object({
    id: z.string().regex(/^[a-z-]+$/),
    name: z.string().min(1).max(40),
    avatar: z.enum(AVATAR_IDS),
    doing: z.string().min(1).max(200),
    instructions: z.string().min(1).max(INSTRUCTIONS_MAX).optional(),
    tools: z
      .object({ helpers: z.boolean(), computer: z.boolean(), web: z.boolean() })
      .strict()
      .optional(),
    routine: z
      .object({
        title: z.string().min(1).max(60),
        prompt: z.string().min(1).max(1000),
        schedule: scheduleSchema,
      })
      .strict()
      .optional(),
    // Optional life areas: a notes page and a phone watch. Never `orders`: a watch from a starter always asks first.
    notes: z.object({ title: z.string().min(1).max(60) }).strict().optional(),
    watch: z.object({ appName: z.string().min(1).max(60) }).strict().optional(),
    // What has to be set up before it can do its job. Absent: it works right away.
    needs: z.enum(['computer', 'labs', 'folder']).optional(),
    needsComputer: z.boolean(),
  })
  .strict();

export type StarterTemplate = z.infer<typeof starterSchema>;

/** The raw JSON of every template file, in file-name order. The tests read these too. */
export function loadStarterFiles(): { path: string; data: unknown }[] {
  const files = import.meta.glob('../data/potato-starters/*.json', { eager: true, import: 'default' }) as Record<string, unknown>;
  return Object.keys(files)
    .sort()
    .map((path) => ({ path, data: files[path] }))
    .sort((a, b) => Number(a.path.endsWith('-blank.json')) - Number(b.path.endsWith('-blank.json'))); // Blank stays last
}

/** The validated templates. A file that breaks the schema throws here, so the app never shows a bad card. */
export const STARTERS: readonly StarterTemplate[] = loadStarterFiles().map((file) => starterSchema.parse(file.data));

export const STARTER_COPY = localized({
  title: 'What should I look after?',
  intro: 'Pick one. You can change it later.',
  needsComputer: "Needs the helper's computer",
  setByHand: 'Set up by hand',
  firstTitle: 'What should your first helper do?',
});

const DEFAULT_TOOLS: ToolSwitches = { helpers: true, computer: true, web: true };
const NAP = { h: 4, m: 0 };
const PERSONA: CompanionPersona = 'plain';

/** What a starter may switch on besides the helper itself: the Labs switches Life notes and Watches. */
export interface StarterFlags {
  lifeOn?: boolean;
  watchOn?: boolean;
  /** Called when the notes or the watch could not be made after the helper exists. The helper stays; nothing throws. */
  onSkipped?: (what: 'notes' | 'watch') => void;
}

export interface StarterTransports {
  companions: Pick<CompanionTransport, 'agents' | 'create'> & Partial<Pick<CompanionTransport, 'delete'>>;
  potato: Pick<PotatoTransport, 'addBot'>;
  settings: Pick<BotSettingsTransport, 'saveInstructions' | 'setTools'>;
  routines: Pick<RoutinesTransport, 'create'>;
  /** Absent: no notes page is made. */
  life?: { create(bot: string, title: string): Promise<unknown> };
  /** Absent: no watch is made. */
  watch?: { save(w: { id: string; bot: string; appName: string; package: string }): Promise<unknown> };
}

/** Does this starter make a notes page / a watch? Only when its Labs switch is on and the call is there. */
export const starterMakes = (starter: StarterTemplate, transports: StarterTransports, flags: StarterFlags = {}) => ({
  notes: !!(starter.notes && flags.lifeOn && transports.life),
  watch: !!(starter.watch && flags.watchOn && transports.watch),
});

/** The one line to show after a watch was made: its app is found when the phone opens Watches. */
export const starterWatchNote = () => t('Open Watches in the Potato Android app once to finish. Its AI reads the text of those notifications.');

/** What a card needs from Labs that is still off: null when nothing, else one plain line. */
export function starterNeedsLabs(starter: StarterTemplate, flags: StarterFlags = {}): string | null {
  const notes = !!starter.notes && !flags.lifeOn;
  const watch = !!starter.watch && !flags.watchOn;
  return notes && watch ? t('Needs Notes and Watches in Labs') : notes ? t('Needs Notes in Labs') : watch ? t('Needs Watches in Labs') : null;
}

/** The line after the helper is made when its notes or watch were skipped or failed. */
export const starterSkippedNote = () => t('Its notes or watch were not set up. Turn them on in Labs, then add them in its panel.');

/** The routine a template asks for, in the shape the routines call takes. */
export function starterRoutine(starter: StarterTemplate): RoutineInput | null {
  if (!starter.routine) return null;
  return { title: starter.routine.title, prompt: starter.routine.prompt, schedule: starter.routine.schedule };
}

/**
 * Makes the bot a template describes and returns its id. Blank makes a plain bot only, in the default folder. It starts
 * no coding agent (`helperAgentType`).
 */
export async function makeStarterBot(starter: StarterTemplate, transports: StarterTransports, onStep?: (label: string, n: number, total: number) => void, flags: StarterFlags = {}): Promise<string> {
  const agentType = helperAgentType(await transports.companions.agents());
  const routine = starterRoutine(starter);
  const makes = starterMakes(starter, transports, flags);
  const total = 2 + (starter.instructions ? 1 : 0) + (starter.tools ? 1 : 0) + (routine ? 1 : 0) + (makes.notes ? 1 : 0) + (makes.watch ? 1 : 0);
  let n = 0;
  const step = (label: string) => onStep?.(label, ++n, total);
  step(t('Creating the helper…'));
  const view: CompanionView = await transports.companions.create({
    name: starter.name,
    avatar: starter.avatar as AvatarId,
    persona: PERSONA,
    agentType,
    folder: '',
    // No hidden coding agent: chat and routines use the talk brain. "My TUI agent" turns it on (PotatoPage).
    autoStart: false,
    memoryReview: true,
    napAt: NAP,
    checkins: [],
  });
  const botId = view.id;
  step(t('Adding it to your list…'));
  await transports.potato.addBot(botId);
  rememberStarter(botId, starter.id);
  if (starter.instructions) {
    step(t('Writing its instructions…'));
    await transports.settings.saveInstructions(botId, starter.instructions);
  }
  if (starter.tools) {
    step(t('Setting its tools…'));
    await transports.settings.setTools(botId, { ...DEFAULT_TOOLS, ...starter.tools });
  }
  if (routine) {
    step(t('Adding its routine…'));
    await transports.routines.create(botId, routine);
  }
  if (makes.notes && starter.notes) {
    step(t('Making its notes…'));
    try {
      await transports.life!.create(botId, starter.notes.title);
    } catch {
      flags.onSkipped?.('notes'); // the helper exists: a retry would make a second one
    }
  }
  if (makes.watch && starter.watch) {
    step(t('Setting up its watch…'));
    try {
      await transports.watch!.save({ id: '', bot: botId, appName: starter.watch.appName, package: '' });
    } catch {
      flags.onSkipped?.('watch');
    }
  }
  return botId;
}

// Which starter made a bot, kept in the browser store so its first chat can offer ideas that fit. A convenience only.
const starterKey = (botId: string) => `pm.potato.starter.${botId}`;
function rememberStarter(botId: string, starterId: string): void {
  try {
    localStorage.setItem(starterKey(botId), starterId);
  } catch {
    // Not remembered: the first chat shows the general choices.
  }
}
export function starterOf(botId: string): StarterTemplate | null {
  try {
    const id = localStorage.getItem(starterKey(botId));
    return STARTERS.find((s) => s.id === id) ?? null;
  } catch {
    return null;
  }
}

/** Three first messages that fit what a starter does. Blank has none: the general choices stay. */
export function starterIdeas(id: string): string[] {
  const ideas: Record<string, () => string[]> = {
    'inbox-helper': () => [t('What matters most today?'), t('Remind me what I saved this week.'), t('Help me write a short reply.')],
    'research-buddy': () => [t('What is new in my topic?'), t('Explain one news story simply.'), t('Find three good sources on a subject.')],
    'daily-planner': () => [t('Plan my day.'), t('What should I do first?'), t('Fit a 30 minute walk into today.')],
    'website-tester': () => [t('Check my website now.'), t('What do you look for on a page?'), t('Tell me if my site is slow.')],
    'code-watcher': () => [t('Check my project for errors now.'), t('What did you find last time?'), t('Which folder are you watching?')],
    shop: () => [t('What orders came in today?'), t('What do I need to pack?'), t('Add a note about a customer.')],
    school: () => [t('What homework is due this week?'), t('Add a date to my school notes.'), t('What do I need to bring tomorrow?')],
    money: () => [t('Which bills are due this week?'), t('Add a bill to my notes.'), t('What did I spend this month?')],
    friends: () => [t('Who wrote to me today?'), t('Does anything need an answer?'), t('Help me write a short reply.')],
  };
  return ideas[id]?.() ?? [];
}
