// "Fish is typing…" with the cockpit's dot spinner (it holds still under reduced motion).
import type { ReactNode } from 'react';
import { t } from '../../../lib/i18n';
import { COPY } from '../../../lib/potato';
import { ROOM_COPY } from '../../../lib/potato-rooms';
import { DotSpinner } from '../DotSpinner';

export function TypingRow({ name }: { name: string }) {
  return (
    <div className="ck-potato-typing" role="status">
      <DotSpinner status="running" label={t('Typing')} />
      <span>{COPY.typing(name)}</span>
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
