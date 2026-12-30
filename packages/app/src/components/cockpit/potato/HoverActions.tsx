// The little toolbar beside a message: Copy, Reply, then whatever the row adds (Speak, Save as file). It shows when the message is hovered or has the keyboard focus (and
// always on a touch screen). Copy puts the message's text on the clipboard; Reply sends a quote to the composer.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { t } from '../../../lib/i18n';
import { THREAD_COPY } from '../../../lib/potato-thread';
import { NANO_PER_CENT } from '../../../lib/potato-usage';
import '../../../styles/cockpit-potato-thread.css';

/** How long the button says "Copied". */
const COPIED_MS = 1500;

/** A cost in nano-dollars as a short estimate: "about 2¢", or "under 1¢" below a cent. Costs are estimates, so always "about". */
export function replyCostText(nano: number): string {
  const cents = Math.max(0, nano) / NANO_PER_CENT;
  if (cents < 1) return t('under 1¢');
  if (cents >= 100) return t('about {amount}', { amount: `$${(cents / 100).toFixed(2)}` });
  return t('about {amount}', { amount: `${Math.round(cents)}¢` });
}

export interface HoverActionsProps {
  text: string;
  onReply: () => void;
  /** More buttons after Reply, in order (Speak, then Save as file). */
  children?: ReactNode;
  /** A bot reply's estimated cost in nano-dollars. Absent: no cost is shown. */
  costNano?: number;
  /** The backup model that wrote this reply instead of the main one. */
  answeredBy?: string;
  /** The model that wrote this reply. */
  model?: string;
  /** The text the person has selected inside this message. Non-empty: a Quote selection button shows. */
  selectedText?: string;
  /** Quotes the selected text into the composer. */
  onQuoteSelected?: (text: string) => void;
  /** Your latest message only: brings the words back into the box to change and send again. Absent: no Edit button. */
  onEdit?: () => void;
}

/** The engine marks a plan's model in English (`anthropic_cli.rs` PLAN_NOTE). */
const PLAN_NOTE = ' on your Claude plan';
const planModel = (model: string) => (model.endsWith(PLAN_NOTE) ? t('{model} on your Claude plan', { model: model.slice(0, -PLAN_NOTE.length) }) : model);

export function HoverActions({ text, onReply, children, costNano, answeredBy, model, selectedText, onQuoteSelected, onEdit }: HoverActionsProps) {
  const [copied, setCopied] = useState<'yes' | 'no' | false>(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  useEffect(
    () => () => {
      if (timer.current !== null) clearTimeout(timer.current);
    },
    [],
  );

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied('yes');
    } catch {
      // No clipboard here, or it said no: say so for a moment instead of staying silent.
      setCopied('no');
    }
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = setTimeout(() => setCopied(false), COPIED_MS);
  };

  return (
    <div className="ck-potato-actions" role="toolbar" aria-label={THREAD_COPY.actionsLabel}>
      <button type="button" className="ck-potato-action" data-copied={copied === 'yes' || undefined} aria-label={t('Copy message')} onClick={() => void copy()}>
        {copied === 'yes' ? THREAD_COPY.copied : copied === 'no' ? THREAD_COPY.copyFailed : THREAD_COPY.copy}
      </button>
      <button type="button" className="ck-potato-action" aria-label={t('Reply to message')} onClick={onReply}>
        {THREAD_COPY.reply}
      </button>
      {onEdit && (
        <button type="button" className="ck-potato-action" aria-label={THREAD_COPY.editLabel} onClick={onEdit}>
          {THREAD_COPY.edit}
        </button>
      )}
      {selectedText && onQuoteSelected && (
        <button
          type="button"
          className="ck-potato-action"
          aria-label={t('Quote selection from message')}
          // Keeps the selection when the button is pressed, so the click still has the text.
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => onQuoteSelected(selectedText)}
        >
          {THREAD_COPY.quoteSelection}
        </button>
      )}
      {children}
      {answeredBy ? (
        <span className="ck-sub ck-potato-cost">{t('Answered by backup model {model}', { model: answeredBy })}</span>
      ) : (
        model && <span className="ck-sub ck-potato-cost">{planModel(model)}</span>
      )}
      {costNano !== undefined && <span className="ck-sub ck-potato-cost">{replyCostText(costNano)}</span>}
    </div>
  );
}
