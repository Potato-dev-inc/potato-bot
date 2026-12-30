// One bot's thread (spec section 4), put together from its parts: the header, the "Needs you" banner, the first-run
// greeting and choice card (a new bot only), the message list, a card when the bot cannot answer, and the message box. Your bubbles are filled, the bot's are outlined. No colour.
// The computer itself lives in the bot panel (BotPanel); the thread only says when the bot needs the person there.
import { useEffect, useState, type ComponentProps } from 'react';
import type { AvatarId, CompanionTransport, CompanionView } from '../../../lib/companion';
import { t } from '../../../lib/i18n';
import { useAcpChatState } from '../../../hooks/useAcpChatState';
import { AGENT_CHOICE_EVENT, SANDBOX_NOTICE, acpPaneOf, readAcpPane, readAgentChoice } from '../../../lib/potato-agent-choice';
import { sendPaneMessage } from '../../../lib/paneOutbox';
import type { CockpitApi } from '../../../hooks/useCockpit';
import { AcpChatDock } from '../../chat/AcpChatDock';
import { AcpConfigChips } from '../../chat/AcpConfigChips';
import { COPY, PLAN_LIMIT, PLAN_SIGNED_OUT, STOPPED_BY_PERSON, floorMinute, plainError, type PotatoBotView, type PotatoJob, type PotatoJobFiles, type PotatoLiveCard, type PotatoMessage, type PotatoSettings, type PotatoTransport, type TalkPersona, type BrainKind } from '../../../lib/potato';
import { lastEditable } from '../../../lib/potato-thread';
import { firstRunDone, isNewBot, markFirstRunDone } from '../../../lib/potato-firstrun';
import type { ScreenTransport } from '../../../lib/potatoScreen';
import { SessionChatPanel } from '../../chat/SessionChatPanel';
import { PaneApprovalCard } from '../PaneApprovalCard';
import { BrainStateCard } from './BrainStateCard';
import { PlanStopCard } from './PlanStopCard';
import { KeyFixCard } from './KeyFixCard';
import { AnotherModel } from './AnotherModel';
import type { SecretsApi } from '../../../lib/secrets';
import type { ClaudePlanApi } from '../../../lib/potato-claude';
import { Composer } from './Composer';
import { ComposerModelMenu } from './ComposerModelMenu';
import type { BotSettingsTransport } from '../../../lib/potato-botsettings';
import { ComputerBanner, bannerDue } from './ComputerBanner';
import { starterOf } from '../../../lib/potato-starters';
import { FirstMessage } from './FirstMessage';
import { JobBar } from './JobBar';
import { JobFiles } from './JobFiles';
import { LiveCard } from './LiveCard';
import { ThreadHeader } from './ThreadHeader';
import { PANEL_COPY } from '../../../lib/potato-panel';
import { useDuet } from './HelperAvatar';
import { FloatingButton } from './ui/FloatingButton';
import { Glyph } from './ui/Glyph';
import { StatusPill } from './ui/StatusPill';
import { Transcript } from './Transcript';
import { useReadAloud } from './useReadAloud';
import { useScreenState } from './useScreenState';
import '../../../styles/cockpit-potato-thread.css';

export { MAX_MESSAGE } from '../../../lib/potato-composer';


/** What the thread needs to know about the bot panel next to it. */
export interface ThreadPanel {
  /** The panel is open. */
  open: boolean;
  /** The panel is open on its Computer tab: the banner has nothing to add. */
  computerShown: boolean;
  onToggle: () => void;
  /** The banner's button: open the panel on the Computer tab. */
  onOpenComputer: () => void;
  /** The bot's name in the head: opens the panel on its Advanced tab (this bot's own settings). */
  onOpenSettings?: () => void;
  /** Phone layout: the head's menu button shows or hides the helper list. */
  onMenu?: () => void;
  /** Phone layout: the helper list is open. */
  menuOpen?: boolean;
}

export interface ThreadViewProps {
  bot: PotatoBotView;
  messages: PotatoMessage[];
  /** The thread has been read at least once. False: "Say hello" is not shown yet, because the messages may be on their way. Default: true. */
  loaded?: boolean;
  settings: PotatoSettings;
  avatar: AvatarId;
  /** The label of the agent that does a helper's work (the companion's agent). */
  agentLabel: string;
  transport: PotatoTransport;
  onOpenSettings: () => void;
  /** The calls behind the composer's model menu (the app passes nothing; tests pass a fake). */
  botSettingsTransport?: BotSettingsTransport;
  claudePlanApi?: ClaudePlanApi;
  secrets?: SecretsApi;
  /** The agent's own models in that menu (tests pass a fake). */
  acpModelsApi?: ComponentProps<typeof ComposerModelMenu>['acpApi'];
  /** Said when a command fails and no card is there to say it. */
  onNotify: (text: string) => void;
  /** Called after a command, so the state is read again at once. */
  onChanged: () => void;
  /** The "Through my agents" brain has no thread of its own here: the thread is the companion's own chat, in its pane. */
  companionPaneId?: string | null;
  /** The companion behind this bot ("Through my agents"): the TUI agent it runs on. */
  companion?: CompanionView | null;
  /** Start or Try again on a terminal helper that is not running: the page asks first when it has to. */
  onStartAgent?: () => void;
  /** Every running agent pane: the bot can use one started with the full New agent flow. */
  panes?: readonly { id: string; agentType: string; title?: string | null; lane?: string | null; status?: string }[];
  /** Opens the New agent page (its folder, separate copy, login and lane choices). */
  onOpenNewAgent?: () => void;
  /** Its terminal agent is being started right now. */
  agentStarting?: boolean;
  /** The cockpit: an ACP chat's permission cards and Stop live here, as on its own pane. */
  cockpit?: CockpitApi;
  /** The companion's own page (the "Through my agents" line under the header). */
  onOpenCompanion?: (id: string) => void;
  /** Opens a helper's pane (the Open button of a finished helper). Absent: no button. */
  onOpenPane?: (paneId: string) => void;
  /** Whether that pane is still there; the button is shown only then. Default: yes. */
  paneExists?: (paneId: string) => boolean;
  /** The sandbox screen's way to the app: the "Needs you" banner reads it. Absent: no banner. */
  screen?: ScreenTransport;
  /** The bot panel next to the thread. Absent: no panel button and no banner button. */
  panel?: ThreadPanel;
  /** A message to scroll to and mark for a moment (a routine run's "Show reply"). */
  jumpTo?: { id: string; n: number } | null;
  /** `/new` in the message box: start the new-bot flow. Absent: the command is not offered. */
  onNewBot?: () => void;
  /** Passed in so a test can pin the clock. */
  now?: number;
}

export function ThreadView(props: ThreadViewProps) {
  const duet = useDuet();
  const { bot, messages, settings, avatar, agentLabel, transport, onOpenSettings, onNotify, onChanged, companionPaneId, panes, cockpit, onOpenCompanion, onOpenPane, paneExists, screen, panel, jumpTo, onNewBot, botSettingsTransport, claudePlanApi, secrets, acpModelsApi, now = Date.now() } = props;
  const [follow, setFollow] = useState(0);
  const [choice, setChoice] = useState<string>(() => readAgentChoice(bot.id));
  const acpAgentId = acpPaneOf(choice);

  const [acpPane, setAcpPane] = useState<string | null>(() => (acpAgentId ? readAcpPane(bot.id, acpAgentId) : null));
  const [told, setTold] = useState(false);
  // The Advanced panel owns the picker: it writes the choice and announces it here.
  useEffect(() => {
    const sync = (event: Event) => {
      const detail = (event as CustomEvent<{ botId?: string }>).detail;
      if (detail?.botId && detail.botId !== bot.id) return;
      const next = readAgentChoice(bot.id);
      setChoice(next);
      const agent = acpPaneOf(next);
      setAcpPane(agent ? readAcpPane(bot.id, agent) : null);
    };
    const onEvent = (event: Event) => sync(event);
    window.addEventListener(AGENT_CHOICE_EVENT, onEvent);
    return () => window.removeEventListener(AGENT_CHOICE_EVENT, onEvent);
  }, [bot.id]);
  // The pane the bot talks in right now: its companion's TUI terminal, or an ACP chat it started in its own folder.
  // A main work-area pane is never borrowed.
  const chatPaneId = acpAgentId ? acpPane : companionPaneId;
  const chatLane = panes?.find((p) => p.id === chatPaneId)?.lane ?? null;
  const chatIsAcp = !!acpAgentId || chatLane === 'acp';
  // A terminal helper: its question is shown under the chat, and its terminal is always one press away.
  const terminalId = !chatIsAcp && chatPaneId ? chatPaneId : null;
  const terminalStatus = terminalId ? panes?.find((p) => p.id === terminalId)?.status : undefined;
  const asksInTerminal = terminalStatus === 'waiting_input';
  const openTerminal = terminalId && onOpenPane ? () => onOpenPane(terminalId) : undefined;
  const terminalCard = terminalId && !!cockpit?.prompts?.[terminalId];
  const acpState = useAcpChatState(chatPaneId ?? '', chatIsAcp);
  // The engine reports `agents` for a bot whose brain is "through my agents", its own or the default.
  const through = bot.brainState === 'agents';
  // a helper with a chat of its own is asked too: its "tell it about the computer" button needs to know there is one
  const screenState = useScreenState(through && !chatPaneId ? undefined : screen);
  // A new bot (no messages yet) opens with the scripted first message. Once it has been used, the marker keeps it gone.
  const newBot = isNewBot(bot, messages);
  const [firstDone, setFirstDone] = useState(() => firstRunDone(bot.id));
  useEffect(() => {
    if (newBot) return;
    markFirstRunDone(bot.id);
    setFirstDone(true);
  }, [newBot, bot.id]);
  const showFirst = newBot && !firstDone;
  // "Use the computer" is offered only while the sandbox Labs switch is on.
  const computerOn = screenState?.enabled === true;
  useReadAloud(bot.id, messages, settings.voice);
  // The job bar (Professional mode): read again when the bot starts or stops, gets a card, or has new messages.
  const [job, setJob] = useState<PotatoJob | null>(null);
  // The files the job changed with its file tools (Restore for each); read together with the job.
  const [jobFiles, setJobFiles] = useState<PotatoJobFiles | null>(null);
  useEffect(() => {
    if (!transport.job) return;
    let live = true;
    const read = () => {
      transport.job!(bot.id).then(
        (next) => live && setJob(next),
        () => live && setJob(null),
      );
      transport.jobFiles?.(bot.id).then(
        (next) => live && setJobFiles(next),
        () => live && setJobFiles(null),
      );
    };
    read();
    // The app says `potato://changed` when a job starts, moves or stops (for this bot, or null for every bot): read again then.
    const unsub = transport.onChanged?.((changed) => {
      if (live && (changed === null || changed === bot.id)) read();
    });
    return () => {
      live = false;
      void unsub?.then((fn) => fn()).catch(() => {});
    };
  }, [transport, bot.id, bot.typing, bot.openCards, messages.length]);
  // The live cards of the bot's watches: read again whenever the app says something changed.
  const [liveCards, setLiveCards] = useState<PotatoLiveCard[]>([]);
  useEffect(() => {
    if (!transport.liveCards) return;
    let live = true;
    const read = () => void transport.liveCards!(bot.id).then((next) => live && setLiveCards(next), () => live && setLiveCards([]));
    read();
    const unsub = transport.onChanged?.((changed) => {
      if (live && (changed === null || changed === bot.id)) read();
    });
    return () => {
      live = false;
      void unsub?.then((fn) => fn()).catch(() => {});
    };
  }, [transport, bot.id, messages.length]);
  const jobRunning = job !== null && (job.state === 'running' || job.state === 'waiting');

  const run = async (call: () => Promise<unknown>, failed: string) => {
    try {
      await call();
      onChanged();
    } catch (error) {
      onNotify(plainError(error, failed));
    }
  };
  // The same path a typed message takes: the thread follows to the bottom, then the bot gets the words.
  const sendAsPerson = (text: string) => {
    setFollow((n) => n + 1);
    return run(() => transport.send(bot.id, text), t('Could not send that.'));
  };

  // Try again on a card: the same line, not a second copy of it.
  const retryLast = () => {
    setFollow((n) => n + 1);
    return run(() => transport.retry(bot.id), t('Could not send that.'));
  };

  const brain = bot.talkBrain ?? settings.brain;
  // The Claude plan used up or signed out has its own card. It is remembered here because saving a switch clears the
  // bot's error, and the card still has to say what changed. A turn, or another brain picked elsewhere, ends it.
  const planError = brain === 'anthropic_plan' && (bot.lastError === PLAN_LIMIT || bot.lastError === PLAN_SIGNED_OUT) ? bot.lastError : null;
  const [stopped, setStopped] = useState<{ code: string; to: BrainKind | null } | null>(null);
  if (planError && !bot.typing) {
    if (stopped?.code !== planError) setStopped({ code: planError, to: null });
  } else if (stopped && (bot.typing || (brain !== 'anthropic_plan' && brain !== stopped.to) || (brain === 'anthropic_plan' && !stopped.to))) {
    setStopped(null);
  }
  const planStop = stopped && !bot.typing && PLAN_CARD_STATES.includes(bot.brainState) ? stopped.code : null;

  // A missing or refused key has its own card. Once its field is open it stays until a turn runs or the brain changes,
  // because saving the key clears the problem and the card still has to offer the message again.
  // The brain that failed, when the engine says: after a fallback it is not the one the helper is set to.
  const failed = (bot.lastError === 'PROVIDER_AUTH' && bot.errorBrain) || brain;
  const keyBrain = failed === 'deepseek' || failed === 'go' ? failed : null;
  const keyRefused = bot.lastError === 'PROVIDER_AUTH';
  const [keyHeld, setKeyHeld] = useState<{ brain: 'deepseek' | 'go'; of: BrainKind; refused: boolean; to?: BrainKind } | null>(null);
  if (keyHeld && (bot.typing || (keyHeld.of !== brain && keyHeld.to !== brain))) setKeyHeld(null);
  const keyProblem = !bot.typing && (bot.brainState === 'needs_key' || (keyRefused && PLAN_CARD_STATES.includes(bot.brainState)));
  const keyShown = keyHeld?.brain ?? keyBrain;
  const keyFix = keyShown && !bot.typing && (keyProblem || !!keyHeld);

  // Until the first answer the head says what it thinks with and keeps the tone buttons out of the way. While the
  // thread is still being read, a helper that has talked before is not treated as new.
  const unanswered = !messages.some((m) => m.from.kind === 'bot') && (props.loaded !== false || bot.lastAt === null);

  const head = (
    <ThreadHeader
      bot={bot}
      avatar={avatar}
      brain={bot.talkBrain ?? settings.brain}
      through={through}
      unanswered={unanswered}
      chatsWith={through && acpAgentId ? acpState?.label || acpAgentId : undefined}
      onPersona={(next: TalkPersona) => void run(() => transport.setPersona(bot.id, next), t('Could not change the voice.'))}
      onStop={() => void run(() => transport.stopBot(bot.id), t('Could not stop it.'))}
      onStart={() => void run(() => transport.startBot(bot.id), t('Could not start it.'))}
      panel={panel && { open: panel.open, onToggle: panel.onToggle, onOpenSettings: panel.onOpenSettings, onMenu: panel.onMenu, menuOpen: panel.menuOpen }}
    />
  );

  const modelMenu = (placement: 'up' | 'down') => (
    <ComposerModelMenu
      botId={bot.id}
      defaultBrain={settings.brain}
      defaultGoModel={settings.goModel ?? ''}
      refresh={bot}
      transport={botSettingsTransport}
      acpApi={acpModelsApi}
      potato={transport}
      claudeApi={claudePlanApi}
      onChanged={onChanged}
      onNotify={onNotify}
      onOpenSettings={panel?.onOpenSettings ?? onOpenSettings}
      busy={bot.typing}
      placement={placement}
    />
  );

  if (through) {
    return (
      <section className="ck-potato-thread" aria-label={t('{name}, through your agents', { name: bot.name })}>
        {head}
        <p className="ck-sub ck-potato-through-note">{COPY.agentsOnly}</p>
        {/* The chat box is gone here, so the model menu stays: the way back to another brain. */}
        <div className="ck-potato-through-model">{modelMenu('down')}</div>
        {chatPaneId ? (
          // The chat pane: a new pane with the same id (a restart) needs a new chat.
          <>
            <div className="ck-potato-through-agent">
              {openTerminal && !asksInTerminal && (
                <button type="button" className="ck-btn ck-btn--secondary" onClick={openTerminal}>
                  {t('Open terminal')}
                </button>
              )}
              {computerOn && (
                <button
                  type="button"
                  className="ck-btn ck-btn--plain"
                  onClick={() => {
                    void sendPaneMessage(chatPaneId, SANDBOX_NOTICE)
                      .then(() => {
                        setTold(true);
                        onNotify(t('Sent the computer and Vercel instructions to the agent.'));
                      })
                      .catch((cause: unknown) => onNotify(plainError(cause, t('Could not send that to the agent.'))));
                  }}
                >
                  {told ? t('Instructions sent') : t('Tell this agent about the computer and Vercel')}
                </button>
              )}
            </div>
            {asksInTerminal && (
              <div className="ck-potato-banner" role="status">
                <StatusPill tone="strong">{t('Needs you')}</StatusPill>
                <p className="ck-potato-banner-text">{t("{name}'s agent is waiting for your answer in its terminal.", { name: bot.name })}</p>
                {openTerminal && (
                  <button type="button" className="ck-btn ck-btn--secondary" onClick={openTerminal}>
                    {t('Open terminal')}
                  </button>
                )}
              </div>
            )}
            <div className="ck-scroll ck-fade-in ck-potato-chat" key={chatPaneId}>
              <SessionChatPanel
                paneId={chatPaneId}
                waitingNote={chatIsAcp ? undefined : t("Starting {name}'s agent. The chat shows up here when it begins to write.", { name: bot.name })}
                reply={{ blockedReason: null }}
                dock={
                  chatIsAcp && cockpit ? (
                    <AcpChatDock c={cockpit} paneId={chatPaneId} paneName={bot.name} />
                  ) : terminalCard && cockpit ? (
                    <PaneApprovalCard c={cockpit} paneId={chatPaneId} onOpen={openTerminal} />
                  ) : undefined
                }
                screenAsk={
                  terminalId
                    ? { waiting: asksInTerminal, idle: !asksInTerminal && terminalStatus !== 'running', running: terminalStatus === 'running', covered: !!terminalCard, onOpenTerminal: openTerminal }
                    : undefined
                }
                slashCommands={chatIsAcp ? acpState?.commands : undefined}
                composerTop={chatIsAcp ? <AcpConfigChips paneId={chatPaneId} state={acpState} botId={bot.id} /> : undefined}
              />
            </div>
          </>
        ) : props.agentStarting ? (
          <p className="ck-sub ck-potato-through" role="status">{t("Starting {name}'s agent…", { name: bot.name })}</p>
        ) : (
          <div className="ck-potato-through">
            {props.companion?.state === 'stopped' && acpAgentId === null ? (
              // why it could not start, in the app's words, and what to do next
              <>
                <p className="ck-sub" role="alert">
                  {props.companion.stateLine} {t('Press Try again, or pick another model above.')}
                </p>
                {props.onStartAgent && (
                  <button type="button" className="ck-btn ck-btn--secondary" onClick={props.onStartAgent}>
                    {t('Try again')}
                  </button>
                )}
              </>
            ) : props.companion?.state === 'sleeping' && acpAgentId === null && props.onStartAgent ? (
              // a terminal helper whose agent does not start by itself: one press starts it
              <>
                <p className="ck-sub" role="status">{t('{name} is asleep. Press Start to run its agent.', { name: bot.name })}</p>
                <button type="button" className="ck-btn ck-btn--secondary" onClick={props.onStartAgent}>
                  {t('Start')}
                </button>
              </>
            ) : (
              <p className="ck-sub">{t('{name} has no agent chat yet. Pick an agent or start a chat in Settings > Model.', { name: bot.name })}</p>
            )}
            {onOpenCompanion && (
              <button type="button" className="ck-btn ck-btn--plain" onClick={() => onOpenCompanion(bot.id)}>
                {t('Open {name}', { name: bot.name })}
              </button>
            )}
          </div>
        )}
      </section>
    );
  }

  return (
    <section className="ck-potato-thread" aria-label={t('Chat with {name}', { name: bot.name })}>
      {head}
      {job && jobRunning && <JobBar job={job} now={now} onStop={() => void run(() => transport.stopBot(bot.id), t('Could not stop it.'))} />}
      {job && jobFiles && (jobFiles.files.length > 0 || jobFiles.overflow) && transport.restoreJobFile && (
        <JobFiles botId={bot.id} list={jobFiles} restore={(jobId, fileId) => transport.restoreJobFile!(bot.id, jobId, fileId)} onRestored={onChanged} />
      )}
      {panel && bannerDue(screenState, bot.id, panel.computerShown) && (
        <ComputerBanner botName={bot.name} reason={screenState?.reason ?? null} onOpen={panel.onOpenComputer} />
      )}
      {showFirst && <FirstMessage name={bot.name} persona={bot.talkPersona} computerOn={computerOn} onPick={sendAsPerson} starter={starterOf(bot.id)} keyMissing={bot.brainState === 'needs_key'} />}
      <Transcript
        bot={bot}
        messages={messages}
        agentLabel={agentLabel}
        transport={transport}
        onChanged={onChanged}
        onOpenPane={onOpenPane}
        paneExists={paneExists}
        followToken={follow}
        jumpTo={jumpTo}
        hideEmpty={showFirst || props.loaded === false}
        now={floorMinute(now)}
        voice={settings.voice}
        onSendText={sendAsPerson}
        onTakeControl={panel?.onOpenComputer}
        onTakeOver={
          screen || panel
            ? async () => {
                // The person has the screen first, so the bot's calls wait; then the computer opens where they can type.
                await screen?.takeOver();
                panel?.onOpenComputer();
              }
            : undefined
        }
      />

      {liveCards.map((c) => (
        <LiveCard key={c.id} card={c} onAct={(act) => transport.liveAct!(bot.id, c.id, act).then(() => onChanged())} />
      ))}

      {planStop ? (
      <PlanStopCard
        key={planStop}
        botId={bot.id}
        name={bot.name}
        code={planStop}
        transport={transport}
        botSettings={botSettingsTransport}
        claudeApi={claudePlanApi}
        lastAsked={unansweredAsk(messages)}
        onRetry={retryLast}
        onSwitch={(to) => setStopped((s) => s && { ...s, to })}
        onOpenBotSettings={panel?.onOpenSettings}
        onChanged={onChanged}
      />
      ) : keyFix ? (
      <KeyFixCard
        key={keyShown}
        name={bot.name}
        botId={bot.id}
        ownBrain={!!bot.talkBrain}
        botSettings={botSettingsTransport}
        claudeApi={claudePlanApi}
        onSwitch={(to) => setKeyHeld(to ? { brain: keyShown, of: brain, refused: keyRefused, to } : null)}
        provider={keyShown}
        refused={keyHeld ? keyHeld.refused : keyRefused}
        transport={transport}
        secrets={secrets}
        lastAsked={unansweredAsk(messages)}
        onRetry={retryLast}
        onOpen={() => setKeyHeld({ brain: keyShown, of: brain, refused: keyRefused })}
        onOpenBotSettings={panel?.onOpenSettings}
        onChanged={onChanged}
      />
      ) : (
      <BrainStateCard
        name={bot.name}
        state={bot.brainState}
        lastError={bot.lastError}
        blocked={bot.pcBlocked}
        limitCents={bot.limitCents}
        onStart={async () => {
          await transport.startBot(bot.id);
          onChanged();
        }}
        onOpenSettings={onOpenSettings}
        // "Continue" and "Try again" are the same call: the engine decides what is sent.
        onRetry={bot.typing ? undefined : retryLast}
        // A line cut off behind an earlier one has that one's reply after it: the engine says it is unanswered.
        lastAsked={unansweredAsk(messages) ?? (bot.lastError === 'unanswered' || bot.lastError === STOPPED_BY_PERSON ? ([...messages].reverse().find((m) => m.from.kind === 'you' && m.kind === 'text')?.text ?? null) : null)}
        working={bot.typing}
        tries={bot.work?.steps.reduce((most, s) => Math.max(most, (s.tool === 'retry' && s.attempt) || 0), 0) || undefined}
        brain={bot.talkBrain ?? settings.brain}
        onOpenBotSettings={panel?.onOpenSettings}
        told={messages.length > 0 && messages[messages.length - 1].kind === 'note'}
        another={
          (bot.lastError === 'PROVIDER_DOWN' || bot.lastError === 'PROVIDER_LIMIT' || bot.lastError === 'NETWORK') && panel?.onOpenSettings ? (
            <AnotherModel brain={brain} transport={transport} claudeApi={claudePlanApi} onOpen={panel.onOpenSettings} />
          ) : null
        }
      />
      )}

      <Composer
        bot={bot}
        transport={transport}
        onChanged={onChanged}
        onNotify={onNotify}
        onSent={() => setFollow((n) => n + 1)}
        lastSent={bot.typing ? undefined : lastEditable(messages)?.text}
        placeholder={bot.brainState !== 'needs_key' ? undefined : brain !== 'anthropic' ? t('Choose how {name} thinks, then say hello', { name: bot.name }) : COPY.composerNoKey(bot.name)}
        actions={{ onNewBot, onOpenComputer: panel?.onOpenComputer }}
        modelMenu={modelMenu('up')}
      />
      {duet && panel && (
        <div className="ck-potato-phonebar">
          <FloatingButton className="ck-potato-phonebar-computer" label={panel.open ? PANEL_COPY.hide : PANEL_COPY.show} pressed={panel.open} onClick={panel.onToggle}>
            <Glyph name="laptop" />
          </FloatingButton>
        </div>
      )}
    </section>
  );
}

/** The states a plan card may replace: the others (limit, stopped, missing program) say something more urgent. */
const PLAN_CARD_STATES: readonly string[] = ['ready', 'idle', 'restarting', 'needs_key'];

/** What the person wrote last, only while nothing from the bot came after it: asking again after a half-done turn would repeat its steps. */
export function unansweredAsk(messages: readonly PotatoMessage[]): string | null {
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.from.kind === 'bot' && !m.mid) return null;
    if (m.from.kind === 'you' && m.kind === 'text' && m.text.trim() !== '') return m.text;
  }
  return null;
}
