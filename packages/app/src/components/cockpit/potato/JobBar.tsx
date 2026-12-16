// The pinned job bar at the top of a thread (Professional mode): the goal, the step the bot is on, how long the job has run,
// what it has spent, and Stop. Stop is the same person Stop the thread header uses. Shown only while a job runs or waits.
import { localized, t } from '../../../lib/i18n';
import type { PotatoJob } from '../../../lib/potato';
import { moneyText } from '../../../lib/potato-usage';
import { elapsedLabel } from '../../../lib/potato-work';
import '../../../styles/cockpit-potato-job.css';

export const JOB_COPY = localized({
  label: 'Job',
  waiting: 'Waiting for you',
  steps: (n: number) => (n === 1 ? t('1 step done') : t('{n} steps done', { n })),
  starting: 'Starting',
  stop: 'Stop',
});

export interface JobBarProps {
  job: PotatoJob;
  /** The clock: the elapsed time is measured to this. */
  now: number;
  onStop: () => void;
}

/** The time the job has worked: finished turns plus the open one, so a PC that was off does not count. */
export function workedLabel(job: PotatoJob, now: number): string {
  if (job.workedMs === undefined) return elapsedLabel(now - job.startedMs);
  return elapsedLabel(job.workedMs + (job.turnStartedMs ? Math.max(0, now - job.turnStartedMs) : 0));
}

export function JobBar({ job, now, onStop }: JobBarProps) {
  const step = job.state === 'waiting' ? JOB_COPY.waiting : job.step || JOB_COPY.starting;
  return (
    <section className="ck-potato-job" aria-label={JOB_COPY.label}>
      <div className="ck-potato-job-main">
        <p className="ck-potato-job-goal" title={job.goal}>
          {job.goal}
        </p>
        <p className="ck-sub ck-potato-job-step" title={step}>
          {step}
        </p>
        <p className="ck-sub ck-potato-job-facts">
          {job.stepsTotal ? (
            <>
              <span>{JOB_COPY.steps(job.stepsTotal)}</span>
              <span aria-hidden="true"> · </span>
            </>
          ) : null}
          <span>{workedLabel(job, now)}</span>
          <span aria-hidden="true"> · </span>
          <span>{moneyText(job.spendNano)}</span>
        </p>
        <div className="ck-potato-job-bar" data-state={job.state} aria-hidden="true">
          <i />
        </div>
      </div>
      <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={onStop}>
        {JOB_COPY.stop}
      </button>
    </section>
  );
}
