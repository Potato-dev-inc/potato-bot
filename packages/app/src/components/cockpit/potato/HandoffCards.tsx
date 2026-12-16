// Jobs other AIs hand to the owner, drawn above the open chat while Labs "Job handoff" is on. One card at a time ("1 of 3"):
// a job that waits (Accept / Change / No), a question from the bot, text about to leave the computer, a stopped job. A job
// that is being worked on is one quiet line with Stop. Everything the other AI or a bot wrote is plain text nodes with
// `white-space: pre-wrap` (never markdown, never a link, never HTML). Nothing here takes focus or sends by itself.
import { useEffect, useMemo, useState } from 'react';
import { t, useLocale } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import { tauriHandoffTransport, type HandoffAnswer, type HandoffJob, type HandoffTransport } from '../../../lib/potato-handoff';
import '../../../styles/cockpit-potato-advanced.css';
import '../../../styles/cockpit-potato-cards.css';
import '../../../styles/cockpit-potato-handoff.css';
import { useHandoffJobs } from './useHandoffJobs';
import { useHandoffOn } from './useHandoffOn';

export interface HandoffBot {
  id: string;
  name: string;
  archived?: boolean;
}

/** Same numbers as the Rust group limits. */
const MIN_BOTS = 2;
const MAX_BOTS = 10;
const MAX_GROUP_NAME = 60;
/** Text longer than this is folded behind "Show all". */
export const FOLD_AT = 400;

const NEEDS_CARD = new Set(['waiting', 'needs_owner', 'review', 'stopped']);
const QUIET = new Set(['working', 'question']);

function Folded({ label, text }: { label: string; text: string }) {
  const [all, setAll] = useState(false);
  const long = text.length > FOLD_AT;
  const shown = !long || all ? text : `${Array.from(text).slice(0, FOLD_AT).join('')}…`;
  return (
    <div className="ck-potato-handoff-field">
      <span className="ck-potato-handoff-label">{label}</span>
      <p className="ck-potato-handoff-text">{shown}</p>
      {long && (
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" aria-expanded={all} onClick={() => setAll(!all)}>
          {all ? t('Show less') : t('Show all')}
        </button>
      )}
    </div>
  );
}

/** The bot's question: its last line, without the OWNER: marker. */
function ownerQuestion(job: HandoffJob): string {
  const last = [...job.talk].reverse().find((l) => l.who === 'bot')?.text ?? '';
  return last.replace(/^\s*OWNER:\s*/, '');
}

interface CardProps {
  job: HandoffJob;
  bots: HandoffBot[];
  transport: HandoffTransport;
  onAnswered: () => void;
}

/** Runs one answer; every button waits for it, and a failure shows the app's own sentence in the card. */
function useAnswer(job: HandoffJob, transport: HandoffTransport, onAnswered: () => void) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const run = async (answer: HandoffAnswer) => {
    if (busy) return;
    setBusy(true);
    setProblem(null);
    try {
      await transport.answer(job.id, answer);
      onAnswered();
    } catch (error) {
      setProblem(plainError(error, t('That did not work. Try again.')));
    } finally {
      setBusy(false);
    }
  };
  return { busy, problem, run };
}

function Problem({ text }: { text: string | null }) {
  return text ? (
    <p className="ck-potato-card-problem" role="alert">
      {text}
    </p>
  ) : null;
}

function WaitingCard({ job, bots, transport, onAnswered }: CardProps) {
  const { busy, problem, run } = useAnswer(job, transport, onAnswered);
  const group = job.kind === 'group';
  const [bot, setBot] = useState(() => (job.suggestedBot && bots.some((b) => b.id === job.suggestedBot) ? job.suggestedBot : ''));
  const [picked, setPicked] = useState<string[]>([]);
  const [groupName, setGroupName] = useState(job.groupName ?? '');
  const [editing, setEditing] = useState(false);
  const [title, setTitle] = useState(job.title);
  const [goal, setGoal] = useState(job.goal);
  const [done, setDone] = useState(job.doneSoFar ?? '');
  const [left, setLeft] = useState(job.left ?? '');
  const members = bots.filter((b) => picked.includes(b.id));
  const doers = group ? members : bots;
  const ready =
    !!bot &&
    doers.some((b) => b.id === bot) &&
    (!group || (members.length >= MIN_BOTS && members.length <= MAX_BOTS && groupName.trim().length > 0 && [...groupName.trim()].length <= MAX_GROUP_NAME)) &&
    (!editing || (title.trim().length > 0 && goal.trim().length > 0));

  const toggle = (id: string) => {
    const next = picked.includes(id) ? picked.filter((x) => x !== id) : [...picked, id];
    setPicked(next);
    // the first ticked bot does the job until the owner picks another, so Accept is never grey for a field out of view
    if (!next.includes(bot)) setBot(next[0] ?? '');
  };
  const accept = () => {
    const answer: Extract<HandoffAnswer, { kind: 'accept' }> = { kind: 'accept', bot };
    if (group) {
      answer.bots = members.map((b) => b.id);
      answer.groupName = groupName.trim();
    }
    if (editing) {
      answer.changes = { title: title.trim(), goal: goal.trim(), ...(done.trim() ? { doneSoFar: done.trim() } : {}), ...(left.trim() ? { left: left.trim() } : {}) };
    }
    void run(answer);
  };
  const heading = group ? t('{name} asks you to start a group for a job', { name: job.connName }) : t('{name} wants to hand you a job', { name: job.connName });
  const id = `hf-${job.id}`;

  return (
    <section className="ck-potato-card ck-potato-handoff-card" aria-label={heading}>
      <p className="ck-potato-handoff-head">{heading}</p>
      {editing ? (
        <div className="ck-potato-handoff-form">
          <label className="ck-potato-handoff-field" htmlFor={`${id}-title`}>
            <span className="ck-potato-handoff-label">{t('Title')}</span>
            <input id={`${id}-title`} className="ck-potato-adv-input" value={title} maxLength={200} onChange={(e) => setTitle(e.target.value)} />
          </label>
          <label className="ck-potato-handoff-field" htmlFor={`${id}-goal`}>
            <span className="ck-potato-handoff-label">{t('Goal')}</span>
            <textarea id={`${id}-goal`} className="ck-potato-adv-input ck-potato-adv-text" value={goal} onChange={(e) => setGoal(e.target.value)} />
          </label>
          <label className="ck-potato-handoff-field" htmlFor={`${id}-done`}>
            <span className="ck-potato-handoff-label">{t('Done so far')}</span>
            <textarea id={`${id}-done`} className="ck-potato-adv-input ck-potato-adv-text" value={done} onChange={(e) => setDone(e.target.value)} />
          </label>
          <label className="ck-potato-handoff-field" htmlFor={`${id}-left`}>
            <span className="ck-potato-handoff-label">{t('Still to do')}</span>
            <textarea id={`${id}-left`} className="ck-potato-adv-input ck-potato-adv-text" value={left} onChange={(e) => setLeft(e.target.value)} />
          </label>
        </div>
      ) : (
        <>
          <p className="ck-potato-handoff-title ck-potato-handoff-text">{job.title}</p>
          <Folded label={t('Goal')} text={job.goal} />
          {job.doneSoFar && <Folded label={t('Done so far')} text={job.doneSoFar} />}
          {job.left && <Folded label={t('Still to do')} text={job.left} />}
        </>
      )}
      {job.deadline && (
        <p className="ck-sub ck-potato-card-fact ck-potato-handoff-text">
          {t('Deadline:')} {job.deadline}
        </p>
      )}
      {job.links.length > 0 && (
        <div className="ck-potato-handoff-field">
          <span className="ck-potato-handoff-label">{t('Links (not opened)')}</span>
          <ul className="ck-potato-handoff-links">
            {job.links.map((link, i) => (
              <li key={i} className="ck-mono ck-potato-handoff-text">
                {link}
              </li>
            ))}
          </ul>
        </div>
      )}
      {group && job.roles.length > 0 && (
        <div className="ck-potato-handoff-field">
          <span className="ck-potato-handoff-label">{t('Roles asked for')}</span>
          <ul className="ck-potato-handoff-links">
            {job.roles.map((role, i) => (
              <li key={i} className="ck-potato-handoff-text">
                {role}
              </li>
            ))}
          </ul>
        </div>
      )}
      {group && (
        <>
          <label className="ck-potato-handoff-field" htmlFor={`${id}-group`}>
            <span className="ck-potato-handoff-label">{t('Team name')}</span>
            <input id={`${id}-group`} className="ck-potato-adv-input" value={groupName} maxLength={MAX_GROUP_NAME} onChange={(e) => setGroupName(e.target.value)} />
          </label>
          <fieldset className="ck-potato-handoff-field ck-potato-handoff-bots">
            <legend className="ck-potato-handoff-label">{t('Helpers in this team (pick 2 to 10)')}</legend>
            <div className="ck-potato-handoff-picklist">
              {bots.map((b) => (
                <label key={b.id} className="ck-potato-handoff-pick">
                  <input type="checkbox" checked={picked.includes(b.id)} disabled={busy} onChange={() => toggle(b.id)} />
                  <span>{b.name}</span>
                </label>
              ))}
            </div>
          </fieldset>
        </>
      )}
      <label className="ck-potato-handoff-field" htmlFor={`${id}-bot`}>
        <span className="ck-potato-handoff-label">{t('Who does it')}</span>
        <select id={`${id}-bot`} className="ck-potato-adv-input" value={bot} disabled={busy} onChange={(e) => setBot(e.target.value)}>
          <option value="">{t('Pick a helper…')}</option>
          {doers.map((b) => (
            <option key={b.id} value={b.id}>
              {b.name}
            </option>
          ))}
        </select>
      </label>
      <p className="ck-sub ck-potato-handoff-note">{t('The bot gets no tools, files or memory for this job. It can only think and write.')}</p>
      <Problem text={problem} />
      <div className="ck-potato-card-actions">
        {editing ? (
          <>
            <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" disabled={busy || !ready} onClick={accept}>
              {t('Accept changed job')}
            </button>
            <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => setEditing(false)}>
              {t('Cancel')}
            </button>
          </>
        ) : (
          <>
            <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" disabled={busy || !ready} onClick={accept}>
              {t('Accept')}
            </button>
            <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" disabled={busy} onClick={() => setEditing(true)}>
              {t('Change')}
            </button>
            <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => void run({ kind: 'no' })}>
              {t('No')}
            </button>
          </>
        )}
      </div>
    </section>
  );
}

function AskCard({ job, transport, onAnswered }: CardProps) {
  const { busy, problem, run } = useAnswer(job, transport, onAnswered);
  const [text, setText] = useState('');
  const heading = t('{bot} has a question about "{title}"', { bot: job.botName ?? t('The bot'), title: job.title });
  return (
    <section className="ck-potato-card ck-potato-handoff-card" aria-label={heading}>
      <p className="ck-potato-handoff-head">{heading}</p>
      <p className="ck-potato-handoff-text">{ownerQuestion(job)}</p>
      <label className="ck-potato-handoff-field" htmlFor={`hf-${job.id}-reply`}>
        <span className="ck-potato-handoff-label">{t('Your answer')}</span>
        <textarea id={`hf-${job.id}-reply`} className="ck-potato-adv-input ck-potato-adv-text" value={text} maxLength={4000} onChange={(e) => setText(e.target.value)} />
      </label>
      <p className="ck-sub ck-potato-handoff-note">{t('Your answer may show up in the result.')}</p>
      <Problem text={problem} />
      <div className="ck-potato-card-actions">
        <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" disabled={busy || text.trim().length === 0} onClick={() => void run({ kind: 'reply', text: text.trim() })}>
          {t('Send answer')}
        </button>
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => void run({ kind: 'no' })}>
          {t('Stop job')}
        </button>
      </div>
    </section>
  );
}

function ReviewCard({ job, transport, onAnswered }: CardProps) {
  const { busy, problem, run } = useAnswer(job, transport, onAnswered);
  const question = job.outgoing?.kind === 'question';
  const heading = question ? t('{bot} has a question for {name}', { bot: job.botName ?? t('The bot'), name: job.connName }) : t('{bot} finished "{title}"', { bot: job.botName ?? t('The bot'), title: job.title });
  return (
    <section className="ck-potato-card ck-potato-handoff-card" aria-label={heading}>
      <p className="ck-potato-handoff-head">{heading}</p>
      <p className="ck-potato-handoff-text ck-potato-handoff-outgoing">{job.outgoing?.text ?? ''}</p>
      <p className="ck-sub ck-potato-handoff-note">{t('This leaves your computer and goes to {name}.', { name: job.connName })}</p>
      <Problem text={problem} />
      <div className="ck-potato-card-actions">
        <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" disabled={busy} onClick={() => void run({ kind: 'share' })}>
          {t('Send it')}
        </button>
        <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" disabled={busy} onClick={() => void run({ kind: 'keep' })}>
          {t('Keep it here')}
        </button>
      </div>
    </section>
  );
}

function StoppedCard({ job, transport, onAnswered }: CardProps) {
  const { busy, problem, run } = useAnswer(job, transport, onAnswered);
  const heading = t('"{title}" from {name} stopped', { title: job.title, name: job.connName });
  return (
    <section className="ck-potato-card ck-potato-handoff-card" aria-label={heading}>
      <p className="ck-potato-handoff-head">{heading}</p>
      <p className="ck-potato-handoff-text">{t(job.reason ?? 'This job stopped.')}</p>
      <Problem text={problem} />
      <div className="ck-potato-card-actions">
        {job.botId && (job.kind !== 'group' || job.roomId) && (
          <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" disabled={busy} onClick={() => void run({ kind: 'accept', bot: job.botId! })}>
            {t('Try again')}
          </button>
        )}
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" disabled={busy} onClick={() => void run({ kind: 'no' })}>
          {t('Dismiss')}
        </button>
      </div>
    </section>
  );
}

function QuietLine({ job, transport, onAnswered }: Omit<CardProps, 'bots'>) {
  const { busy, problem, run } = useAnswer(job, transport, onAnswered);
  const state = job.status === 'question' ? t('waiting for {name} to answer', { name: job.connName }) : t('{bot} is working', { bot: job.botName ?? t('A bot') });
  return (
    <div className="ck-potato-handoff-quiet">
      <span className="ck-potato-handoff-text ck-potato-handoff-quiet-text">
        {job.connName}: {job.title} <small className="ck-sub">({state})</small>
      </span>
      <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" aria-label={t('Stop {title}', { title: job.title })} disabled={busy} onClick={() => void run({ kind: 'no' })}>
        {t('Stop')}
      </button>
      <Problem text={problem} />
    </div>
  );
}

export function HandoffCards({ bots, transport = tauriHandoffTransport, on }: { bots: HandoffBot[]; transport?: HandoffTransport; on?: boolean }) {
  useLocale();
  const flag = useHandoffOn();
  const enabled = on ?? flag;
  const { jobs, loaded, refresh } = useHandoffJobs(transport, enabled);
  const [focusId, setFocusId] = useState<string | null>(null);
  const live = useMemo(() => bots.filter((b) => !b.archived), [bots]);
  const needy = jobs.filter((j) => NEEDS_CARD.has(j.status) && !j.closed);
  // what waits for the owner first, stopped jobs after
  const cards = [...needy.filter((j) => j.status !== 'stopped'), ...needy.filter((j) => j.status === 'stopped')];
  const quiet = jobs.filter((j) => QUIET.has(j.status));
  // The card on screen stays until its job is answered: a newer job never takes its place under the pointer.
  const shownId = (cards.find((j) => j.id === focusId) ?? cards[0])?.id ?? null;
  useEffect(() => setFocusId(shownId), [shownId]);
  if (!enabled || !loaded || (cards.length === 0 && quiet.length === 0)) return null;

  const at = Math.max(0, cards.findIndex((j) => j.id === shownId));
  const job = cards[at];
  const go = (to: number) => setFocusId(cards[(to + cards.length) % cards.length]!.id);
  const props = { bots: live, transport, onAnswered: refresh };
  const Card = !job ? null : job.status === 'waiting' ? WaitingCard : job.status === 'needs_owner' ? AskCard : job.status === 'review' ? ReviewCard : StoppedCard;

  return (
    <div className="ck-potato-handoff" role="region" aria-label={t('Jobs from other AIs')}>
      {job && Card && (
        <div className="ck-potato-handoff-scroll">
          {cards.length > 1 && (
            <div className="ck-potato-handoff-pager">
              <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" aria-label={t('Previous job')} onClick={() => go(at - 1)}>
                ‹
              </button>
              <span aria-live="polite">{t('{n} of {total}', { n: at + 1, total: cards.length })}</span>
              <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" aria-label={t('Next job')} onClick={() => go(at + 1)}>
                ›
              </button>
            </div>
          )}
          <Card key={`${job.id}:${job.status}`} job={job} {...props} />
        </div>
      )}
      {quiet.length > 0 && (
        <div className="ck-potato-handoff-quiets">
          {quiet.map((q) => (
            <QuietLine key={q.id} job={q} transport={transport} onAnswered={refresh} />
          ))}
        </div>
      )}
    </div>
  );
}
