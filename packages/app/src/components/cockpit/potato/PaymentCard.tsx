// A payment card in the thread: the bot is at a payment page and asks to use one of the owner's saved cards. It shows the site and
// the amount as the BOT'S words (a claim), the page the app really sees in front, a list of saved cards (brand, last 4, expiry)
// and two buttons: Fill and pay, and Not now. Fill and pay sends only the card's id to the app, which reads the number from the
// OS credential store, fills the page's own card boxes, submits the form and clears the boxes. The number and the code never reach
// this screen, and the bot is told "filled" or "declined". Every use is one click: there is no "without asking" option.
import { useCallback, useEffect, useState } from 'react';
import { localized, t } from '../../../lib/i18n';
import { plainError, type PotatoDecisionCard, type PotatoLoginOrigin } from '../../../lib/potato';
import type { VaultItem } from '../../../lib/vault';
import '../../../styles/cockpit-potato-cards.css';

export const PAYMENT_COPY = localized({
  claim: 'The bot says:',
  noCards: 'You have no saved card. Add one in Settings > Vault first.',
  chooseCard: 'Card to use',
  warning: 'Fill and pay puts the card into the page in front and submits the form. That can charge the card.',
  privacy: 'The app fills the card for you and the bot is not shown the number or the code. The page you pay on can read them, and so could a program the bot left running, so pay only on a site you trust.',
  checking: 'Checking which page is in front…',
  noPage: "No page could be read in the bot's browser. Open the payment page first, then check again.",
  checkAgain: 'Check again',
  filling: 'Filling the card… this can take a few seconds.',
  fill: 'Fill and pay',
  notNow: 'Not now',
  problem: 'That did not work. Try again.',
  inFront: (site: string) => t('Page in front: {site}', { site }),
  mismatch: (asked: string, actual: string) => t('The page in front is {actual}, not {asked}. Filling is off.', { actual, asked }),
  filled: (site: string) => t('Filled in your card on {site}.', { site }),
});

const plainSite = (origin: string) => origin.replace(/^https:\/\//, '');

export interface PaymentCardProps {
  botName: string;
  card: PotatoDecisionCard;
  /** The card's text. Shown as text. */
  text: string;
  answer?: string | null;
  loadOrigin: () => Promise<PotatoLoginOrigin>;
  /** The saved cards, metadata only. */
  loadCards: () => Promise<VaultItem[]>;
  /** Fill and pay with this saved card. Rejects with a sentence on failure. */
  onFill: (itemId: string) => Promise<void>;
  onNotNow: () => Promise<void>;
}

export function PaymentCard({ botName, card, text, answer, loadOrigin, loadCards, onFill, onNotNow }: PaymentCardProps) {
  const site = card.vault?.site ?? '';
  const askedSite = plainSite(site);
  const open = answer == null;
  const [front, setFront] = useState<PotatoLoginOrigin | 'checking'>('checking');
  const [cards, setCards] = useState<VaultItem[] | null>(null);
  const [picked, setPicked] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  const check = useCallback(() => {
    setFront('checking');
    loadOrigin().then(
      (seen) => setFront(seen),
      () => setFront({ site, origin: null, matches: false }),
    );
  }, [loadOrigin, site]);

  useEffect(() => {
    if (!open) return;
    check();
    loadCards().then(
      (list) => {
        setCards(list);
        setPicked((cur) => cur || list[0]?.id || '');
      },
      () => setCards([]),
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps -- once per card; Check again is the person's button
  }, [open]);

  const run = async (work: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setProblem(null);
    try {
      await work();
    } catch (error) {
      setProblem(plainError(error, PAYMENT_COPY.problem));
    } finally {
      setBusy(false);
    }
  };

  if (answer != null) {
    const filled = answer === 'choice:0';
    return (
      <section className="ck-potato-card ck-potato-decision ck-potato-login is-closed" aria-label={t('Payment card from {name}', { name: botName })}>
        <p className="ck-potato-card-title">{text}</p>
        <p className="ck-sub ck-potato-decision-result">{filled ? PAYMENT_COPY.filled(askedSite) : answer === 'cancelled' ? t('Cancelled.') : t('You chose: Not now.')}</p>
      </section>
    );
  }

  const matches = front !== 'checking' && front.matches;
  const seen = front === 'checking' ? null : front.origin;
  const ready = !busy && matches && picked !== '';
  return (
    <section className="ck-potato-card ck-potato-decision ck-potato-login" data-kind={t('Payment')} data-status={t('Needs your OK')} aria-label={t('Payment card from {name}', { name: botName })}>
      <span className="ck-potato-card-ic" data-icon="payment" aria-hidden="true" />
      <p className="ck-potato-card-title">{text}</p>
      <p className="ck-sub ck-potato-card-fact">
        {PAYMENT_COPY.claim} {askedSite}
        {card.vault?.amount ? `, ${card.vault.amount}` : ''}
      </p>
      <p className="ck-sub ck-potato-login-front" role="status">
        {front === 'checking' ? PAYMENT_COPY.checking : seen === null ? PAYMENT_COPY.noPage : front.matches ? PAYMENT_COPY.inFront(plainSite(seen)) : PAYMENT_COPY.mismatch(askedSite, plainSite(seen))}{' '}
        {front !== 'checking' && !front.matches && (
          <button type="button" className="ck-btn ck-btn--plain" disabled={busy} onClick={check}>
            {PAYMENT_COPY.checkAgain}
          </button>
        )}
      </p>
      {cards !== null && cards.length === 0 && <p className="ck-sub ck-potato-card-fact">{PAYMENT_COPY.noCards}</p>}
      {cards !== null && cards.length > 0 && (
        <label className="ck-potato-login-field">
          <span className="ck-sub">{PAYMENT_COPY.chooseCard}</span>
          <select className="ck-potato-add-input" value={picked} disabled={busy} onChange={(e) => setPicked(e.target.value)}>
            {cards.map((c) => (
              <option key={c.id} value={c.id}>
                {`${c.title} · ${c.brand ?? t('Card')} •••• ${c.last4 ?? ''}${c.exp ? ` · ${c.exp}` : ''}`}
              </option>
            ))}
          </select>
        </label>
      )}
      <div className="ck-potato-card-facts">
        <p className="ck-sub ck-potato-card-fact">{PAYMENT_COPY.warning}</p>
        <p className="ck-sub ck-potato-card-fact">{PAYMENT_COPY.privacy}</p>
      </div>
      {busy && (
        <p className="ck-sub ck-potato-card-fact" role="status">
          {PAYMENT_COPY.filling}
        </p>
      )}
      <div className="ck-potato-card-actions">
        <button type="button" className="ck-btn ck-btn--primary" disabled={!ready} onClick={() => void run(() => onFill(picked))}>
          {PAYMENT_COPY.fill}
        </button>
        <button type="button" className="ck-btn ck-btn--plain" disabled={busy} onClick={() => void run(onNotNow)}>
          {PAYMENT_COPY.notNow}
        </button>
      </div>
      {problem && (
        <p className="ck-sub ck-potato-card-problem" role="status">
          {problem}
        </p>
      )}
    </section>
  );
}
