// The routines client helpers: the form becomes the request or one sentence that says what is missing, the row's
// words for the next run, and the fake that the tab tests use.
import { afterEach, describe, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref } from './i18n';
import {
  buildRoutineInput,
  DEFAULT_ROUTINE_FORM,
  fakeRoutinesTransport,
  formWhenWords,
  formClockNote,
  lastRanLine,
  routineStatusLine,
  scheduleWords,
  type RoutineFormValues,
  type RoutineView,
} from './potato-routines';

const form = (over: Partial<RoutineFormValues>): RoutineFormValues => ({ ...DEFAULT_ROUTINE_FORM, title: 'Sweep', prompt: 'Check the inbox.', ...over });

const row = (over: Partial<RoutineView> = {}): RoutineView => ({
  id: 'r-1',
  bot: 'nimbus',
  title: 'Sweep',
  prompt: 'Check the inbox.',
  schedule: { kind: 'hourly' },
  summary: 'Every hour',
  status: 'active',
  paused: false,
  done: false,
  lastRunMs: null,
  nextRunMs: new Date(2026, 10, 2, 9, 0).getTime(),
  ...over,
});

describe('buildRoutineInput', () => {
  it('turns each frequency into its schedule', () => {
    expect(buildRoutineInput(form({ freq: 'hourly' }))).toEqual({ title: 'Sweep', prompt: 'Check the inbox.', schedule: { kind: 'hourly' } });
    expect(buildRoutineInput(form({ freq: 'daily', time: '18:30' }))).toMatchObject({ schedule: { kind: 'daily', time: '18:30' } });
    expect(buildRoutineInput(form({ freq: 'every', minutes: 15 }))).toMatchObject({ schedule: { kind: 'everyMinutes', minutes: 15 } });
    expect(buildRoutineInput(form({ freq: 'once', at: '2026-11-05T09:30' }))).toMatchObject({ schedule: { kind: 'once', at: '2026-11-05T09:30' } });
    expect(buildRoutineInput(form({ freq: 'cron', cron: ' 0 9 * * mon-fri ' }))).toMatchObject({ schedule: { kind: 'cron', expr: '0 9 * * mon-fri' } });
  });

  it('says in one sentence what is missing', () => {
    expect(buildRoutineInput(form({ title: '  ' }))).toBe('Give the routine a name.');
    expect(buildRoutineInput(form({ prompt: '' }))).toBe('Write what the bot should do.');
    expect(buildRoutineInput(form({ freq: 'daily', time: '' }))).toBe('Pick a time.');
    expect(buildRoutineInput(form({ freq: 'every', minutes: 14 }))).toBe('Pick every 15 minutes or more.');
    expect(buildRoutineInput(form({ freq: 'once', at: '' }))).toBe('Pick a date and time.');
    expect(buildRoutineInput(form({ freq: 'cron', cron: '  ' }))).toBe('Type a cron like 0 9 * * mon-fri (minute, hour, day, month, weekday).');
  });
});

describe('routineStatusLine', () => {
  const now = new Date(2026, 10, 2, 8, 0).getTime();

  it('says when the next run is, or that it is paused or done', () => {
    expect(routineStatusLine(row({ nextRunMs: new Date(2026, 10, 2, 9, 0).getTime() }), now)).toMatch(/^Next run today at 9:00/);
    expect(routineStatusLine(row({ nextRunMs: new Date(2026, 10, 3, 9, 0).getTime() }), now)).toMatch(/^Next run tomorrow at 9:00/);
    expect(routineStatusLine(row({ status: 'paused', paused: true, nextRunMs: null }), now)).toBe('Paused');
    expect(routineStatusLine(row({ status: 'done', done: true, nextRunMs: null }), now)).toBe('Ran once. Done.');
  });

  it('adds when it last ran', () => {
    expect(lastRanLine(row({ lastRunMs: new Date(2026, 10, 2, 6, 0).getTime() }))).toMatch(/^Last ran Nov 2, 6:00/);
    expect(lastRanLine(row({ lastRunMs: null }))).toBe('');
  });
});

describe('fakeRoutinesTransport', () => {
  it('keeps the rows it is given and records every call', async () => {
    const fake = fakeRoutinesTransport([row()]);
    expect(await fake.list('nimbus')).toHaveLength(1);
    const made = await fake.create('nimbus', { title: 'Second', prompt: 'Do it.', schedule: { kind: 'hourly' } });
    expect(made.bot).toBe('nimbus');
    await fake.remove('r-1');
    expect((await fake.list('nimbus')).map((r) => r.title)).toEqual(['Second']);
    expect(fake.calls.map((c) => c.method)).toEqual(['list', 'create', 'remove', 'list']);
  });
});

describe('formClockNote', () => {
  it('names the clock and the closed-app rule for clock schedules only', () => {
    expect(formClockNote({ ...DEFAULT_ROUTINE_FORM, freq: 'weekdays' })).toContain('runs once when the app opens');
    expect(formClockNote({ ...DEFAULT_ROUTINE_FORM, freq: 'hourly' })).toBe('');
  });
});

describe('formWhenWords', () => {
  const base = { ...DEFAULT_ROUTINE_FORM };
  it('says in words when the routine will run, or nothing while the form is not ready', () => {
    expect(formWhenWords({ ...base, freq: 'hourly' })).toBe('Runs every hour.');
    expect(formWhenWords({ ...base, freq: 'weekdays', time: '09:00' })).toBe('Runs on weekdays at 9:00 AM.');
    expect(formWhenWords({ ...base, freq: 'every', minutes: 30 })).toBe('Runs every 30 minutes.');
    expect(formWhenWords({ ...base, freq: 'every', minutes: 5 })).toBe('');
    expect(formWhenWords({ ...base, freq: 'once', at: '' })).toBe('');
    expect(formWhenWords({ ...base, freq: 'once', at: '2026-11-03T06:00' })).toContain('at 6:00 AM');
  });
});

describe('scheduleWords', () => {
  afterEach(() => resetLocaleForTests(['en-US']));
  const row = (schedule: RoutineView['schedule'], summary: string) => ({ schedule, summary }) as RoutineView;
  it('keeps the Rust words in English and words the schedule itself in Chinese', () => {
    expect(scheduleWords(row({ kind: 'weekdays', time: '08:30' }, 'Weekdays 8:30am'))).toBe('Weekdays 8:30am');
    setLocalePref('zh-TW');
    expect(scheduleWords(row({ kind: 'weekdays', time: '08:30' }, 'Weekdays 8:30am'))).toContain('平日');
    expect(scheduleWords(row({ kind: 'everyMinutes', minutes: 30 }, 'Every 30 minutes'))).toBe('每 30 分鐘');
    expect(scheduleWords(row({ kind: 'cron', expr: '0 9 * * *' }, 'Cron 0 9 * * *'))).toBe('Cron 0 9 * * *');
  });
});
