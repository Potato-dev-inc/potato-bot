// A new bot's scripted first message: the bot's own outlined bubble, in its persona, saying what it can do, then the
// choice card. Nothing is stored and nothing calls the brain; ThreadView decides when it shows (a bot with no messages).
import { t } from '../../../lib/i18n';
import type { TalkPersona } from '../../../lib/potato';
import { firstRunScript, visibleChoices, type FirstRunChoice } from '../../../lib/potato-firstrun';
import { starterIdeas, type StarterTemplate } from '../../../lib/potato-starters';
import { ChoiceCard } from './ChoiceCard';
import '../../../styles/cockpit-potato-firstrun.css';

export interface FirstMessageProps {
  name: string;
  persona: TalkPersona;
  /** The sandbox Labs switch is on: "Use the computer" and its line are shown. */
  computerOn: boolean;
  /** Sends the text of a choice as the person's first message. */
  onPick: (text: string) => Promise<void>;
  /** The starter that made this bot: its own line says what it does, and its three ideas replace the general choices. */
  starter?: StarterTemplate | null;
  /** The bot has no key yet: a pick would only wait, so the choices stay out and the card below says what to do. */
  keyMissing?: boolean;
}

export function FirstMessage({ name, persona, computerOn, onPick, starter, keyMissing }: FirstMessageProps) {
  const script = firstRunScript(persona, name, computerOn);
  const ideas = starter ? starterIdeas(starter.id) : [];
  const what = visibleChoices(computerOn).find((c) => c.id === 'what');
  const choices: FirstRunChoice[] = ideas.length
    ? [...ideas.map((text, i): FirstRunChoice => ({ id: `idea-${i}`, label: text, text })), ...(what ? [what] : [])]
    : visibleChoices(computerOn);
  return (
    <section className="ck-potato-firstrun" aria-label={t('Start with {name}', { name })}>
      <div className="ck-potato-line ck-potato-line--bot is-first">
        <div className="ck-potato-bubble ck-potato-bubble--bot">
          <p className="ck-potato-firstrun-text">{script.greeting}</p>
          {ideas.length && starter ? (
            <p className="ck-potato-firstrun-text">{t(starter.doing)}</p>
          ) : (
            <ul className="ck-potato-firstrun-points">
              {script.points.map((point) => (
                <li key={point}>{point}</li>
              ))}
            </ul>
          )}
          <p className="ck-potato-firstrun-text">{script.question}</p>
        </div>
      </div>
      {!keyMissing && <ChoiceCard choices={choices} onPick={onPick} />}
    </section>
  );
}
