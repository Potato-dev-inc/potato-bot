// The Potato Bot page in the cockpit's main area (spec section 4): three regions. The bot list on the left, the open
// thread in the middle and, when the person opens it, the bot panel on the right (Computer, Routines, Advanced).
// It is reachable only while the Labs switch is on (the caller renders it only then). A bot is a companion, so
// "New helper" opens the companion sheet and turns what it makes into a bot.
import { lazy, memo, Suspense, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { t, useLocale } from '../../../lib/i18n';
import type { AvatarId, CompanionTransport, CompanionView } from '../../../lib/companion';
import { brainLabel, plainError, type BrainKind, type PotatoBotView, type PotatoState, type PotatoTransport } from '../../../lib/potato';
import { DeleteForeverSheet, FOREVER_COPY } from './DeleteForeverSheet';
import { isSearchShortcut, LIST_COPY } from '../../../lib/potato-list';
import { restoreLastRoom, tauriTrashTransport, type Notify, type TrashTransport } from '../../../lib/potato-trash';
import { groupCanShow, loadFor, SEARCH_COPY, tauriSearchTransport, type SearchHit, type SearchTransport } from '../../../lib/potato-search';
import type { PaletteItem } from '../../../lib/potato-palette';
import { ROOM_COPY, tauriRoomsTransport, type RoomsTransport } from '../../../lib/potato-rooms';
import { tauriFilesTransport, type FilesTransport } from '../../../lib/potato-files';
import type { SandboxTransport } from '../../../lib/potato-sandbox';
import type { ScreenTransport } from '../../../lib/potatoScreen';
import { usePotatoThread } from '../../../hooks/usePotato';
import { tauriBotSettingsTransport, type BotSettingsTransport } from '../../../lib/potato-botsettings';
import type { ClaudePlanApi } from '../../../lib/potato-claude';
import type { SecretsApi } from '../../../lib/secrets';
import { tauriRoutinesTransport, type RoutinesTransport } from '../../../lib/potato-routines';
import { CompanionSetupSheet } from '../companion/CompanionSetupSheet';
import { DEFAULT_TAB, type PanelTab } from '../../../lib/potato-panel';
import { BotList } from './BotList';
import { ComputerModeToggle } from './ComputerModeToggle';
import { CommandPalette } from './CommandPalette';
import { ShortcutsSheet } from './ShortcutsSheet';
import { DuetContext } from './HelperAvatar';
import { PotatoLayout } from './PotatoLayout';
import { SandboxWizardHost } from './SandboxWizardHost';
import { MoveBotsSheet } from './MoveBotsSheet';
import { StarterPicker } from './StarterPicker';
import { lifeCreate } from '../../../lib/potato-life';
import { watchSave } from '../../../lib/potato-watch';
import { tauriTemplatesTransport } from '../../../lib/potato-templates';
import { useLabsFlag } from './LifeTab';
import { HandoffCards } from './HandoffCards';
import { Welcome } from './Welcome';
import { FinishSetup, useFinishSetup } from './FinishSetup';
import { ThreadView } from './ThreadView';
import { pickOpenBot } from './model';
import { acceptStart, startAccepted, AGENT_CHOICE_EVENT, beforeAgentStart, readAgentChoice, restoreAgentChoice, takeAgentStart, takeUnanswered, agentAskAnswered } from '../../../lib/potato-agent-choice';
import { brainWords, type BrainWords } from '../../../lib/potato-brains';
import { tauriClaudePlanApi } from '../../../lib/potato-claude';
import { MODEL_CHANGED_EVENT } from '../../../lib/potato-botsettings';
import { Sheet } from '../Sheet';
import { StartAgentSheet } from './StartAgentSheet';
import { stopOldAgents } from '../../../lib/potato-agent-chat';
import { AgentChatHost } from './AgentChatHost';
import { potatoPageHidden, usePotatoKeys } from './potato-keys';
import { usePotatoLayout } from './usePotatoLayout';
import { usePotatoRooms } from './usePotatoRooms';

// The group chat and its sheet load on demand, so the main Vite chunk stays under its size limit.
const RoomThread = lazy(() => import('./RoomThread').then((m) => ({ default: m.RoomThread })));
const NewGroupSheet = lazy(() => import('./NewGroupSheet').then((m) => ({ default: m.NewGroupSheet })));
// The Artifacts page and the bot panel (with its Advanced, Computer and Routines tabs) load when opened.
const ArtifactsPage = lazy(() => import('./ArtifactsPage').then((m) => ({ default: m.ArtifactsPage })));
const SearchChatsPage = lazy(() => import('./SearchChatsPage').then((m) => ({ default: m.SearchChatsPage })));
const BotPanel = lazy(() => import('./BotPanel').then((m) => ({ default: m.BotPanel })));
const RoomPanel = lazy(() => import('./RoomPanel').then((m) => ({ default: m.RoomPanel })));
// The quiet fallback while a lazy group piece loads: an empty monochrome region, no spinner.
const LAZY_FALLBACK = <div className="ck-potato-blank" aria-hidden="true" />;

export interface PotatoPageProps {
  state: PotatoState;
  /** Goes up on every change; the open thread reads again when it moves. */
  version: number;
  transport: PotatoTransport;
  companionTransport: CompanionTransport;
  /** The companions: a bot's face and agent come from its companion. Null: no companion backend. */
  companions: CompanionView[] | null;
  openBotId: string | null;
  onOpenBot: (botId: string) => void;
  /** Called after a command, so the state is read again at once. */
  onChanged: () => void;
  /** Called after the sheet made a companion, so the companion list is read again. */
  onCompanionsChanged: () => void;
  onNotify: Notify;
  onOpenSettings: () => void;
  /** Opens a companion's own page ("Through my agents"). */
  onOpenCompanion?: (id: string) => void;
  /** Opens a helper's pane (the Open button of a finished helper), and says whether the pane is still there. */
  onOpenPane?: (paneId: string) => void;
  paneExists?: (paneId: string) => boolean;
  /** The Advanced tab's calls to the engine. Absent: the app's own. */
  botSettings?: BotSettingsTransport;
  /** The Claude program's state and sign-in, and the keychain: for the welcome and the plan cards. */
  claudePlanApi?: ClaudePlanApi;
  secrets?: SecretsApi;
  /** The Computer panel's way to the app (the sandbox screen). Absent: no panel. */
  screenTransport?: ScreenTransport;
  /** The sandbox's commands for the Computer tab's upkeep section and its set up card. Absent: neither is drawn. */
  sandboxTransport?: SandboxTransport;
  /** The Computer tab's Files section. Tests pass a fake; the app passes nothing. */
  filesTransport?: FilesTransport;
  /** The routines calls for a starter bot's routine. Absent: the app's own. */
  routines?: RoutinesTransport;
  /** Every running agent pane, for binding one started with the full New agent flow. */
  panes?: readonly { id: string; agentType: string; title?: string | null; lane?: string | null }[];
  /** Opens the New agent page. */
  onOpenNewAgent?: () => void;
  /** The cockpit (ACP permission cards and Stop in the bot's chat). */
  cockpit?: import('../../../hooks/useCockpit').CockpitApi;
  /** The Labs switch `potato_groups_enabled` (with Potato Bot on). Off: no Groups block and no New group sheet. */
  groupsOn?: boolean;
  /** The Labs switch `potato_lend_app_enabled` on Windows. Off: no "Apps from your PC" card on the Computer tab. */
  lendOn?: boolean;
  /** The groups calls. Absent: the app's own. */
  roomsTransport?: RoomsTransport;
  /** Recently deleted, for the Undo after a group is deleted. Tests pass a fake; the app passes nothing. */
  trashTransport?: TrashTransport;
  /** The Search chats page's call to the app. Absent: the app's own. */
  searchTransport?: SearchTransport;
  /** More buttons for the bottom row of the bot list (the shell's Spaces button). */
  listExtra?: ReactNode;
  /** Drawn but hidden (Settings or Spaces is open over it): replies that arrive are not marked read. */
  hidden?: boolean;
}

let rememberedTabs: Record<string, PanelTab> = {};

function PotatoPageInner(props: PotatoPageProps) {
  const templatesOn = useLabsFlag('potato_templates_enabled');
  const duet = useLabsFlag('potato_duet_enabled'); // the "New look": scopes everything under .ck-potato-duet
  const { state, version, transport, companionTransport, companions, openBotId, onOpenBot, onChanged, onCompanionsChanged, onNotify, onOpenSettings, onOpenCompanion, onOpenPane, paneExists, screenTransport, sandboxTransport, filesTransport = tauriFilesTransport, botSettings, routines, claudePlanApi, secrets, panes, onOpenNewAgent, cockpit, groupsOn = false, lendOn = false, roomsTransport = tauriRoomsTransport, trashTransport = tauriTrashTransport, searchTransport = tauriSearchTransport, listExtra, hidden = false } = props;
  const { locale } = useLocale();
  const [sheetOpen, setSheetOpen] = useState(false);
  // Bot groups: the group whose chat is open, and the New group sheet.
  const [openRoomId, setOpenRoomId] = useState<string | null>(null);
  const [groupSheetOpen, setGroupSheetOpen] = useState(false);
  const rooms = usePotatoRooms(roomsTransport, groupsOn);
  const openRoom = groupsOn && openRoomId ? (rooms.rooms.find((r) => r.id === openRoomId) ?? null) : null;
  // The open group was deleted somewhere else (or the switch went off): close it, and say so once.
  const closeRoom = useCallback(() => setOpenRoomId(null), []);
  const [roomStart, setRoomStart] = useState<{ roomId: string; action: 'rename' | 'delete' | 'erase' } | null>(null);
  const roomGone = useCallback(() => {
    setOpenRoomId(null);
    onNotify(ROOM_COPY.gone);
  }, [onNotify]);
  // A group made a moment ago is not in the list until it is read again, so "gone" counts only once it has been seen there.
  const seenRoom = useRef<string | null>(null);
  useEffect(() => {
    if (!openRoomId) {
      seenRoom.current = null;
      return;
    }
    if (!groupsOn) {
      setOpenRoomId(null);
      return;
    }
    if (rooms.rooms.some((r) => r.id === openRoomId)) seenRoom.current = openRoomId;
    else if (rooms.loaded && seenRoom.current === openRoomId) roomGone();
  }, [openRoomId, groupsOn, rooms.loaded, rooms.rooms, roomGone]);
  // "New helper" opens the starter picker (F-2); "Set up by hand" in it opens the sheet. The computer's wizard opens over it.
  const [pickerOpen, setPickerOpen] = useState(false);
  const [moveOpen, setMoveOpen] = useState(false);
  // Ctrl/Cmd+K: the jump palette (bots, groups and pages). The sidebar search box stays for typing a name.
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  // The Search chats page takes the thread's place while it is open. A result opens its thread and jumps to the message.
  const [searchOpen, setSearchOpen] = useState(false);
  const [roomJump, setRoomJump] = useState<{ id: string; n: number } | null>(null);
  // How many messages a private thread reads: more than usual when a search result is further back than that.
  const [readBack, setReadBack] = useState<{ botId: string; limit: number } | null>(null);
  const openSearch = useCallback(() => {
    setArtifactsOpen(false);
    setSearchOpen(true);
  }, []);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || !isSearchShortcut(e) || potatoPageHidden()) return;
      // Another dialog is open: leave it alone (the palette itself still closes with its own key).
      if (document.querySelector('[aria-modal="true"]:not(.ck-potato-palette)')) return;
      e.preventDefault();
      setPaletteOpen((open) => !open);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  const [wizardOpen, setWizardOpen] = useState(false);
  // The Artifacts page takes the thread's place while it is open; opening a bot gives the thread back.
  const [artifactsOpen, setArtifactsOpen] = useState(false);
  // A routine run's "Show reply": the message the thread scrolls to (`n` makes the same message jump again).
  const [jump, setJump] = useState<{ id: string; n: number } | null>(null);
  // A bot just made is not in the state until the read lands. Show nothing for that moment, not the first bot (which
  // would be marked read), and give up waiting after a few seconds in case the read fails.
  const [made, setMade] = useState<string | null>(null);
  useEffect(() => {
    if (!made) return;
    const timer = setTimeout(() => setMade(null), 4000);
    return () => clearTimeout(timer);
  }, [made]);
  const pending = made !== null && made === openBotId && !state.bots.some((b) => b.id === made);
  const open = pending ? null : pickOpenBot(state.bots, openBotId);
  const openMade = (botId: string) => {
    setMade(botId);
    onOpenBot(botId);
  };
  const layout = usePotatoLayout();
  // The tab each bot's panel was last on (not remembered between runs).
  // Kept outside the page: Settings unmounts it, and coming back should land on the same tab.
  const [tabs, setTabsState] = useState<Record<string, PanelTab>>(rememberedTabs);
  const tab: PanelTab = (open && tabs[open.id]) || DEFAULT_TAB;
  const setTab = useCallback((id: string, next: PanelTab) => setTabsState((was) => (rememberedTabs = { ...was, [id]: next })), []);
  const paletteItems = useMemo<PaletteItem[]>(
    () => [
      ...state.bots.filter((b) => !b.archived).map((b) => ({
        id: `bot:${b.id}`,
        label: b.name,
        hint: t('Helper'),
        run: () => {
          setArtifactsOpen(false);
          setSearchOpen(false);
          setOpenRoomId(null);
          onOpenBot(b.id);
        },
      })),
      ...(groupsOn
        ? rooms.rooms.map((r) => ({
            id: `room:${r.id}`,
            label: r.name,
            hint: t('Team'),
            run: () => {
              setArtifactsOpen(false);
              setSearchOpen(false);
              setOpenRoomId(r.id);
            },
          }))
        : []),
      ...(open && !openRoom ? [{ id: 'page:computer', label: t('Open its computer'), hint: t('Page'), run: () => { setArtifactsOpen(false); setSearchOpen(false); setTab(open.id, 'computer'); layout.setPanelOpen(true); } }] : []),
      { id: 'page:search', label: SEARCH_COPY.title, hint: t('Page'), run: () => openSearch() },
      { id: 'page:settings', label: t('Settings'), hint: t('Page'), keys: 'Ctrl+,', run: () => onOpenSettings() },
      { id: 'page:new-bot', label: t('New helper'), hint: t('Page'), keys: 'Ctrl+N', run: () => setPickerOpen(true) },
      { id: 'page:shortcuts', label: t('Keyboard shortcuts'), hint: t('Page'), keys: 'Ctrl+/', run: () => setShortcutsOpen(true) },
      ...(groupsOn ? [{ id: 'page:new-group', label: t('New team'), hint: t('Page'), run: () => setGroupSheetOpen(true) }] : []),
    ],
    [state.bots, rooms.rooms, groupsOn, onOpenBot, onOpenSettings, locale, open, openRoom, setTab, layout],
  );
  const openPicker = useCallback(() => setPickerOpen(true), []);
  const openShortcuts = useCallback(() => setShortcutsOpen(true), []);
  usePotatoKeys({ toggleList: layout.toggleList, togglePanel: layout.togglePanel, newBot: openPicker, help: openShortcuts });
  const { messages, loaded } = usePotatoThread(transport, open?.id ?? null, version, hidden ? 0 : open?.unread ?? 0, readBack && readBack.botId === open?.id ? readBack.limit : undefined);
  // What a new helper thinks with; null while nothing usable is chosen.
  const thinks = state.settings.brain === 'deepseek' && !state.key.set ? null : brainLabel(state.settings.brain);
  const finish = useFinishSetup(messages.some((m) => m.from.kind === 'bot'), state.settings, transport);
  const [choosing, setChoosing] = useState(false);
  const [words, setWords] = useState<BrainWords>({});
  useEffect(() => {
    if (!pickerOpen) return;
    let live = true;
    void brainWords(transport, claudePlanApi ?? tauriClaudePlanApi).then((w) => live && setWords(w));
    return () => {
      live = false;
    };
  }, [pickerOpen, transport, claudePlanApi]);
  // After Create the keyboard goes to the message box of the new helper, once its thread is on screen.
  const toFocus = useRef<string | null>(null);
  useEffect(() => {
    if (!open || toFocus.current !== open.id) return;
    const box = document.querySelector<HTMLTextAreaElement>('.ck-potato-thread textarea');
    if (!box) return;
    toFocus.current = null;
    box.focus();
  });
  const openHit = (hit: SearchHit) => {
    setSearchOpen(false);
    setArtifactsOpen(false);
    if (hit.kind === 'bot') {
      setOpenRoomId(null);
      setReadBack({ botId: hit.ownerId, limit: loadFor(hit) });
      setJump((was) => ({ id: hit.messageId, n: (was?.n ?? 0) + 1 }));
      onOpenBot(hit.ownerId);
      return;
    }
    setOpenRoomId(hit.ownerId);
    setRoomJump((was) => ({ id: hit.messageId, n: (was?.n ?? 0) + 1 }));
    if (!groupCanShow(hit)) onNotify(SEARCH_COPY.tooOld);
  };

  const byId = useMemo(() => new Map((companions ?? []).map((c) => [c.id, c])), [companions]);
  const avatars = useMemo(() => new Map<string, AvatarId>([...byId].map(([id, c]) => [id, c.avatar])), [byId]);
  const candidates = useMemo(() => (companions ?? []).filter((c) => !state.bots.some((b) => b.id === c.id)), [companions, state.bots]);

  const makeBot = async (companionId: string) => {
    try {
      await transport.addBot(companionId);
      onChanged();
      openMade(companionId);
    } catch (error) {
      onNotify(plainError(error, t('Could not make a helper.')));
    }
  };

  // A candidate that is not wanted: remove it for good, so it stops counting toward the three.
  const deleteCompanion = async (companionId: string) => {
    try {
      await companionTransport.delete(companionId);
      onCompanionsChanged();
      onNotify(t('Helper deleted.'));
    } catch (error) {
      onNotify(plainError(error, t('Could not delete the helper.')));
    }
  };

  // A bot's own brain decides (the engine reports `agents` for it, default or not), not the Settings brain alone.
  const through = !!open && open.brainState === 'agents';
  const panelOpen = layout.panelOpen && !!open && !openRoom;
  // New helpers start no coding agent. Picking "Open in a terminal" (either model menu) asks for its terminal: the start is
  // turned on and it wakes. Otherwise a helper whose start is off stays off, with the stopped card's Start button.
  const own = open ? byId.get(open.id) : undefined;
  // It starts a program on this PC, so it is said first; Cancel puts the old choice back.
  const [agentAsk, setAgentAsk] = useState<{ id: string; program: string; agentType: string; before: BrainKind | null; fromThread?: boolean } | null>(null);
  const [starting, setStarting] = useState<string | null>(null);
  // A bot already on a chat that moves to its terminal changes only the choice.
  const [choiceChanges, setChoiceChanges] = useState(0);
  useEffect(() => {
    const changed = () => setChoiceChanges((n) => n + 1);
    window.addEventListener(AGENT_CHOICE_EVENT, changed);
    return () => window.removeEventListener(AGENT_CHOICE_EVENT, changed);
  }, []);
  useEffect(() => {
    if (!through || !own || !takeAgentStart(own.id)) return;
    if (own.autoStart || readAgentChoice(own.id) !== 'tui') return agentAskAnswered(own.id);
    setAgentAsk({ id: own.id, program: own.agentLabel, agentType: own.agentType, before: beforeAgentStart(own.id) });
  }, [through, own, choiceChanges]);
  const botIds = state?.bots.map((b) => b.id).join(' ') ?? '';
  useEffect(() => {
    for (const id of botIds.split(' ').filter(Boolean)) {
      const left = takeUnanswered(id);
      if (!left) continue;
      (botSettings ?? tauriBotSettingsTransport)
        .setBrain(id, left.brain)
        .then(() => window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: id })))
        .catch((error) => onNotify(plainError(error, t('Could not change the model.'))))
        .finally(onChanged);
    }
  }, [botIds]); // eslint-disable-line react-hooks/exhaustive-deps
  /** The thread's Start and Try again. Only a retry of a start already accepted goes without the question. */
  const pressedStart = (c: CompanionView) => {
    if (c.state === 'stopped' && (c.autoStart || startAccepted(c.id))) startAgent(c.id);
    else setAgentAsk({ id: c.id, program: c.agentLabel, agentType: c.agentType, before: null, fromThread: true });
  };
  const startAgent = (id: string) => {
    agentAskAnswered(id);
    setAgentAsk(null);
    setStarting(id);
    companionTransport
      .wake(id)
      .then(() => {
        stopOldAgents(id, 'tui');
        onCompanionsChanged?.();
      })
      .catch((error) => onNotify(plainError(error, t('Could not start its agent.'))))
      .finally(() => setStarting(null));
  };
  const cancelAgent = ({ id, before }: { id: string; before: BrainKind | null }) => {
    setAgentAsk(null);
    restoreAgentChoice(id);
    (botSettings ?? tauriBotSettingsTransport)
      .setBrain(id, before)
      .then(() => window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: id })))
      .catch((error) => onNotify(plainError(error, t('Could not change the model.'))))
      .finally(onChanged);
  };

  /** Opens the bot with its Settings tab, where its model is. */
  const changeModelOf = (id: string) => {
    setTab(id, 'advanced');
    onOpenBot(id);
    layout.setPanelOpen(true);
  };

  // The row menu's commands: each one runs, then the state is read again at once.
  const [erasing, setErasing] = useState<PotatoBotView | null>(null);
  const botCommand = (failed: string, run: (botId: string) => Promise<void>) => (botId: string) => {
    run(botId)
      .catch((error) => onNotify(plainError(error, failed)))
      .finally(onChanged);
  };
  const botActions = {
    pause: botCommand(t('Could not pause the helper.'), (id) => transport.stopBot(id)),
    resume: botCommand(t('Could not start the helper.'), (id) => transport.startBot(id)),
    markRead: botCommand(t('Could not mark the helper read.'), (id) => transport.markRead(id)),
    // The open chat leaves with its row: move to the newest one still in the list, not a thread with no row lit.
    archive: botCommand(t('Could not archive the chat.'), async (id) => {
      await transport.setArchived(id, true);
      const next = id === open?.id ? pickOpenBot(state.bots.filter((b) => b.id !== id), null) : null;
      if (next && !next.archived) onOpenBot(next.id);
    }),
    restore: botCommand(t('Could not restore the chat.'), (id) => transport.setArchived(id, false)),
    // Asks first (the sheet below); nothing happens until Delete.
    ...(transport.eraseBot ? { delete: (id: string) => setErasing(state.bots.find((b) => b.id === id) ?? null) } : {}),
  };
  const erase = async () => {
    const gone = erasing;
    if (!gone || !transport.eraseBot) return;
    await transport.eraseBot(gone.id);
    setErasing(null);
    if (gone.id === open?.id) {
      const next = pickOpenBot(state.bots.filter((b) => b.id !== gone.id && !b.archived), null);
      if (next) onOpenBot(next.id);
    }
    onChanged();
    rooms.refresh();
    onNotify(LIST_COPY.deleted(gone.name));
  };

  const list = (
    <BotList
      bots={state.bots}
      avatars={avatars}
      headExtra={
        <>
          {state.bots.length > 0 && (
            <FinishSetup info={finish} onChange={() => setChoosing(true)} thinks={thinks} helper={state.bots[0].name} sandbox={sandboxTransport} onSetUpComputer={() => setWizardOpen(true)} mini={layout.listMini} />
          )}
          <ComputerModeToggle />
        </>
      }
      openId={openRoom ? null : (open?.id ?? null)}
      onOpen={(botId) => {
        setArtifactsOpen(false);
        setSearchOpen(false);
        setOpenRoomId(null);
        onOpenBot(botId);
      }}
      groupsOn={groupsOn}
      rooms={rooms.rooms}
      openRoomId={openRoom?.id ?? null}
      onOpenRoom={(roomId) => {
        setArtifactsOpen(false);
        setSearchOpen(false);
        setOpenRoomId(roomId);
      }}
      roomErase={!!roomsTransport.removeForever}
      onRoomAction={(roomId, action) => {
        setArtifactsOpen(false);
        setSearchOpen(false);
        setOpenRoomId(roomId);
        // The group opens, and its own thread starts the rename or the confirm (the same ones its own menu uses).
        if (action !== 'open') setRoomStart({ roomId, action });
      }}
      onNewGroup={() => setGroupSheetOpen(true)}
      onNew={() => setPickerOpen(true)}
      candidates={candidates}
      onUseCompanion={(id) => void makeBot(id)}
      onDeleteCompanion={(id) => void deleteCompanion(id)}
      mini={layout.listMini}
      onToggleMini={layout.toggleList}
      actions={botActions}
      onArtifacts={() => {
        setSearchOpen(false);
        setArtifactsOpen((was) => !was);
      }}
      artifactsOpen={artifactsOpen}
      favourites={3}
      onSettings={onOpenSettings}
      footExtra={listExtra}
    />
  );
  const chat = open ? (
    <ThreadView
      key={open.id}
      bot={open}
      messages={messages}
      loaded={loaded}
      settings={state.settings}
      avatar={avatars.get(open.id) ?? 'mochi'}
      agentLabel={byId.get(open.id)?.agentLabel ?? t('its agent')}
      transport={transport}
      onOpenSettings={onOpenSettings}
      onNotify={onNotify}
      onChanged={onChanged}
      companionPaneId={byId.get(open.id)?.paneId ?? null}
      agentStarting={starting === open.id}
      companion={byId.get(open.id) ?? null}
      onStartAgent={own && (() => pressedStart(own))}
      panes={panes}
      cockpit={cockpit}
      onOpenCompanion={onOpenCompanion}
      onOpenPane={onOpenPane}
      paneExists={paneExists}
      jumpTo={jump}
      screen={screenTransport}
      onNewBot={() => setPickerOpen(true)}
      botSettingsTransport={botSettings}
      claudePlanApi={claudePlanApi}
      secrets={secrets}
      panel={{
        open: panelOpen,
        computerShown: panelOpen && tab === 'computer',
        onToggle: layout.togglePanel,
        onMenu: layout.toggleList,
        menuOpen: !layout.listMini,
        onOpenComputer: () => {
          setTab(open.id, 'computer');
          layout.setPanelOpen(true);
        },
        onOpenSettings: () => {
          setTab(open.id, 'advanced');
          layout.setPanelOpen(true);
        },
      }}
    />
  ) : pending ? (
    <div className="ck-potato-blank" aria-hidden="true" />
  ) : state.bots.length === 0 ? (
    <Welcome
      transport={transport}
      keyState={state.key}
      onNewBot={() => setPickerOpen(true)}
      onChanged={onChanged}
      claudeApi={claudePlanApi}
      secrets={secrets}
    />
  ) : (
    <div className="ck-potato-blank" aria-hidden="true" />
  );
  // A group's chat takes the thread's place. Its panel shows who is in it.
  const groupPanel = openRoom ? (
    <Suspense fallback={LAZY_FALLBACK}>
      <RoomThread
        key={openRoom.id}
        room={openRoom}
        start={roomStart?.roomId === openRoom.id ? roomStart.action : null}
        onStarted={() => setRoomStart(null)}
        transport={roomsTransport}
        potato={transport}
        bots={state.bots}
        onChangeModel={(id) => {
          closeRoom();
          changeModelOf(id);
        }}
        avatars={avatars}
        jumpTo={roomJump}
        hidden={hidden}
        panel={{ open: layout.panelOpen, onToggle: layout.togglePanel }}
        onDeleted={() => {
          const { id, name } = openRoom;
          closeRoom();
          rooms.refresh();
          // Like a bot: the group waits in Recently deleted for 7 days, and Undo brings back its lines and members.
          onNotify(t('{name} is in Recently deleted for 7 days.', { name }), {
            label: t('Undo'),
            run: () =>
              restoreLastRoom(trashTransport, id).then(
                () => rooms.refresh(),
                (e: unknown) => onNotify(plainError(e, t('Could not bring the group back.'))),
              ),
          });
        }}
        onErased={() => {
          const { name } = openRoom;
          closeRoom();
          rooms.refresh();
          onNotify(LIST_COPY.deleted(name));
        }}
        onGone={roomGone}
        onNotify={onNotify}
        onChanged={onChanged}
        onRead={rooms.refresh}
      />
    </Suspense>
  ) : null;
  const thread = searchOpen ? (
    <Suspense fallback={LAZY_FALLBACK}>
      <SearchChatsPage transport={searchTransport} onOpenHit={openHit} onClose={() => setSearchOpen(false)} />
    </Suspense>
  ) : artifactsOpen ? (
    <Suspense fallback={LAZY_FALLBACK}>
      <ArtifactsPage bots={state.bots.map((b) => ({ id: b.id, name: b.name }))} transport={transport.artifacts} onClose={() => setArtifactsOpen(false)} onNotify={onNotify} />
    </Suspense>
  ) : (
    (groupPanel ?? chat)
  );
  const panel = openRoom ? (
    layout.panelOpen ? (
      <Suspense fallback={LAZY_FALLBACK}>
        <RoomPanel
          key={openRoom.id}
          room={openRoom}
          avatars={avatars}
          onClose={() => layout.setPanelOpen(false)}
          onOpenBot={(botId) => {
            setOpenRoomId(null);
            onOpenBot(botId);
          }}
        />
      </Suspense>
    ) : null
  ) : panelOpen && open ? (
    <Suspense fallback={LAZY_FALLBACK}>
      <BotPanel
        key={open.id}
        bot={open}
        avatar={avatars.get(open.id) ?? 'mochi'}
        tab={tab}
        onTab={(next) => setTab(open.id, next)}
        onClose={() => layout.setPanelOpen(false)}
        screen={screenTransport}
        sandbox={sandboxTransport}
        files={screenTransport ? filesTransport : undefined}
        lendOn={lendOn}
        onOpenSettings={onOpenSettings}
        through={through}
        onNotify={onNotify}
        defaultBrain={state.settings.brain}
        botSettings={botSettings}
        settings={state.settings}
        transport={transport}
        onChanged={onChanged}
        companion={byId.get(open.id) ?? null}
        companionTransport={companionTransport}
        onOpenPane={onOpenPane}
        routines={routines}
        onOpenMessage={(id) => setJump((was) => ({ id, n: (was?.n ?? 0) + 1 }))}
      />
    </Suspense>
  ) : null;

  return (
    <>
      <DuetContext.Provider value={duet}>
        <PotatoLayout layout={layout} list={list} thread={<>{/* handoff: */}<HandoffCards bots={state.bots} />{thread}</>} panel={panel} duet={duet} />
      </DuetContext.Provider>
      {pickerOpen && (
        <StarterPicker
          transports={{ companions: companionTransport, potato: transport, settings: botSettings ?? tauriBotSettingsTransport, routines: routines ?? tauriRoutinesTransport, life: { create: lifeCreate }, watch: { save: watchSave } }}
          onMade={(botId, note) => {
            setPickerOpen(false);
            if (state.bots.length === 0) finish.start();
            toFocus.current = botId;
            onCompanionsChanged();
            onChanged();
            openMade(botId);
            if (note) onNotify(note);
          }}
          first={state.bots.length === 0}
          taken={[...state.bots.map((b) => b.name), ...(companions ?? []).map((c) => c.name)]}
          thinks={thinks}
          checked={words[state.settings.brain] === t('Ready')}
          onSetUpComputer={sandboxTransport ? () => setWizardOpen(true) : undefined}
          sandbox={sandboxTransport}
          onSetUpByHand={() => {
            setPickerOpen(false);
            setSheetOpen(true);
          }}
          onMove={() => {
            setPickerOpen(false);
            setMoveOpen(true);
          }}
          onClose={() => setPickerOpen(false)}
          paused={wizardOpen}
          templates={templatesOn ? tauriTemplatesTransport : undefined}
          thinkerBotId={state.bots[0]?.id}
        />
      )}
      {moveOpen && (
        <MoveBotsSheet
          companions={companionTransport}
          potato={transport}
          botCount={state.bots.length}
          onMade={(botId) => {
            setMoveOpen(false);
            onCompanionsChanged();
            onChanged();
            openMade(botId);
          }}
          onNotify={onNotify}
          onClose={() => setMoveOpen(false)}
        />
      )}
      {agentAsk && <StartAgentSheet terminal program={agentAsk.program} agentId={agentAsk.agentType} onStart={() => { acceptStart(agentAsk.id); startAgent(agentAsk.id); }} onCancel={() => (agentAsk.fromThread ? setAgentAsk(null) : cancelAgent(agentAsk))} />}
      <AgentChatHost
        settings={botSettings ?? tauriBotSettingsTransport}
        folderOf={(id) => byId.get(id)?.folder ?? null}
        newAgent={cockpit?.newAgent}
        onOpenPane={onOpenPane}
        onChanged={onChanged}
        onNotify={onNotify}
      />
      {choosing && (
        <Sheet onClose={() => setChoosing(false)} role="dialog" labelledBy="ck-potato-choose-title" className="ck-potato-finish-sheet">
          <Welcome choiceOnly transport={transport} keyState={state.key} onNewBot={() => setChoosing(false)} onChanged={onChanged} claudeApi={claudePlanApi} secrets={secrets} />
        </Sheet>
      )}
      {wizardOpen && sandboxTransport && <SandboxWizardHost transport={sandboxTransport} onClose={() => setWizardOpen(false)} />}
      {groupsOn && groupSheetOpen && (
        <Suspense fallback={LAZY_FALLBACK}>
          <NewGroupSheet
            bots={state.bots.map((b) => ({ id: b.id, name: b.name, chatOnly: b.brainState === 'agents' || !!b.pcAgent }))}
            onChangeModel={(id) => {
              setGroupSheetOpen(false);
              changeModelOf(id);
            }}
            transport={roomsTransport}
            onCancel={() => setGroupSheetOpen(false)}
            onDone={(room) => {
              setGroupSheetOpen(false);
              rooms.refresh();
              setArtifactsOpen(false);
              setSearchOpen(false);
              setOpenRoomId(room.id);
            }}
          />
        </Suspense>
      )}
      {erasing && <DeleteForeverSheet name={erasing.name} body={FOREVER_COPY.bot} failed={t('Could not delete the helper.')} onCancel={() => setErasing(null)} onConfirm={erase} />}
      {shortcutsOpen && <ShortcutsSheet onClose={() => setShortcutsOpen(false)} />}
      {paletteOpen && <CommandPalette items={paletteItems} onClose={() => setPaletteOpen(false)} />}
      {sheetOpen && (
        <CompanionSetupSheet
          transport={companionTransport}
          onClose={() => setSheetOpen(false)}
          onCreated={(created) => {
            setSheetOpen(false);
            onCompanionsChanged();
            void makeBot(created.id);
          }}
        />
      )}
    </>
  );
}

// Hidden under Settings or Spaces: new props (every reply that streams in) are skipped; the page draws once when it is shown again.
export const PotatoPage = memo(PotatoPageInner, (was, next) => !!(was.hidden && next.hidden));
