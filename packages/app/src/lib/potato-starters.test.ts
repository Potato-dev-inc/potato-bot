// The starter templates: every data file must pass the schema and carry no secret-like or memory fields, and
// `makeStarterBot` must call only the existing create, add, save, tools and routine calls.
import { describe, expect, it, vi } from 'vitest';
import { fakeCompanionTransport } from './companion';
import { fakePotatoTransport } from './potato';
import { fakeBotSettingsTransport } from './potato-botsettings';
import { fakeRoutinesTransport } from './potato-routines';
import { STARTERS, loadStarterFiles, makeStarterBot, starterIdeas, starterOf, starterSchema, type StarterTemplate, type StarterTransports } from './potato-starters';

const SECRET_KEY = /key|token|secret|password|passwd|credential|memory|soul|apikey/i;
const SECRET_VALUE = /sk-[A-Za-z0-9]{8,}|Bearer\s+\S+|-----BEGIN/;

function keysDeep(value: unknown, path = ''): string[] {
  if (Array.isArray(value)) return value.flatMap((v, i) => keysDeep(v, `${path}[${i}]`));
  if (value && typeof value === 'object') {
    return Object.entries(value).flatMap(([k, v]) => [`${path}.${k}`, ...keysDeep(v, `${path}.${k}`)]);
  }
  return [];
}

function transports() {
  const companions = fakeCompanionTransport();
  const potato = fakePotatoTransport({ bots: [] });
  const settings = fakeBotSettingsTransport();
  const routines = fakeRoutinesTransport();
  const set = {
    companions: { agents: vi.spyOn(companions, 'agents'), create: vi.spyOn(companions, 'create') },
    potato: { addBot: vi.spyOn(potato, 'addBot') },
    settings: { saveInstructions: vi.spyOn(settings, 'saveInstructions'), setTools: vi.spyOn(settings, 'setTools') },
    routines: { create: vi.spyOn(routines, 'create') },
  };
  const t: StarterTransports = { companions, potato, settings, routines };
  return { t, set };
}

describe('starter template files', () => {
  it('has ten files, one per card, in the order the picker shows, Blank last', () => {
    expect(loadStarterFiles()).toHaveLength(10);
    expect(STARTERS.map((s) => s.name)).toEqual(['Inbox helper', 'Research buddy', 'Daily planner', 'Website tester', 'Code watcher', 'Shop helper', 'School helper', 'Money helper', 'Friends helper', 'Plain helper']);
  });

  it.each(loadStarterFiles().map((f) => [f.path, f.data] as const))('%s validates against the schema', (_path, data) => {
    expect(starterSchema.safeParse(data).success).toBe(true);
  });

  it.each(loadStarterFiles().map((f) => [f.path, f.data] as const))('%s has no secret-like keys, values or memory', (_path, data) => {
    for (const key of keysDeep(data)) {
      expect(key, key).not.toMatch(SECRET_KEY);
    }
    expect(JSON.stringify(data)).not.toMatch(SECRET_VALUE);
  });

  it('only Blank has no instructions, and every card has a routine or a watch to start from', () => {
    for (const s of STARTERS) {
      if (s.id === 'blank') {
        expect(s.routine).toBeUndefined();
        expect(s.instructions).toBeUndefined();
      } else {
        expect(!!s.routine || !!s.watch, s.id).toBe(true);
        expect(s.instructions, s.id).toBeDefined();
      }
    }
  });

  it('marks computer-needing templates exactly when they switch on the computer or web reading', () => {
    for (const s of STARTERS) {
      expect(s.needsComputer, s.id).toBe(!!(s.tools && (s.tools.computer || s.tools.web)));
    }
    // `needs` says why a card is not "Ready now": it must agree with what the card asks for.
    for (const s of STARTERS) {
      if (s.needsComputer) expect(s.needs, s.id).toBe('computer');
      if (s.notes || s.watch) expect(s.needs, s.id).toBe('labs');
    }
    expect(STARTERS.filter((s) => !s.needs).map((s) => s.id)).toEqual(['inbox-helper', 'daily-planner', 'blank']);
    expect(STARTERS.filter((s) => s.needsComputer).map((s) => s.id).sort()).toEqual(['research-buddy', 'website-tester']);
  });

  it('the life-area starters ask first: a watch has no orders, and a field called orders is refused', () => {
    for (const id of ['shop', 'school', 'friends']) expect(STARTERS.find((s) => s.id === id)?.watch, id).toBeDefined();
    for (const s of STARTERS) expect(JSON.stringify(s), s.id).not.toMatch(/orders/i);
    expect(starterSchema.safeParse({ ...STARTERS[0], orders: 'do it' }).success).toBe(false);
    expect(starterSchema.safeParse({ ...STARTERS[0], watch: { appName: 'LINE', orders: 'x' } }).success).toBe(false);
    expect(STARTERS.find((s) => s.id === 'shop')).toMatchObject({ notes: { title: 'Shop' }, watch: { appName: 'Shopee Seller' } });
  });

  it('rejects an extra field such as a key, so a bad file cannot slip in', () => {
    const bad = { ...STARTERS[0], apiKey: 'x' };
    expect(starterSchema.safeParse(bad).success).toBe(false);
  });
});

describe('makeStarterBot', () => {
  it('creates the companion with the template name and face, adds the bot, saves instructions, sets tools and makes the routine', async () => {
    const { t, set } = transports();
    const inbox = STARTERS.find((s) => s.id === 'inbox-helper') as StarterTemplate;
    const botId = await makeStarterBot(inbox, t);
    expect(botId).toBeTruthy();
    expect(set.companions.create).toHaveBeenCalledWith(expect.objectContaining({ name: 'Inbox helper', avatar: 'tofu', agentType: 'claude', folder: '' }));
    expect(set.potato.addBot).toHaveBeenCalledWith(botId);
    expect(set.settings.saveInstructions).toHaveBeenCalledWith(botId, inbox.instructions);
    expect(set.settings.setTools).toHaveBeenCalledWith(botId, { helpers: false, computer: false, web: false });
    expect(set.routines.create).toHaveBeenCalledWith(botId, {
      title: 'Morning sort',
      prompt: inbox.routine?.prompt,
      schedule: { kind: 'weekdays', time: '09:00' },
    });
  });

  it('Blank creates a plain bot only: no instructions, tools or routine calls', async () => {
    const { t, set } = transports();
    const blank = STARTERS.find((s) => s.id === 'blank') as StarterTemplate;
    await makeStarterBot(blank, t);
    expect(set.companions.create).toHaveBeenCalledWith(expect.objectContaining({ name: 'Plain helper' }));
    expect(set.potato.addBot).toHaveBeenCalledTimes(1);
    expect(set.settings.saveInstructions).not.toHaveBeenCalled();
    expect(set.settings.setTools).not.toHaveBeenCalled();
    expect(set.routines.create).not.toHaveBeenCalled();
  });

  it('makes a helper with no coding agent ready: it is only filed under one, and starts none', async () => {
    const companions = fakeCompanionTransport({ agents: [{ id: 'claude', label: 'Claude', ok: false, reason: 'off' }] });
    const create = vi.spyOn(companions, 'create');
    const t = { companions, potato: fakePotatoTransport({ bots: [] }), settings: fakeBotSettingsTransport(), routines: fakeRoutinesTransport() };
    await makeStarterBot(STARTERS[0], t);
    expect(create).toHaveBeenCalledWith(expect.objectContaining({ agentType: 'claude', autoStart: false }));
  });
});

describe('makeStarterBot: notes and watch', () => {
  const shop = () => STARTERS.find((s) => s.id === 'shop') as StarterTemplate;
  const lifeWatch = () => {
    const calls: string[] = [];
    return { calls, life: { create: async (bot: string, title: string) => void calls.push(`life ${title}`) }, watch: { save: async (w: { appName: string; package: string; id: string }) => void calls.push(`watch ${w.appName}|${w.package}|${w.id}`) } };
  };
  it('makes the notes page and the watch after the helper, when both switches are on', async () => {
    const { t } = transports();
    const lw = lifeWatch();
    const steps: string[] = [];
    await makeStarterBot(shop(), { ...t, life: lw.life, watch: lw.watch }, (label, n, total) => steps.push(`${n}/${total} ${label}`), { lifeOn: true, watchOn: true });
    expect(lw.calls).toEqual(['life Shop', 'watch Shopee Seller||']);
    expect(steps.slice(-2).map((x) => x.replace(/^\d+\/\d+ /, ''))).toEqual(['Making its notes…', 'Setting up its watch…']);
    expect(steps.at(-1)).toMatch(/^(\d+)\/\1 Setting up its watch/);
  });
  it('skips the step of a switch that is off, and does not count it', async () => {
    const { t } = transports();
    const lw = lifeWatch();
    const steps: string[] = [];
    await makeStarterBot(shop(), { ...t, life: lw.life, watch: lw.watch }, (label, n, total) => steps.push(`${n}/${total} ${label}`), { lifeOn: true, watchOn: false });
    expect(lw.calls).toEqual(['life Shop']);
    expect(steps.at(-1)).toMatch(/^(\d+)\/\1 Making its notes/);
    const none = lifeWatch();
    await makeStarterBot(shop(), { ...transports().t, life: none.life, watch: none.watch });
    expect(none.calls).toEqual([]);
  });
});

describe('first-run help for a starter bot', () => {
  it('reports each setup step in order, and remembers which starter made the bot', async () => {
    const mem = new Map<string, string>();
    vi.stubGlobal('localStorage', { getItem: (k: string) => mem.get(k) ?? null, setItem: (k: string, v: string) => void mem.set(k, v) });
    const steps: string[] = [];
    const planner = STARTERS.find((s) => s.id === 'daily-planner')!;
    const botId = await makeStarterBot(planner, transports().t, (label, n, total) => steps.push(`${n}/${total} ${label}`));
    expect(steps[0]).toMatch(/^1\/\d /);
    expect(steps.at(-1)).toMatch(/^(\d+)\/\1 /);
    expect(starterOf(botId)?.id).toBe('daily-planner');
  });
  it('has three ideas for every starter except Blank', () => {
    for (const s of STARTERS) expect(starterIdeas(s.id)).toHaveLength(s.id === 'blank' ? 0 : 3);
  });
});
