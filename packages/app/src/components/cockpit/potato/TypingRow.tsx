// "Fish is typing…" with the cockpit's dot spinner (it holds still under reduced motion).
import { useEffect, useState, type ReactNode } from 'react';
import { t } from '../../../lib/i18n';
import { COPY } from '../../../lib/potato';
import { ROOM_COPY } from '../../../lib/potato-rooms';
import { DotSpinner } from '../DotSpinner';

/** After this long with nothing to show, say it is not stuck. */
export const SLOW_AFTER_MS = 15_000;

/** After this long "up to a minute" would be untrue: say it is slow and offer Stop. */
export const TOO_SLOW_AFTER_MS = 60_000;

export function TypingRow({ name, onStop }: { name: string; onStop?: () => void }) {
  const [slow, setSlow] = useState(false);
  const [tooSlow, setTooSlow] = useState(false);
  // shortcut: counted from when the row is drawn, so reopening the chat starts it again; the turn's start is not in the state until it has a step.
  useEffect(() => {
    const timer = setTimeout(() => setSlow(true), SLOW_AFTER_MS);
    const late = setTimeout(() => setTooSlow(true), TOO_SLOW_AFTER_MS);
    return () => {
      clearTimeout(timer);
      clearTimeout(late);
    };
  }, []);
  return (
    <div className="ck-potato-typing" role="status">
      <DotSpinner status="running" label={t('Typing')} />
      <span>{tooSlow ? t('This is slow. You can keep waiting, or stop it.') : slow ? t('Still thinking. This can take up to a minute.') : COPY.typing(name)}</span>
      {tooSlow && onStop && (
        <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={onStop}>
          {t('Stop')}
        </button>
      )}
    </div>
  );
}

/** Everyone who is typing in a group, on one line: "Fish and Potato are typing…". */
export function GroupTypingRow({ names, faces }: { names: readonly string[]; faces?: ReactNode }) {
  return (
    <div className="ck-potato-typing ck-potato-typing--group" role="status">
      {faces ?? <DotSpinner status="running" label={t('Typing')} />}
      <span>{ROOM_COPY.typingMany(names)}</span>
    </div>
  );
}
