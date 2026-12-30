// "I don't have any of these": get a DeepSeek key inside the welcome. The tick shows only after "Works." (or for a key
// the app already checked). The key goes straight to the system keychain and is never read back.
import { useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { GET_KEY_URL, type PotatoState, type PotatoTransport } from '../../../lib/potato';
import type { SecretsApi } from '../../../lib/secrets';
import { tauri } from '../../../lib/tauri';
import { KeyCheckForm } from './KeyCheckForm';

export interface KeyPathProps {
  transport: PotatoTransport;
  keyState: PotatoState['key'];
  secrets?: SecretsApi;
  /** A key was saved or checked: the app's state is read again, so coming back does not ask for it. */
  onChanged: () => void;
  onBack: () => void;
  /** "Next: pick a helper". */
  onNext: () => void;
}

export function KeyPath({ transport, keyState, secrets, onChanged, onBack, onNext }: KeyPathProps) {
  const [works, setWorks] = useState(keyState.set && !!keyState.checkedOk);
  const next = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (works) next.current?.focus();
  }, [works]);
  const open = () => void Promise.resolve(tauri.openExternalUrl(GET_KEY_URL)).catch(() => {});

  return (
    <div className="ck-potato-blank ck-potato-welcome">
      <div className="ck-potato-welcome-col">
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm ck-potato-welcome-back" onClick={onBack}>
          ‹ {t('Back')}
        </button>
        <h2>{t('Get a DeepSeek key')}</h2>
        <p className="ck-sub">{t('A key is a secret code. It lets your helper use DeepSeek to think. You pay DeepSeek, not Potato Bot. Usually cents a day.')}</p>
        <ol className="ck-potato-welcome-steps">
          <li>
            <span className="ck-potato-welcome-n" aria-hidden="true">1</span>
            <span className="ck-potato-welcome-text">{t('Open DeepSeek and make an account.')}</span>
            <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={open}>
              {t('Open DeepSeek')} ↗
            </button>
          </li>
          <li>
            <span className="ck-potato-welcome-n" aria-hidden="true">2</span>
            <span className="ck-potato-welcome-text">{t('Add a little money there. A key with no balance does not work.')}</span>
          </li>
          <li>
            <span className="ck-potato-welcome-n" aria-hidden="true">3</span>
            <span className="ck-potato-welcome-text">{t('Make a key there, copy it, and paste it below.')}</span>
          </li>
        </ol>
        {!works && (
          <>
            <KeyCheckForm provider="deepseek" transport={transport} saved={keyState.set} secrets={secrets} onChanged={onChanged} onWorks={() => setWorks(true)} />
            <p className="ck-sub ck-potato-welcome-hint">
              {t('Kept in your system keychain. The check sends one tiny message to DeepSeek.')}{' '}
              {t('Have another key (Claude API, OpenAI-compatible)? Set it in Settings.')}
            </p>
          </>
        )}
        {works && (
          <div className="ck-potato-welcome-result" role="status">
            <b>
              <span className="ck-potato-welcome-tick" aria-hidden="true">✓</span>
              {t('The key works.')}
            </b>
            <span className="ck-sub">{t('Your helpers will think with DeepSeek.')}</span>
            <button type="button" ref={next} className="ck-btn ck-btn--primary ck-btn--sm" onClick={onNext}>
              {t('Next: pick a helper')}
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
