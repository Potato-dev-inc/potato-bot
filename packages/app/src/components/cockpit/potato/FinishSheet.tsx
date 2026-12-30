// The sheet behind "Finish setting up".
import { t } from '../../../lib/i18n';
import { openSettingsAt } from '../../../lib/openSettingsAt';
import type { SandboxTransport } from '../../../lib/potato-sandbox';
import { Sheet } from '../Sheet';
import { ComputerStep } from './ComputerStep';

export interface FinishSheetProps {
  thinks: string | null;
  helper: string;
  answered: boolean;
  done: number;
  sandbox?: SandboxTransport;
  onSetUpComputer?: () => void;
  onHide: () => void;
  onClose: () => void;
  /** Opens the choice of how to think (the welcome's). */
  onChange: () => void;
}

export function FinishSheet({ thinks, helper, answered, done, sandbox, onSetUpComputer, onHide, onClose, onChange }: FinishSheetProps) {
  const go = (tab: 'phone') => {
    onClose();
    openSettingsAt(tab);
  };
  const row = (isDone: boolean, title: string, line: string, action?: { label: string; run: () => void }) => (
    <li className={isDone ? 'is-done' : undefined}>
      <span className="ck-potato-welcome-n" aria-hidden="true">{isDone ? '✓' : ''}</span>
      <span className="ck-potato-welcome-text">
        <b>{title}</b>
        <span className="ck-sub">{line}</span>
      </span>
      {action && (
        <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={action.run}>
          {action.label}
        </button>
      )}
    </li>
  );
  return (
    <Sheet onClose={onClose} role="dialog" labelledBy="ck-potato-finish-title" className="ck-potato-finish-sheet">
      <h2 id="ck-potato-finish-title">{t('Finish setting up')}</h2>
      <p className="ck-sub">{t('{n} of 3 done. The rest is optional.', { n: done })}</p>
      <ol className="ck-potato-welcome-steps">
        {row(thinks !== null, t('How it thinks'), thinks ?? t('Not chosen yet. It cannot answer until you choose.'), { label: t('Change'), run: () => { onClose(); onChange(); } })}
        {row(true, t('Your first helper'), helper)}
        {row(answered, t('First answer'), answered ? t('{name} answered you.', { name: helper }) : t('Say something to {name}.', { name: helper }))}
      </ol>
      {sandbox && <ComputerStep
          sandbox={sandbox}
          // This sheet closes first: two sheets would fight over the keyboard.
          onSetUpComputer={
            onSetUpComputer &&
            (() => {
              onClose();
              onSetUpComputer();
            })
          }
        />}
      <ol className="ck-potato-welcome-steps">{row(false, t('Your phone (optional)'), t('Use your helpers from your phone.'), { label: t('Set up'), run: () => go('phone') })}</ol>
      <div className="ck-potato-name-actions">
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onClose}>
          {t('Close')}
        </button>
        <button
          type="button"
          className="ck-btn ck-btn--plain ck-btn--sm"
          onClick={() => {
            onClose();
            onHide();
          }}
        >
          {t('Hide this')}
        </button>
      </div>
    </Sheet>
  );
}
