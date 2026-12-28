// The one switch of an agent on this PC: the bot's tools that can bring in text from outside. Off unless the owner turns it on.
import { t } from '../../../lib/i18n';

export function AdvancedPcTools({ on, onChange }: { on: boolean; onChange: (on: boolean) => void }) {
  return (
    <section className="ck-potato-adv-section" aria-labelledby="ck-adv-pc-tools">
      <ul className="ck-potato-adv-switches">
        <li className="ck-potato-adv-switch-row">
          <div className="ck-potato-adv-switch-text">
            <span id="ck-adv-pc-tools" className="ck-potato-adv-switch-label">
              {t('Terminal, browser and screen')}
            </span>
            <span className="ck-potato-adv-line">{t("Also lets it run commands, browse, use the screen and read files, all in the bot's computer. Web pages and command output can bring in text that tries to trick the agent. A bad page could also make it send this chat or the bot's files out to the internet.")}</span>
          </div>
          <button type="button" role="switch" aria-checked={on} aria-labelledby="ck-adv-pc-tools" className={`ck-potato-switch${on ? ' is-on' : ''}`} onClick={() => onChange(!on)}>
            <span className="ck-potato-adv-sr">{on ? t('On') : t('Off')}</span>
          </button>
        </li>
      </ul>
    </section>
  );
}
