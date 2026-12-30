// The plain notes the Rust side writes into a thread ("Mochi's brain stopped...") are saved in English. In Traditional Chinese the
// page swaps each known one for its translation here, at show time: the saved row never changes, an old row works the same, and
// a note that is not in the list (a free-form one, an agent's error) stays as it was written.
// The list is `locales/zh-TW.potato-notes.ts`: the key is the English sentence with {name} style slots.
import { ZH_TW_PC_AGENT_LINES, ZH_TW_POTATO_NOTES } from '../locales/zh-TW.potato-notes';
import { getLocale, t } from './i18n';

const WAIT_NOTE = 'Routine: Wait finished';
export const STOPPED_TAIL = '(Stopped before it finished.)';
const CUT_TAIL = '(The answer was cut. Ask me to go on.)';
const ASKED = 'I asked. I will pick this up when you answer.'; // `life-tools.ts`
const RESTORED = 'Restored from a copy.'; // `service/portable.rs`
const STEPS_TAIL = /^(.+\.) (?:1 step was finished|(\d+) steps were finished)\.$/s;
const UNIT = /^(\d+) (hour|hours|minutes)$/;

type Compiled = { key: string; pattern: RegExp; slots: string[] };
let compiled: Compiled[] | null = null;

/** Each key becomes an anchored pattern; the most specific (most fixed text) is tried first. */
function patterns(): Compiled[] {
  compiled ??= Object.keys(ZH_TW_POTATO_NOTES)
    .map((key) => {
      const slots: string[] = [];
      const source = key
        .split(/\{(\w+)\}/)
        .map((part, i) => {
          if (i % 2 === 0) return part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
          slots.push(part);
          return '(.+?)';
        })
        .join('');
      return { key, pattern: new RegExp(`^${source}$`, 's'), slots };
    })
    .sort((a, b) => b.key.replace(/\{\w+\}/g, '').length - a.key.replace(/\{\w+\}/g, '').length);
  return compiled;
}

/** "2 hours" and "45 minutes" in a limit note. Anything else is shown as it came. */
function unit(value: string): string {
  const m = UNIT.exec(value);
  return m ? t(m[2] === 'minutes' ? '{n} minutes' : Number(m[1]) === 1 ? '{n} hour' : '{n} hours', { n: m[1] }) : value;
}

function whole(text: string): string {
  for (const { key, pattern, slots } of patterns()) {
    const m = pattern.exec(text);
    if (!m) continue;
    const vars: Record<string, string> = {};
    slots.forEach((slot, i) => (vars[slot] = slot === 'limit' ? unit(m[i + 1]) : slot === 'brain' ? t(m[i + 1]) : m[i + 1]));
    return t(key, vars);
  }
  return text;
}

const RISK_WHY = /^(This command|This read|This tool call|This task|This) (.+)\.$/s;

/** A card's "This command pushes to a remote and ...": only when every part is one the app writes. */
function riskWhy(text: string): string | null {
  const m = RISK_WHY.exec(text);
  if (!m) return null;
  const parts = m[2].split(' and ').map((part) => [part, whole(part)]);
  return parts.every(([part, zh]) => part !== zh) ? `${whole(m[1])}${parts.map(([, zh]) => zh).join('，也')}。` : null;
}

/** A bot's reply: only the lines the app writes (it asked with a card; it was cut off) are swapped; the bot's own words never are. */
export function replyText(text: string): string {
  if (text === ASKED || text === RESTORED) return t(text);
  if (text && getLocale() !== 'en' && patterns().some((p) => p.key in ZH_TW_PC_AGENT_LINES && p.pattern.test(text))) return whole(text);
  const tail = [STOPPED_TAIL, CUT_TAIL].find((x) => text.endsWith(`\n\n${x}`));
  if (!tail || getLocale() === 'en') return text;
  return `${text.slice(0, -tail.length)}${t(tail)}`;
}

/** A note row in the language of the page. English, an unknown line and an empty text come back as they are. */
export function noteText(text: string): string {
  // The wake-up message of a finished wait is written for the bot; the person sees only its title.
  if (text.startsWith(`${WAIT_NOTE}\n\n`)) return t(WAIT_NOTE);
  if (!text || getLocale() === 'en') return text;
  const risk = riskWhy(text);
  if (risk !== null) return risk;
  const steps = STEPS_TAIL.exec(text);
  if (steps) {
    const head = whole(steps[1]);
    if (head !== steps[1]) return `${head}${steps[2] ? t('{n} steps were finished.', { n: steps[2] }) : t('1 step was finished.')}`;
  }
  return whole(text);
}
