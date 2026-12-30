// "Finish setting up", in the list after the first helper: what is done, and the two optional things (its computer, the
// phone). It can be hidden, and stays hidden. Only someone who made their first helper here sees it.
import { lazy, Suspense, useState } from 'react';
import { t } from '../../../lib/i18n';
import type { PotatoSettings, PotatoTransport } from '../../../lib/potato';
import type { SandboxTransport } from '../../../lib/potato-sandbox';

const FinishSheet = lazy(() => import('./FinishSheet').then((m) => ({ default: m.FinishSheet })));

const KEY = 'pm.potato.finish';
const ANSWERED_KEY = 'pm.potato.finish.answered';

export type FinishState = 'open' | 'hidden' | null;

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}
function write(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Not remembered: the entry may be back after a restart.
  }
}

export interface FinishInfo {
  state: FinishState;
  /** The first helper was just made. */
  start: () => void;
  hide: () => void;
  answered: boolean;
}

/** `answeredNow`: the open chat has an answer in it. */
export function useFinishSetup(answeredNow: boolean, settings: PotatoSettings, transport: Pick<PotatoTransport, 'settingsGet' | 'settingsSet'>): FinishInfo {
  const [state, setState] = useState<FinishState>(() => (read(KEY) as FinishState) ?? null);
  const set = (next: 'open' | 'hidden') => {
    write(KEY, next);
    setState(next);
  };
  if (state === 'open' && answeredNow) write(ANSWERED_KEY, '1');
  return {
    state: settings.finishHidden ? 'hidden' : state,
    start: () => state === null && set('open'),
    // The page's storage reaches the disk a few seconds late; the app's settings file is written at once.
    hide: () => {
      set('hidden');
      void transport.settingsGet().then((s) => transport.settingsSet({ ...s, finishHidden: true })).catch(() => {});
    },
    answered: answeredNow || read(ANSWERED_KEY) === '1',
  };
}

export interface FinishSetupProps {
  info: FinishInfo;
  /** What a new helper thinks with. Null: not chosen. */
  thinks: string | null;
  helper: string;
  sandbox?: SandboxTransport;
  onSetUpComputer?: () => void;
  mini?: boolean;
  onChange: () => void;
}

export function FinishSetup({ info, thinks, helper, sandbox, onSetUpComputer, mini, onChange }: FinishSetupProps) {
  const [open, setOpen] = useState(false);
  if (info.state !== 'open') return null;
  const done = [thinks !== null, true, info.answered].filter(Boolean).length;
  return (
    <>
      <button type="button" className="ck-potato-finish" title={mini ? t('Finish setting up') : undefined} onClick={() => setOpen(true)}>
        {mini ? (
          <span aria-label={t('Finish setting up')}>{done}/3</span>
        ) : (
          <>
            <b>{t('Finish setting up')}</b>
            <small>{t('{n} of 3 done', { n: done })}</small>
          </>
        )}
      </button>
      {open && (
        <Suspense fallback={null}>
          <FinishSheet
            thinks={thinks}
            helper={helper}
            answered={info.answered}
            done={done}
            sandbox={sandbox}
            onSetUpComputer={onSetUpComputer}
            onHide={info.hide}
            onChange={onChange}
            onClose={() => setOpen(false)}
          />
        </Suspense>
      )}
    </>
  );
}
