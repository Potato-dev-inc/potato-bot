// The "What should I look after?" picker (F-2): cards from the starter data. Each card says in one sentence what its helper will do.
// "Make this helper" calls the existing create, add, save and routine calls (lib/potato-starters). A card that needs the
// computer says so and offers the computer's set-up button. "Set up by hand" keeps the old companion sheet.
import { useEffect, useState } from 'react';
import { useSheetKeys } from '../Sheet';
import { plainError } from '../../../lib/potato';
import { COMPUTER_COPY } from '../../../lib/potato-computer';
import { t } from '../../../lib/i18n';
import { PORTABLE_COPY } from '../../../lib/potato-portable';
import { useLabsFlag } from './LifeTab';
import { STARTERS, STARTER_COPY, makeStarterBot, starterMakes, starterNeedsLabs, starterSkippedNote, starterWatchNote, type StarterTemplate, type StarterTransports } from '../../../lib/potato-starters';
import { TEMPLATE_COPY, type TemplatesTransport } from '../../../lib/potato-templates';
import { TemplateImportSheet } from './TemplateImportSheet';
import type { SandboxTransport } from '../../../lib/potato-sandbox';
import { useSandbox } from '../../settings/sandbox/useSandbox';
import { phaseOf } from './Welcome';
import '../../../styles/cockpit-potato-starters.css';

export interface StarterPickerProps {
  transports: StarterTransports;
  /** Called with the new helper's id once every step has run, and a line to show when something is left to do on the phone. */
  onMade: (botId: string, note?: string) => void;
  /** Test override of the two Labs switches (Life notes, Watches). Absent: read from the settings. */
  labs?: { lifeOn: boolean; watchOn: boolean };
  /** Opens the computer's set-up wizard. Absent: the set-up button is not drawn. */
  onSetUpComputer?: () => void;
  /** The computer's status: a card says nothing about a computer that is ready. Absent: the note and button always show. */
  sandbox?: SandboxTransport;
  /** Opens the old setup sheet (a custom agent, persona and folder). */
  onSetUpByHand: () => void;
  /** Opens "Move bots" (a bot file, ChatGPT or Claude, a backup). Absent: the button is not drawn. */
  onMove?: () => void;
  onClose: () => void;
  /** Another sheet (the computer's set-up) is open on top: Escape and Tab are left to it. */
  paused?: boolean;
  /** Labs switch Templates is on: "From a template" is drawn. `thinkerBotId` is the helper that fits a template to the person. */
  templates?: TemplatesTransport;
  thinkerBotId?: string;
}

function ComputerNote({ onSetUp }: { onSetUp?: () => void }) {
  return (
    <p className="ck-potato-starter-note">
      {STARTER_COPY.needsComputer}
      {onSetUp && (
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm ck-potato-starter-setup" onClick={onSetUp}>
          {COMPUTER_COPY.setUpButton}
        </button>
      )}
    </p>
  );
}

function ComputerStatusNote({ sandbox, onSetUp }: { sandbox: SandboxTransport; onSetUp?: () => void }) {
  const { view, failed } = useSandbox(sandbox);
  if (!view) return failed ? <ComputerNote onSetUp={onSetUp} /> : null;
  const phase = phaseOf(view);
  if (phase === 'done') return null;
  if (phase === 'setting') return <p className="ck-potato-starter-note">{t("The helper's computer is being set up.")}</p>;
  // Set up but it did not start: nothing to set up again (the Computer tab has Start).
  return <ComputerNote onSetUp={phase === 'broken' ? undefined : onSetUp} />;
}

export function StarterPicker({ transports, onMade, onSetUpComputer, onSetUpByHand, onMove, onClose, paused, templates, thinkerBotId, labs, sandbox }: StarterPickerProps) {
  const lifeFlag = useLabsFlag('potato_life_enabled');
  const watchFlag = useLabsFlag('potato_watch_enabled');
  const flags = labs ?? { lifeOn: lifeFlag, watchOn: watchFlag };
  const [tplOpen, setTplOpen] = useState(false);
  // Escape closes it, Tab stays inside it, and focus goes back to the button that opened it.
  const box = useSheetKeys(onClose, paused);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<string | null>(null);
  useEffect(() => {
    box.current?.querySelector<HTMLElement>('.ck-potato-starter-make')?.focus();
  }, [box]);

  const make = async (starter: StarterTemplate) => {
    if (busy) return;
    setBusy(starter.id);
    setError(null);
    setProgress(null);
    try {
      const named = { ...starter, name: t(starter.name), notes: starter.notes && { title: t(starter.notes.title) } };
      const failed = new Set<string>();
      const botId = await makeStarterBot(named, transports, (label, n, total) => setProgress(t('{step} ({n} of {total})', { step: label, n, total })), { ...flags, onSkipped: (w) => failed.add(w) });
      const makes = starterMakes(starter, transports, flags);
      const skipped = failed.size > 0 || starterNeedsLabs(starter, flags) !== null;
      const watchMade = makes.watch && !failed.has('watch');
      onMade(botId, [watchMade ? starterWatchNote() : null, skipped ? starterSkippedNote() : null].filter(Boolean).join(' ') || undefined);
    } catch (err) {
      setError(plainError(err, t(t('Could not make the helper.'))));
    } finally {
      setBusy(null);
      setProgress(null);
    }
  };

  if (tplOpen && templates) {
    return <TemplateImportSheet templates={templates} transports={transports} thinkerBotId={thinkerBotId} onMade={onMade} onClose={() => setTplOpen(false)} />;
  }
  return (
    <div className="ck-potato-starters-overlay" role="presentation">
      <section ref={box} className="ck-potato-starters" role="dialog" aria-modal="true" aria-label={STARTER_COPY.title}>
        <header className="ck-potato-starters-head">
          <h2 className="ck-potato-starters-title">{STARTER_COPY.title}</h2>
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onClose}>
            {t('Close')}
          </button>
        </header>
        <p className="ck-sub ck-potato-starters-intro">{STARTER_COPY.intro}</p>
        {progress && (
          <p role="status" className="ck-sub ck-potato-starters-intro">
            {progress}
          </p>
        )}
        {error && (
          <p role="alert" className="ck-potato-starters-error">
            {error}
          </p>
        )}
        <div className="ck-potato-starters-grid">
          {STARTERS.map((starter) => (
            <article key={starter.id} className="ck-potato-starter" data-starter={starter.id}>
              <h3 className="ck-potato-starter-name">{t(starter.name)}</h3>
              <p className="ck-potato-starter-doing">{t(starter.doing)}</p>
              {starterNeedsLabs(starter, flags) && <p className="ck-potato-starter-note">{starterNeedsLabs(starter, flags)}</p>}
              {starter.needsComputer &&
                (sandbox ? <ComputerStatusNote sandbox={sandbox} onSetUp={onSetUpComputer} /> : <ComputerNote onSetUp={onSetUpComputer} />)}
              <button
                type="button"
                className="ck-btn ck-btn--secondary ck-potato-starter-make"
                aria-label={busy === starter.id ? t('Making…') : t('Make this helper, {name}', { name: t(starter.name) })}
                disabled={busy !== null}
                onClick={() => void make(starter)}
              >
                {busy === starter.id ? t('Making…') : t('Make this helper')}
              </button>
            </article>
          ))}
        </div>
        <footer className="ck-potato-starters-foot">
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onSetUpByHand}>
            {STARTER_COPY.setByHand}
          </button>
          {templates && (
            <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={() => setTplOpen(true)}>
              {t(TEMPLATE_COPY.fromTemplate)}…
            </button>
          )}
          {onMove && (
            <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onMove}>
              {PORTABLE_COPY.moveTitle}…
            </button>
          )}
        </footer>
      </section>
    </div>
  );
}
