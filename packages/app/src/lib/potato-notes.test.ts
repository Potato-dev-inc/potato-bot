// @vitest-environment jsdom
// The app's own notes in a thread read in Traditional Chinese, and every note the list knows is still written by the Rust side.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { ZH_TW_POTATO_NOTES } from '../locales/zh-TW.potato-notes';
import { resetLocaleForTests, setLocalePref } from './i18n';
import { noteText, replyText } from './potato-notes';

afterEach(() => resetLocaleForTests(['en-US']));

function rustFiles(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n);
    return statSync(p).isDirectory() ? rustFiles(p) : p.endsWith('.rs') && !/_tests?\.rs$/.test(p) ? [p] : [];
  });
}

describe('notes in Traditional Chinese', () => {
  it('keeps every {slot} of the English sentence in the translation', () => {
    for (const [en, zh] of Object.entries(ZH_TW_POTATO_NOTES)) {
      const slots = (s: string) => [...new Set(s.match(/\{\w+\}/g) ?? [])].sort();
      expect(slots(zh), en).toEqual(slots(en));
    }
  });

  it('every note in the list is still written by the Rust side', () => {
    const source = [...rustFiles(join(process.cwd(), 'src-tauri', 'src', 'potato')), join(process.cwd(), '..', 'potato-brain', 'src', 'core', 'life-tools.ts'), join(process.cwd(), '..', 'potato-brain', 'src', 'core', 'loop.ts')]
      .map((f) => readFileSync(f, 'utf8'))
      .join('\n')
      .replace(/\\u\{201c\}/g, '“')
      .replace(/\\u\{201d\}/g, '”')
      .replace(/\\u\{b7\}/g, '·')
      .replace(/\\(["'])/g, '$1');
    for (const key of Object.keys(ZH_TW_POTATO_NOTES)) {
      // Kept on purpose for cards saved before the wording changed; Rust no longer writes it.
      if (key === 'From a {app} notification. If you press No: {todo}') continue;
      // Kept for rows saved by earlier versions.
      if (/model key in Settings to talk|brain stopped|inside \{name\}'s brain|brain could not start|brain program/.test(key)) continue;
      // The longest fixed piece of the sentence must be in the Rust source (the changing parts are {} or {name} there).
      const fixed = key.replace('{url} - ', '').split(/\{\w+\}|(?<=\.) /).sort((a, b) => b.length - a.length)[0];
      // Some notes are put together from several pieces in Rust; those are checked by their longest whole piece.
      expect(source.includes(fixed), `${key} -> ${JSON.stringify(fixed)}`).toBe(true);
    }
  });

  it('English and unknown lines are left alone', () => {
    expect(noteText("Mochi's brain stopped before it answered.")).toBe("Mochi's brain stopped before it answered.");
    setLocalePref('zh-TW');
    expect(noteText('Something nobody wrote a translation for.')).toBe('Something nobody wrote a translation for.');
    expect(noteText('')).toBe('');
  });

  it('turns the cards and the line of a notebook offer into Traditional Chinese', () => {
    setLocalePref('zh-TW');
    expect(noteText('Mochi would like to start a notebook: School: year 2')).toBe('Mochi 想開一本筆記本：School: year 2');
    expect(noteText('From a Tronclass notification. If you press No: Essay')).toBe('來自 Tronclass 的通知。按「不要」會留成待辦：Essay');
    expect(noteText('From a Tronclass notification. No does not do it. It only keeps a to-do: Essay')).toBe('來自 Tronclass 的通知。按「不要」不會去做，只會留成待辦：Essay');
    expect(noteText("It will: file it. Only when it says: homework, essay. The notification's text goes to this bot's AI.")).toBe('它會：file it。只在通知提到「homework, essay」時。通知內容會送到這個機器人的 AI。');
    expect(replyText('I asked. I will pick this up when you answer.')).toBe('我問你了，等你回答就接著做。');
    expect(replyText('Yes, make it')).toBe('Yes, make it'); // a bot's own words stay
    expect(replyText('Restored from a copy.')).toBe('已從備份還原。');
  });

  it('turns the notes into Traditional Chinese with the names filled in', () => {
    setLocalePref('zh-TW');
    expect(noteText("Mochi's brain stopped before it answered.")).toBe('Mochi 在回答之前就停了。');
    expect(noteText("Mochi's brain stopped: Error: EISDIR: bad folder. Press Start again.")).toBe('Mochi 停了：Error: EISDIR: bad folder。請再按一次「開始」。');
    expect(noteText("Mochi's brain stopped. Press Start again.")).toBe('Mochi 停了。請再按一次「開始」。');
    expect(noteText('Kept as a to-do: Hand in the essay')).toBe('已留為待辦事項：Hand in the essay');
    expect(noteText('Your answer was saved, but Mochi could not pick it up right now. Kept as a to-do: Pay')).toBe('你的回答已儲存，但 Mochi 現在無法接手。已留為待辦事項：Pay');
    expect(noteText('Your answer was saved, but Mochi could not pick it up right now: Busy. Kept as a to-do: Pay')).toBe('你的回答已儲存，但 Mochi 現在無法接手：Busy. 已留為待辦事項：Pay');
    expect(noteText('Skipped while paused: Morning news')).toBe('暫停中，已略過：Morning news');
    expect(noteText('Watching "Rent" could not look: no network')).toBe('監看「Rent」時無法查看：no network');
    expect(noteText("Mochi has used today's limit ($2.00). Raise it in Settings or wait until tomorrow.")).toContain('Mochi 已用完今天的額度（$2.00）');
    expect(noteText('Mochi has used most of today\'s computer actions (80% of 3000). At 3000 it stops using the computer until tomorrow, or until you raise the limit in Settings.')).toContain('（3000 的 80%）');
  });

  it('translates a job stop with its limit and its count of steps', () => {
    setLocalePref('zh-TW');
    expect(noteText("Mochi's job stopped: it reached the time limit of 2 hours. 3 steps were finished.")).toBe('Mochi 的工作停了：已達到時間上限（2 小時）。已完成 3 步。');
    expect(noteText("Mochi's job stopped: it reached the time limit of 45 minutes. 1 step was finished.")).toContain('45 分鐘');
    expect(noteText("Mochi's job was stopped.")).toBe('Mochi 的工作已停止。');
    expect(noteText("Mochi's job was stopped because bots were paused.")).toBe('Mochi 的工作因為所有機器人都暫停了而停止。');
  });

  it('translates the line under a reply that was cut off, and nothing else in the reply', () => {
    setLocalePref('zh-TW');
    expect(replyText('Half an answer\n\n(Stopped before it finished.)')).toBe('Half an answer\n\n（還沒做完就停了。）');
    expect(replyText('Long\n\n(The answer was cut. Ask me to go on.)')).toBe('Long\n\n（回答太長，後面被截掉了。可以請我接著說。）');
    expect(replyText('Skipped while paused: x')).toBe('Skipped while paused: x');
  });

  it('shows a finished wait as its title only (the rest is written for the bot)', () => {
    const wake = 'Routine: Wait finished\n\nA wait you set has finished: the check passed. Read the record below.';
    setLocalePref('en');
    expect(noteText(wake)).toBe('Routine: Wait finished');
    setLocalePref('zh-TW');
    expect(noteText(wake)).toBe('例行工作：等待已完成');
    expect(noteText('Routine: Daily news\n\nSummarise the news.')).toBe('Routine: Daily news\n\nSummarise the news.');
  });
});

describe('a line about an agent on this PC sent as a reply', () => {
  it('is translated; the agent\'s own words are not', () => {
    setLocalePref('zh-TW');
    expect(replyText('Agy did not start a chat. Send your message again.')).toBe('Agy 沒有開始對話。請再傳一次訊息。');
    expect(replyText('Agy did not start.')).toBe('Agy did not start.');
  });
});
