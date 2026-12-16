// The quick switch for computer mode, in the Potato list's header. Shown only in the desktop app. The switch is saved
// by the app; Settings and the window read the same switch.
import { Glyph } from './ui/Glyph';
import { useState } from 'react';
import { isTauri } from '../../../lib/cockpit-api';
import { plainError } from '../../../lib/potato';
import { t } from '../../../lib/i18n';
import { useComputerMode } from '../../../hooks/useComputerMode';

export function ComputerModeToggle() {
  const computer = useComputerMode();
  const [error, setError] = useState<string | null>(null);
  if (!isTauri()) return null;

  const flip = () => {
    setError(null);
    computer.set(!computer.on).catch((failure) => setError(plainError(failure, t('Could not turn computer mode on.'))));
  };

  return (
    <>
      <button
        type="button"
        className={`ck-btn ck-btn--secondary ck-potato-computer-mode-toggle${computer.on ? ' is-on' : ''}`}
        aria-pressed={computer.on}
        disabled={!computer.ready || computer.busy}
        title={t('Computer mode — the app becomes your bot\'s computer. You control it with your mouse and keyboard.')}
        onClick={flip}
      >
        <Glyph name="monitor" />
        <span className="ck-potato-computer-mode-label">{computer.busy ? t('Starting…') : t('Computer mode')}</span>
      </button>
      {error && (
        <span role="alert" className="ck-sub">
          {error}
        </span>
      )}
    </>
  );
}
