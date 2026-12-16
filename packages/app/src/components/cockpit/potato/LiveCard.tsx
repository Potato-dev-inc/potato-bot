// The live card of a "Wake me when" watch in the PC chat: the same card the phone draws (rows, folded hidden and promo lines, the
// bot's headline and summary, a fixed set of buttons, Dismiss all with Undo, and the one rule question). Words from a notification
// are drawn as text; a button name this file does not know is not drawn, so a notification cannot add one.
import { useState } from 'react';
import { t } from '../../../lib/i18n';
import { plainError, type PotatoLiveCard } from '../../../lib/potato';
import '../../../styles/cockpit-potato-cards.css';

const LABELS: Record<string, () => string> = {
  look: () => t('Look'),
  reply: () => t('Reply…'),
  dismiss: () => t('Dismiss all'),
  do: () => t('Do it'),
};
const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hour12: false });
const SHOW_ROWS = 6;

export function LiveCard({ card, onAct }: { card: PotatoLiveCard; onAct: (act: string) => Promise<void> }) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const press = async (act: string) => {
    if (busy) return;
    setBusy(true);
    setProblem(null);
    try {
      await onAct(act);
    } catch (error) {
      setProblem(plainError(error, t('That did not work. Try again.')));
    } finally {
      setBusy(false);
    }
  };
  const problemLine = problem && <p className="ck-sub ck-potato-card-fact" role="alert">{problem}</p>;

  if (card.dismissed) {
    const { at, count, ignored, used } = card.dismissed;
    return (
      <section className="ck-potato-card ck-potato-live is-closed" data-live={card.id} data-state="dismissed" aria-label={t('{app} notifications', { app: card.app })}>
        <p className="ck-sub">
          <strong>{t('Dismissed')}</strong> {t('{app} · {n} cleared', { app: card.app, n: count })}
          {ignored > 0 && ` · ${t('{n} ignored by your rules', { n: ignored })}`} · {clock(at)}{' '}
          {!used && <button type="button" className="ck-btn ck-btn--plain" data-act="undo" disabled={busy} onClick={() => void press('undo')}>{t('Undo')}</button>}
        </p>
        {card.offer && (
          <p className="ck-sub" data-offer={card.offer.value}>
            {t('Stop waking me for {app} {kind}?', { app: card.app, kind: card.offer.value })}{' '}
            <button type="button" className="ck-btn ck-btn--secondary" data-act="rule_yes" disabled={busy} onClick={() => void press('rule_yes')}>{t('Yes')}</button>{' '}
            <button type="button" className="ck-btn ck-btn--plain" data-act="rule_no" disabled={busy} onClick={() => void press('rule_no')}>{t('No')}</button>
          </p>
        )}
        {problemLine}
      </section>
    );
  }

  const plain = card.rows.filter((r) => !r.fold);
  const folded = card.rows.length - plain.length;
  const earlier = Math.max(0, plain.length - SHOW_ROWS) + card.more;
  return (
    <section className="ck-potato-card ck-potato-live" data-live={card.id} data-state="open" aria-label={t('{app} notifications', { app: card.app })}>
      <p className="ck-potato-card-title">
        {card.app} <span className="ck-sub">{t('{n} new', { n: card.rows.length + card.hidden + card.more })}</span>
      </p>
      {card.headline && <p className="ck-potato-card-title">{card.headline}</p>}
      {card.summary && <p className="ck-sub ck-potato-card-fact">{card.summary}</p>}
      <ul className="ck-potato-live-rows">
        {earlier > 0 && <li className="ck-sub">{t('{n} earlier', { n: earlier })}</li>}
        {plain.slice(-SHOW_ROWS).map((r) => (
          <li key={r.id} data-row={r.id}>
            <span className="ck-sub">{clock(r.at)}</span> {r.line}
          </li>
        ))}
        {folded > 0 && <li className="ck-sub" data-fold="promo">{t('{n} likes and promos', { n: folded })}</li>}
        {card.hidden > 0 && <li className="ck-sub" data-fold="hidden">{t('{n} hidden by your phone', { n: card.hidden })}</li>}
      </ul>
      <div className="ck-potato-card-actions">
        {card.buttons
          .filter((b) => b in LABELS)
          .map((b) => (
            <button key={b} type="button" className={`ck-btn ${b === 'look' ? 'ck-btn--primary' : 'ck-btn--secondary'}`} data-act={b} disabled={busy} onClick={() => void press(b)}>
              {LABELS[b]!()}
            </button>
          ))}
      </div>
      {problemLine}
    </section>
  );
}
