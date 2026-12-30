// The thread in the middle of the Potato Bot page (header and message list): its words and its pure rules. The thread
// phase keeps its client code here (time and day separators, the unread divider, tool activity, the quote event), not in
// lib/potato.ts. No React in this file.
import type { PotatoMessage } from './potato';
import { getLocale, localized, t } from './i18n';

export const THREAD_COPY = localized({
  messages: 'Messages',
  more: 'More options',
  panelShortcut: 'Ctrl+Shift+B',
  today: 'Today',
  yesterday: 'Yesterday',
  newMessages: 'New',
  jump: 'Jump to latest',
  needsAnswer: (n: number) => (n === 1 ? t('1 thing needs you') : t('{n} things need you', { n })),
  copy: 'Copy',
  copied: 'Copied',
  copyFailed: 'Could not copy',
  tryAgain: 'Try again',
  askAgain: 'Ask again',
  edit: 'Edit',
  editLabel: 'Edit your message and send it again',
  reply: 'Reply',
  react: 'React',
  reactPick: 'Pick a reaction',
  reactions: 'Reactions',
  quoteSelection: 'Quote selection',
  actionsLabel: 'Message actions',
  details: 'Details',
  hideDetails: 'Hide details',
  needsYou: 'Needs you',
  failed: 'Failed',
  gotResult: 'Got a result',
  quoting: 'Replying to',
  empty: (name: string) => t('Say hello to {name}.', { name }),
});

// ---- time and day separators ----------------------------------------------------------------------

/** A gap of this long between two messages gets a time line ("12:11 AM") between them. */
export const TIME_GAP_MS = 15 * 60 * 1000;

/** "12:11 AM": built by hand so the words are the same on every machine. */
export function clockLabel(at: number): string {
  const d = new Date(at);
  if (getLocale() === 'zh-TW') return d.toLocaleTimeString('zh-TW', { hour: 'numeric', minute: '2-digit' });
  const h = d.getHours();
  const mm = String(d.getMinutes()).padStart(2, '0');
  return `${h % 12 === 0 ? 12 : h % 12}:${mm} ${h < 12 ? 'AM' : 'PM'}`;
}

const WEEKDAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];

const startOfDay = (at: number): number => {
  const d = new Date(at);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
};

/** Whether two moments fall on the same calendar day (local time). */
export function sameDay(a: number, b: number): boolean {
  return startOfDay(a) === startOfDay(b);
}

/** "Today", "Yesterday", a weekday for the last week, else "Oct 29" (with the year when it is not this year). */
export function dayLabel(at: number, now: number): string {
  const days = Math.round((startOfDay(now) - startOfDay(at)) / 86_400_000);
  if (days === 0) return THREAD_COPY.today;
  if (days === 1) return THREAD_COPY.yesterday;
  const d = new Date(at);
  if (getLocale() === 'zh-TW') {
    if (days > 1 && days < 7) return d.toLocaleDateString('zh-TW', { weekday: 'long' });
    return d.toLocaleDateString('zh-TW', d.getFullYear() === new Date(now).getFullYear() ? { month: 'long', day: 'numeric' } : { year: 'numeric', month: 'long', day: 'numeric' });
  }
  if (days > 1 && days < 7) return WEEKDAYS[d.getDay()];
  const base = `${MONTHS[d.getMonth()]} ${d.getDate()}`;
  return d.getFullYear() === new Date(now).getFullYear() ? base : `${base}, ${d.getFullYear()}`;
}

// ---- the unread divider ---------------------------------------------------------------------------

/**
 * The id of the first unread message: the bot's messages are counted from the end. Null when nothing is unread, or when
 * the very first message of the thread is unread (a divider above everything says nothing).
 */
export function firstUnreadId(messages: readonly PotatoMessage[], unread: number): string | null {
  if (unread <= 0) return null;
  let left = unread;
  for (let i = messages.length - 1; i >= 0; i--) {
    if (messages[i].from.kind !== 'bot') continue;
    left -= 1;
    if (left === 0) return i === 0 ? null : messages[i].id;
  }
  return null;
}

// ---- tool activity --------------------------------------------------------------------------------

/** One thing the bot did with a tool, as a person reads it. */
export interface ToolStep {
  id: string;
  tool: string;
  /** "Looked at the screen". */
  label: string;
  /** A short extra, in words ("Fake desktop"). Empty when there is nothing to add. */
  summary: string;
  ok: boolean;
  needsYou: boolean;
  /** The raw result, for the expandable "Details" and nowhere else. Null when there is none. */
  details: string | null;
  group: ToolGroup;
}

export type ToolGroup = 'computer' | 'helper' | 'other';

export const TOOL_LABELS: Record<string, string> = {
  computer_observe: 'Looked at the screen',
  computer_act: 'Used the mouse and keyboard',
  browser_navigate: 'Opened a page',
  web_search: 'Searched the web',
  browser_snapshot: 'Read the page',
  browser_act: 'Used the page',
  ask_person_for_screen: 'Asked you for the screen',
  ask_helper: 'Asked an agent',
  memory_search: 'Looked through its memory',
  memory_open: 'Opened a memory',
  memory_timeline: 'Looked through its memory',
  memory_diary: 'Looked through its diary',
  persona_note: 'Noted something to remember',
};

export function toolGroup(tool: string): ToolGroup {
  if (tool.startsWith('computer_') || tool.startsWith('browser_') || tool === 'ask_person_for_screen') return 'computer';
  if (tool === 'ask_helper') return 'helper';
  return 'other';
}

export function toolLabel(tool: string): string {
  const known = TOOL_LABELS[tool];
  return known ? t(known) : t('Used {tool}', { tool: tool.replace(/_/g, ' ') });
}

export const FAILURES: Record<string, string> = {
  LEASE_LOST: 'The screen changed hands.',
  LEASE_NOT_HOLDER: 'It did not have the screen.',
  PERSON_HAS_SCREEN: 'You had the screen.',
  DAILY_LIMIT: 'Hit the daily limit.',
  SANDBOX_DAILY_CAP: "Paused: the helper used today's computer actions. It goes on tomorrow, or when you raise the limit in Settings > Potato Bot.",
  ACTION_LIMIT: "Paused: the helper used today's computer actions. It goes on tomorrow, or when you raise the limit in Settings > Potato Bot.",
};

function failureWords(code: string): string {
  const known = FAILURES[code];
  if (known) return t(known);
  const words = code.toLowerCase().replace(/_/g, ' ').trim();
  return words ? `${words.charAt(0).toUpperCase()}${words.slice(1)}.` : t('It did not work.');
}

const SUMMARY_MAX = 110;
const shorten = (text: string, max: number): string => (text.length > max ? `${text.slice(0, max - 1).trimEnd()}…` : text);

/** Text that is only a JSON object or list. Never shown as words. */
export function isRawJson(text: string): boolean {
  const s = text.trim();
  if (!((s.startsWith('{') && s.endsWith('}')) || (s.startsWith('[') && s.endsWith(']')))) return false;
  try {
    JSON.parse(s);
    return true;
  } catch {
    return false;
  }
}

function prettyJson(text: string): string {
  try {
    return JSON.stringify(JSON.parse(text.trim()), null, 2);
  } catch {
    return text.trim();
  }
}

/** Starts like JSON, even if cut short (a result shortened by the brain). */
const looksLikeJson = (text: string): boolean => /^\s*[{[]/.test(text);

// "Fish used computer_observe: ok, saw Fake desktop" / "Fish used x: ok" / "Fish used x: failed LEASE_LOST (needs you)".
const TOOL_LINE = /^[^\n]{1,40}? used ([a-z][a-z0-9_]*): (ok|failed)\b(?:,? ?([\s\S]*))?$/;

/** A tool result written as a line of text by the brain, as a step. Null: this is an ordinary message. */
export function toolStep(message: Pick<PotatoMessage, 'id' | 'text'>): ToolStep | null {
  const text = message.text.trim();
  const line = TOOL_LINE.exec(text);
  if (line) {
    const [, tool, status, rest = ''] = line;
    const group = toolGroup(tool);
    if (status === 'failed') {
      const needsYou = /\(needs you\)/i.test(rest);
      const code = rest.replace(/\(needs you\)/i, '').trim().split(/\s+/)[0] ?? '';
      return { id: message.id, tool, label: toolLabel(tool), summary: failureWords(code), ok: false, needsYou, details: code || null, group };
    }
    const saw = rest.replace(/^saw\s+/i, '').trim();
    if (!saw) return { id: message.id, tool, label: toolLabel(tool), summary: '', ok: true, needsYou: false, details: null, group };
    if (looksLikeJson(saw)) {
      return { id: message.id, tool, label: toolLabel(tool), summary: '', ok: true, needsYou: false, details: prettyJson(saw), group };
    }
    return { id: message.id, tool, label: toolLabel(tool), summary: shorten(saw, SUMMARY_MAX), ok: true, needsYou: false, details: null, group };
  }
  if (isRawJson(text)) {
    return { id: message.id, tool: 'result', label: THREAD_COPY.gotResult, summary: '', ok: true, needsYou: false, details: prettyJson(text), group: 'other' };
  }
  return null;
}

/**
 * A message's last line as the bot list shows it. A tool line ("Fish used ask_person_for_screen: ok, saw {...}") becomes
 * a short summary ("Used the computer"), and JSON, even cut off halfway, is never shown. Ordinary words pass through.
 */
export function previewLine(line: string): string {
  const text = line.trim();
  const step = toolStep({ id: '', text });
  if (step) {
    const head = step.group === 'computer' ? t('Used the computer') : step.group === 'helper' ? t('Started an agent') : step.label;
    return step.ok ? head : t('{head} · failed', { head });
  }
  if (/^[{[]/.test(text)) return THREAD_COPY.gotResult;
  return line;
}

export function stepsWord(n: number): string {
  return n === 1 ? t('1 step') : t('{n} steps', { n });
}

/** The one line over a run of steps: "Used the computer · 3 steps", "Started an agent". */
export function activityTitle(steps: readonly ToolStep[]): string {
  const n = steps.length;
  const groups = new Set(steps.map((s) => s.group));
  const failed = steps.filter((s) => !s.ok).length;
  let head: string;
  if (groups.size === 1 && groups.has('computer')) head = t('Used the computer · {steps}', { steps: stepsWord(n) });
  else if (groups.size === 1 && groups.has('helper')) head = n === 1 ? t('Started an agent') : t('Asked agents · {steps}', { steps: stepsWord(n) });
  else if (n === 1) head = steps[0].label;
  else head = t('Used tools · {steps}', { steps: stepsWord(n) });
  return failed > 0 ? t('{head} · {failed} failed', { head, failed }) : head;
}

// ---- reply: quote into the composer -----------------------------------------------------------------

/** The window event the Reply button sends. The composer picks it up and puts the quote in its box as "> " lines. */
export const POTATO_QUOTE_EVENT = 'pm:potato-quote';

export interface PotatoQuoteDetail {
  botId: string;
  /** The text to quote, as the bot wrote it. The composer adds the "> " marks. */
  text: string;
}

const QUOTE_MAX = 600;

/** A long message cut short for a quote. */
export function quoteExcerpt(text: string): string {
  const clean = text.trim();
  return clean.length > QUOTE_MAX ? `${clean.slice(0, QUOTE_MAX).trimEnd()}…` : clean;
}

export function emitQuote(botId: string, text: string, target: Pick<Window, 'dispatchEvent'> = window): void {
  target.dispatchEvent(new CustomEvent<PotatoQuoteDetail>(POTATO_QUOTE_EVENT, { detail: { botId, text: quoteExcerpt(text) } }));
}

/** The window event the Edit button sends: the composer swaps its box for this text (it does not rewrite the thread). */
export const POTATO_EDIT_EVENT = 'pm:potato-edit';

export function emitEdit(botId: string, text: string, target: Pick<Window, 'dispatchEvent'> = window): void {
  target.dispatchEvent(new CustomEvent<PotatoQuoteDetail>(POTATO_EDIT_EVENT, { detail: { botId, text } }));
}

/** The latest line the person typed (not a file), the one Edit and the Up arrow bring back. Null when there is none. */
export function lastEditable<M extends { from: { kind: string }; kind: string; text: string; file?: unknown; chart?: unknown }>(messages: readonly M[]): M | null {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.from.kind === 'you' && m.kind === 'text' && !m.file && !m.chart && m.text.trim() !== '') return m;
  }
  return null;
}

// ---- a failed step: Try again or Take control ------------------------------------------------------

/** What "Try again" sends, as the person. The same words the composer would send. */
export const TRY_AGAIN_TEXT = 'Please try that again.';
export const TRY_AGAIN_LABEL = 'Try again';
export const TAKE_CONTROL_LABEL = 'Take control';
export const FAILED_STEP_FALLBACK = "Couldn't finish that step";

/** The plain verb of each tool, as the folded line says it: "Couldn't open the page". */
export const PLAIN_VERBS: Record<string, string> = {
  computer_observe: 'look at the screen',
  computer_act: 'use the mouse and keyboard',
  browser_navigate: 'open the page',
  web_search: 'search the web',
  browser_snapshot: 'read the page',
  browser_act: 'click on the page',
  ask_person_for_screen: 'ask you for the screen',
  ask_helper: 'ask an agent',
  memory_search: 'search its memory',
  memory_open: 'open a memory',
  memory_timeline: 'read its memory',
  memory_diary: 'read its diary',
};

export interface FailedStepOffer {
  /** "Couldn't open the page". */
  text: string;
  /** "Try again" sends the retry words; "Take control" opens the computer (the same step failed twice in a row). */
  action: 'try-again' | 'take-control';
}

/**
 * The offer for a run of steps whose LAST step failed. Null when the last step worked, or when an earlier step failed
 * (that one stays as it is). `before` is the step just before this run, so a retry that failed again still counts.
 */
export function failedStepOffer(steps: readonly ToolStep[], before: ToolStep | null = null): FailedStepOffer | null {
  const last = steps[steps.length - 1];
  if (!last || last.ok) return null;
  const previous = steps.length >= 2 ? steps[steps.length - 2] : before;
  const twice = previous !== null && !previous.ok && previous.tool === last.tool;
  const verb = PLAIN_VERBS[last.tool];
  return { text: verb ? t("Couldn't {verb}", { verb: t(verb) }) : t(FAILED_STEP_FALLBACK), action: twice ? 'take-control' : 'try-again' };
}
