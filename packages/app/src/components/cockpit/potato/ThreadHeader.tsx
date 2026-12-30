// The top of a bot's thread: a centred pill (face, name, the brain's state word) that floats over the messages, and at
// its right mood, voice, Stop / Start, and the button that opens or closes the bot panel (the monitor icon). Nothing here knows about the message list.
import { useEffect, useRef, useState } from 'react';
import type { AvatarId } from '../../../lib/companion';
import { brainLabel, brainStateWord, dollars, type PotatoBotView, type PotatoSettings, type TalkPersona } from '../../../lib/potato';
import { t } from '../../../lib/i18n';
import { openSettingsAt } from '../../../lib/openSettingsAt';
import { LIST_COPY, listStatus } from '../../../lib/potato-list';
import { PANEL_COPY } from '../../../lib/potato-panel';
import { THREAD_COPY } from '../../../lib/potato-thread';
import { NANO_PER_CENT } from '../../../lib/potato-usage';
import { botColorIndex } from '../../../lib/themes';
import { BotAvatar, useDuet } from './HelperAvatar';
import { faceFor } from '../../../lib/potato-duet';
import { RingWord } from './BotListRow';
import { MoodChip } from './MoodChip';
import { replyCostText } from './HoverActions';
import { PersonaSwitch } from './PersonaSwitch';
import { runButton } from './model';
import { FloatingButton } from './ui/FloatingButton';
import { Glyph } from './ui/Glyph';
import '../../../styles/cockpit-potato-thread.css';

export interface ThreadHeaderProps {
  bot: PotatoBotView;
  avatar: AvatarId;
  brain: PotatoSettings['brain'];
  /** "Through my agents": no mood, voice or Stop / Start of its own. */
  through: boolean;
  /** No answer yet: "Thinks with ..." and no tone buttons. */
  unanswered?: boolean;
  /** The agent whose chat on this PC is this helper's thread. */
  chatsWith?: string;
  onPersona: (next: TalkPersona) => void;
  onStop: () => void;
  onStart: () => void;
  /** The bot panel: whether it is open, and the button that toggles it. Absent: no button. */
  panel?: { open: boolean; onToggle: () => void; onOpenSettings?: () => void; onMenu?: () => void; menuOpen?: boolean };
}

export function ThreadHeader({ bot, brain, through, unanswered = false, chatsWith, onPersona, onStop, onStart, panel }: ThreadHeaderProps) {
  const action = through ? null : runButton(bot.brainState);
  const duet = useDuet();
  const status = listStatus(bot);
  // In a narrow thread the mood and the voice switch fold into this "..." menu so the head stays one line.
  const [more, setMore] = useState(false);
  const tools = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!more) return;
    const onDown = (e: MouseEvent) => !tools.current?.contains(e.target as Node) && setMore(false);
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      // The tools hide with the menu: focus inside them goes back to the "..." button instead of to the page.
      if (tools.current?.contains(document.activeElement)) tools.current.querySelector<HTMLElement>('.ck-potato-head-more')?.focus();
      setMore(false);
    };
    document.addEventListener('mousedown', onDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [more]);
  // Today's spend, against the daily cap: shown past half of it, and a line with a way to raise it past 80%.
  // The costs are estimates, so the words always say "about".
  const limitNano = bot.limitCents * NANO_PER_CENT;
  const limitOff = bot.limitOff === true;
  const share = !limitOff && limitNano > 0 ? bot.usedTodayNano / limitNano : 0;
  const limitWords = bot.limitCents % 100 === 0 ? `$${bot.limitCents / 100}` : dollars(bot.limitCents);
  // The spend lines: under the name in the old look, in the head's left corner in the new one.
  const today = (
    <>
      {limitOff && bot.usedTodayNano > 0 && <p className="ck-sub ck-potato-today">{t('Today {cost}', { cost: replyCostText(bot.usedTodayNano) })}</p>}
      {share > 0.5 && <p className="ck-sub ck-potato-today">{t('Today {cost} of {limit}', { cost: replyCostText(bot.usedTodayNano), limit: limitWords })}</p>}
      {share >= 0.8 && (
        <p className="ck-sub ck-potato-limit-line" role="status">
          {t("{name} has used most of today's limit.", { name: bot.name })}{' '}
          <button type="button" className="ck-potato-action" onClick={() => openSettingsAt('potato', 'potato-limit')}>
            {t('Raise limit')}
          </button>
        </p>
      )}
    </>
  );
  return (
    <header className="ck-potato-head">
      {duet && panel?.onMenu && (
        <FloatingButton className="ck-potato-head-menu" label={panel.menuOpen ? LIST_COPY.hide : LIST_COPY.show} expanded={!!panel.menuOpen} onClick={panel.onMenu}>
          <Glyph name="list" />
        </FloatingButton>
      )}
      {duet && <div className="ck-potato-head-left">{today}</div>}
      <div className="ck-potato-head-pill" data-bot={botColorIndex(bot.id)}>
      <BotAvatar id={bot.id} size={24} working={bot.typing} state={faceFor(status)} />
      <div className="ck-potato-head-main">
        <div className="ck-potato-head-line">
          <h1 className="ck-potato-name" title={panel?.onOpenSettings ? undefined : bot.name}>
            {panel?.onOpenSettings ? (
              <button type="button" className="ck-potato-name-btn" title={t('{name} settings', { name: bot.name })} onClick={panel.onOpenSettings}>
                {bot.name}
              </button>
            ) : (
              bot.name
            )}
          </h1>
          <p className="ck-sub ck-potato-brain">
            {chatsWith ? t('Chats with {agent} on this PC', { agent: chatsWith }) : bot.pcAgent ? t('{agent} on this PC', { agent: bot.pcAgent }) : unanswered && bot.brainState === 'needs_key' ? t('Nothing to think with yet') : unanswered ? t('Thinks with {x}', { x: brainLabel(brain) }) : brainLabel(brain)}{unanswered && bot.brainState === 'needs_key' && !bot.pcAgent ? null : <> · {duet && status ? <RingWord tone={status} word={status === 'working' || status === 'needs' ? LIST_COPY.status[status] : brainStateWord(bot.brainState) || LIST_COPY.status[status]} /> : brainStateWord(bot.brainState)}</>}
          </p>
        </div>
        {!duet && today}
      </div>
      </div>
      <div className={`ck-potato-head-tools${more ? ' is-open' : ''}`} ref={tools}>
      {!through && (
        <div className="ck-potato-head-extra">
          {/* The Professional pack has no mood, so the chip is not shown for it. */}
          {!unanswered && bot.talkPersona !== 'pro' && <MoodChip mood={bot.mood} />}
          {!unanswered && <PersonaSwitch value={bot.talkPersona} onChange={onPersona} />}
          {/* The New look keeps Stop in the "..." menu where the head is narrow. */}
          {action === 'stop' && duet && (
            <button type="button" className="ck-btn ck-btn--secondary ck-potato-head-stop" title={t('Stop {name}', { name: bot.name })} aria-label={t('Stop {name}', { name: bot.name })} onClick={onStop}>
              {t('Stop')}
            </button>
          )}
        </div>
      )}
      {action === 'stop' && !duet && (
        <button type="button" className="ck-btn ck-btn--secondary" title={t('Stop {name}', { name: bot.name })} aria-label={t('Stop {name}', { name: bot.name })} onClick={onStop}>
          {t('Stop')}
        </button>
      )}
      {action === 'start' && (
        <button type="button" className="ck-btn ck-btn--secondary" title={t('Start {name}', { name: bot.name })} aria-label={t('Start {name}', { name: bot.name })} onClick={onStart}>
          {t('Start')}
        </button>
      )}
      {!through && (
        <FloatingButton className="ck-potato-head-more" label={THREAD_COPY.more} expanded={more} onClick={() => setMore((v) => !v)}>
          <Glyph name="more" />
        </FloatingButton>
      )}
      {panel && (
        <FloatingButton
          className="ck-potato-panel-toggle"
          label={panel.open ? PANEL_COPY.hide : PANEL_COPY.show}
          title={`${panel.open ? PANEL_COPY.hide : PANEL_COPY.show} (${THREAD_COPY.panelShortcut})`}
          pressed={panel.open}
          onClick={panel.onToggle}
        >
          <Glyph name={duet ? 'laptop' : 'monitor'} />
        </FloatingButton>
      )}
      </div>
    </header>
  );
}
