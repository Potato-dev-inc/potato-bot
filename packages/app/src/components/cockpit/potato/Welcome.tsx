// The first run, with no bots yet: three steps to a first reply. The key step shows done once a model key is saved.
import { t } from '../../../lib/i18n';
import { openSettingsAt } from '../../../lib/openSettingsAt';
import { GET_KEY_URL } from '../../../lib/potato';
import { tauri } from '../../../lib/tauri';


export function Welcome({ keySet, onNewBot }: { keySet: boolean; onNewBot: () => void }) {
  return (
    <div className="ck-potato-blank ck-potato-welcome">
      <h2>{t('Make your first helper')}</h2>
      <p className="ck-sub">{t('Three steps, about a minute.')}</p>
      <ol className="ck-potato-welcome-steps">
        <li>
          <span className="ck-potato-welcome-n" aria-hidden="true">1</span>
          <span className="ck-potato-welcome-text">{t('Pick a starter')}</span>
          <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" onClick={onNewBot}>
            {t('New helper')}
          </button>
        </li>
        <li className={keySet ? 'is-done' : undefined}>
          <span className="ck-potato-welcome-n" aria-hidden="true">{keySet ? '✓' : '2'}</span>
          <span className="ck-potato-welcome-text">{keySet ? t('AI key saved') : t('Add your AI key')}</span>
          {!keySet && (
            <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => openSettingsAt('potato', 'potato-key', { focusField: true })}>
              {t('Add key')}
            </button>
          )}
        </li>
        <li>
          <span className="ck-potato-welcome-n" aria-hidden="true">3</span>
          <span className="ck-potato-welcome-text">{t('Say hello')}</span>
        </li>
      </ol>
      {!keySet && (
        <p className="ck-sub ck-potato-welcome-help">
          {t('A key is a secret code from an AI company. It lets your helper think and reply. Get one on their site, then paste it in Settings.')}
          <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={() => void Promise.resolve(tauri.openExternalUrl(GET_KEY_URL)).catch(() => {})}>
            {t('Get a key')}
          </button>
        </p>
      )}
    </div>
  );
}
