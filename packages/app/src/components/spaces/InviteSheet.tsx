import { useEffect, useId, useState } from 'react';
import QRCode from 'qrcode';
import { Sheet } from '../cockpit/Sheet';
import { timeLeftText } from '../../lib/questions';
import type { SpaceInvite } from '../../lib/spaces';
import '../../styles/cockpit-spaces.css';
import { t } from '../../lib/i18n';

export interface InviteSheetProps {
  spaceName: string;
  invite: SpaceInvite;
  nowMs: number;
  onCancelInvite: () => void;
  onClose: () => void;
}

export function InviteSheet({ spaceName, invite, nowMs, onCancelInvite, onClose }: InviteSheetProps) {
  const titleId = useId();
  const [copied, setCopied] = useState(false);
  const [showQr, setShowQr] = useState(false);
  const [qrSrc, setQrSrc] = useState<string | null>(null);
  const left = Math.max(0, invite.expiresAtMs - nowMs);
  const open = invite.state === 'open' && left > 0;

  useEffect(() => {
    if (!showQr || !open) return;
    let alive = true;
    QRCode.toDataURL(invite.qr, { width: 192, margin: 1 }).then(
      (src: string) => {
        if (alive) setQrSrc(src);
      },
      () => {
        if (alive) setQrSrc(null);
      },
    );
    return () => {
      alive = false;
    };
  }, [showQr, open, invite.qr]);

  const [copiedWords, setCopiedWords] = useState(false);
  // "Copied" goes back to the button label after two seconds, so a second copy still reads as a click.
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(t);
  }, [copied]);
  useEffect(() => {
    if (!copiedWords) return;
    const t = setTimeout(() => setCopiedWords(false), 2000);
    return () => clearTimeout(t);
  }, [copiedWords]);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(invite.link);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  const copyWords = async () => {
    try {
      await navigator.clipboard.writeText(invite.words.join(' '));
      setCopiedWords(true);
    } catch {
      setCopiedWords(false);
    }
  };

  return (
    <Sheet labelledBy={titleId} role="dialog" onClose={onClose} className="ck-spaces-sheet">
      <h2 id={titleId} className="ck-spaces-sheet-title">{t('Invite someone to {name}', { name: spaceName })}</h2>
      {open ? (
        <>
          <div className="ck-spaces-sheet-scroll">
            <p className="ck-spaces-sheet-body">
              {t('Two things get someone in: the link and the 8 words. Send them one way each, so a stolen link is not enough.')}
            </p>
            <div className="ck-spaces-group">
              <div className="ck-spaces-card">
                <label className="ck-spaces-field">
                  <span>{t('Invite link: send this first')}</span>
                  <input readOnly value={invite.link} onFocus={(e) => e.currentTarget.select()} />
                </label>
                <div className="ck-spaces-row is-actions">
                  <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => void copy()}>
                    {copied ? t('Copied') : t('Copy link')}
                  </button>
                  <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => setShowQr((v) => !v)}>
                    {showQr ? t('Hide QR code') : t('Show QR code')}
                  </button>
                </div>
              </div>
            </div>
            <div className="ck-spaces-group">
              <p className="ck-spaces-group-title">{t('Invite words: say these out loud or send them in a different app')}</p>
              <ol className="ck-spaces-words" aria-label={t('Invite words')}>
                {invite.words.map((w, i) => (
                  <li key={i} className="ck-spaces-word">{w}</li>
                ))}
              </ol>
              <div className="ck-spaces-row is-actions">
                <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => void copyWords()}>
                  {copiedWords ? t('Copied') : t('Copy words')}
                </button>
              </div>
            </div>
            {showQr && (
              <div className="ck-spaces-qr">
                {qrSrc && <img src={qrSrc} alt={t('Invite QR code')} />}
                <p className="ck-spaces-hint">
                  {t("Scan this with the other computer's camera. The code holds the link and the words.")}
                </p>
              </div>
            )}
            <p className="ck-spaces-group-foot">
              {t('They open Potato Bot, go to Spaces, choose "I have an invite" and paste both. You will then be asked to let them in. Works once. Expires in {time}. After 5 wrong tries it stops working.', { time: timeLeftText(left) })}
            </p>
          </div>
          <div className="ck-sheet-actions">
            <button type="button" className="ck-btn ck-btn--secondary ck-spaces-actions-start is-danger" onClick={onCancelInvite}>{t('Cancel invite')}</button>
            <button type="button" className="ck-btn ck-btn--primary" onClick={onClose}>{t('Done')}</button>
          </div>
        </>
      ) : (
        <>
          <p className="ck-spaces-sheet-body">{inviteEndedText(invite, left)}</p>
          <div className="ck-sheet-actions">
            <button type="button" className="ck-btn ck-btn--primary" onClick={onClose}>{t('Close')}</button>
          </div>
        </>
      )}
    </Sheet>
  );
}

export function inviteEndedText(invite: SpaceInvite, leftMs: number): string {
  switch (invite.state) {
    case 'pending': return t('Someone used this invite. Answer their request to finish.');
    case 'used': return t('This invite was used.');
    case 'dead': return leftMs <= 0 ? t('This invite expired.') : t('This invite stopped working after 5 wrong tries.');
    case 'cancelled': return t('Invite cancelled.');
    case 'open': return t('This invite expired.');
  }
}
