// The "What should I look after?" picker (F-2): cards from the starter data. Each card says in one sentence what its helper will do.
// Helpers that work right away come first; the others wait behind "Needs more setup", grouped by what they need.
// "Choose" opens the name step, and only its "Create helper" runs the create, add, save and routine calls
// (lib/potato-starters). "Set up by hand" keeps the old companion sheet.
import { useEffect, useRef, useState } from 'react';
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
import { phaseOf } from './ComputerStep';
import { BotAvatar } from './HelperAvatar';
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
  /** The person has no helper yet: the title says so. */
  first?: boolean;
  /** Names already used: a second helper with the same name would be hard to tell apart. */
  taken?: readonly string[];
  /** What a new helper will think with. Null: nothing is chosen yet. */
  thinks?: string | null;
  /** That brain was really answered for (a key that works, a sign-in that is ready). */
  checked?: boolean;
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

/** The same limits the app enforces for a companion's name. */
const NAME_MAX = 24;

/** Null when the name can be used. */
export function helperNameProblem(name: string, taken: readonly string[]): string | null {
  const clean = name.trim();
  if (!clean) return t('Give your helper a name.');
  if ([...clean].length > NAME_MAX || /\p{Cc}/u.test(clean)) return t('Use a name of 1 to 24 letters.');
  if (taken.some((n) => n.toLowerCase() === clean.toLowerCase())) return t('You already have a helper with that name.');
  return null;
}

/** The starter's own name, numbered when a helper already has it. */
function freeName(base: string, taken: readonly string[]): string {
  let name = base;
  for (let n = 2; taken.some((x) => x.toLowerCase() === name.toLowerCase()); n++) name = `${base.slice(0, NAME_MAX - 3).trim()} ${n}`;
  return name;
}

const GROUPS = [
  { id: 'computer', label: 'Needs its computer' },
  { id: 'labs', label: 'Needs Notes or Watches in Labs' },
  { id: 'folder', label: 'Needs a project folder' },
] as const;

export function StarterPicker({ transports, onMade, onSetUpComputer, onSetUpByHand, onMove, onClose, paused, templates, thinkerBotId, labs, sandbox, first, taken = [], thinks, checked }: StarterPickerProps) {
  const lifeFlag = useLabsFlag('potato_life_enabled');
  const watchFlag = useLabsFlag('potato_watch_enabled');
  const flags = labs ?? { lifeOn: lifeFlag, watchOn: watchFlag };
  const [tplOpen, setTplOpen] = useState(false);
  // Escape closes it, Tab stays inside it, and focus goes back to the button that opened it.
  const box = useSheetKeys(onClose, paused);
  const [busy, setBusy] = useState(false);
  const making = useRef(false); // `busy` is read too late for two presses in one tick
  const [chosen, setChosen] = useState<StarterTemplate | null>(null);
  const [name, setName] = useState('');
  const [more, setMore] = useState(false);
  const title = useRef<HTMLHeadingElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<string | null>(null);
  // The title, not a button: pressing Enter twice on the way here must not create anything.
  useEffect(() => {
    (chosen ? field.current : title.current)?.focus();
  }, [chosen]);

  const make = async (starter: StarterTemplate) => {
    if (making.current) return;
    const problem = helperNameProblem(name, taken);
    if (problem) {
      setError(problem);
      field.current?.focus();
      return;
    }
    making.current = true;
    setBusy(true);
    setError(null);
    setProgress(null);
    try {
      const named = { ...starter, name: name.trim(), notes: starter.notes && { title: t(starter.notes.title) } };
      const failed = new Set<string>();
      const botId = await makeStarterBot(named, transports, (label, n, total) => setProgress(t('{step} ({n} of {total})', { step: label, n, total })), { ...flags, onSkipped: (w) => failed.add(w) });
      const makes = starterMakes(starter, transports, flags);
      const skipped = failed.size > 0 || starterNeedsLabs(starter, flags) !== null;
      const watchMade = makes.watch && !failed.has('watch');
      onMade(botId, [watchMade ? starterWatchNote() : null, skipped ? starterSkippedNote() : null].filter(Boolean).join(' ') || undefined);
    } catch (err) {
      setError(plainError(err, t(t('Could not make the helper.'))));
    } finally {
      making.current = false;
      setBusy(false);
      setProgress(null);
    }
  };

  const card = (starter: StarterTemplate) => (
    <article key={starter.id} className="ck-potato-starter" data-starter={starter.id}>
      <h3 className="ck-potato-starter-name">{t(starter.name)}</h3>
      <p className="ck-potato-starter-doing">{t(starter.doing)}</p>
      {starterNeedsLabs(starter, flags) && <p className="ck-potato-starter-note">{starterNeedsLabs(starter, flags)}</p>}
      {starter.needsComputer && (sandbox ? <ComputerStatusNote sandbox={sandbox} onSetUp={onSetUpComputer} /> : <ComputerNote onSetUp={onSetUpComputer} />)}
      <button
        type="button"
        className="ck-btn ck-btn--secondary ck-potato-starter-make"
        aria-label={t('Choose {name}', { name: t(starter.name) })}
        onClick={() => {
          setError(null);
          setName(freeName(t(starter.name), taken));
          setChosen(starter);
        }}
      >
        {t('Choose')}
      </button>
    </article>
  );
  const later = STARTERS.filter((s) => s.needs);
  const heading = chosen ? t('Name your helper') : first ? STARTER_COPY.firstTitle : STARTER_COPY.title;

  if (tplOpen && templates) {
    return <TemplateImportSheet templates={templates} transports={transports} thinkerBotId={thinkerBotId} onMade={onMade} onClose={() => setTplOpen(false)} />;
  }
  return (
    <div className="ck-potato-starters-overlay" role="presentation">
      <section ref={box} className="ck-potato-starters" role="dialog" aria-modal="true" aria-label={heading}>
        <header className="ck-potato-starters-head">
          <h2 ref={title} tabIndex={-1} className="ck-potato-starters-title">
            {heading}
          </h2>
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onClose}>
            {t('Close')}
          </button>
        </header>
        {!chosen && <p className="ck-sub ck-potato-starters-intro">{STARTER_COPY.intro}</p>}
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
        {chosen ? (
          <form
            className="ck-potato-name-step"
            onSubmit={(event) => {
              event.preventDefault();
              void make(chosen);
            }}
          >
            <span className="ck-potato-name-face" aria-hidden="true">
              {/* The same picture the list will show: it is drawn from the id, which is made from the name. */}
              <BotAvatar id={name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '')} size={56} />
            </span>
            <label htmlFor="ck-potato-helper-name">{t('Name')}</label>
            <input
              ref={field}
              id="ck-potato-helper-name"
              value={name}
              maxLength={NAME_MAX}
              readOnly={busy}
              onChange={(event) => {
                setName(event.target.value);
                setError(null);
              }}
            />
            <b>{t('What it does')}</b>
            <span className="ck-sub">{t(chosen.doing)}</span>
            {starterNeedsLabs(chosen, flags) && <span className="ck-sub">{starterNeedsLabs(chosen, flags)}</span>}
            <b>{t('Thinks with')}</b>
            <span className="ck-sub">{thinks ? (checked ? `✓ ${thinks} · ${t('checked')}` : thinks) : t('Not chosen yet. It cannot answer until you choose.')}</span>
            <span className="ck-sub">{t('You can change the name and what it does later.')}</span>
            <div className="ck-potato-name-actions">
              <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => setChosen(null)}>
                ‹ {t('Back')}
              </button>
              <button type="submit" className="ck-btn ck-btn--primary ck-btn--sm" aria-disabled={busy}>
                {busy ? t('Making…') : t('Create helper')}
              </button>
            </div>
          </form>
        ) : (
          <>
            <h3 className="ck-sub ck-potato-starters-group">{t('Ready now')}</h3>
            <div className="ck-potato-starters-grid">{STARTERS.filter((s) => !s.needs).map(card)}</div>
            <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm ck-potato-starters-more" aria-expanded={more} onClick={() => setMore((v) => !v)}>
              {t('Needs more setup ({n})', { n: later.length })}
            </button>
            {more &&
              GROUPS.map((group) => (
                <div key={group.id} data-group={group.id}>
                  <h3 className="ck-sub ck-potato-starters-group">{t(group.label)}</h3>
                  <div className="ck-potato-starters-grid">{later.filter((s) => s.needs === group.id).map(card)}</div>
                </div>
              ))}
          </>
        )}
        {!chosen && (<footer className="ck-potato-starters-foot">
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
        </footer>)}
      </section>
    </div>
  );
}
