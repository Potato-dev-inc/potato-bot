// The right bot panel (spec: Rakazo's side panel): who the bot is, a close button, and four tabs. Computer holds the
// bot's sandbox screen; Routines lists its scheduled prompts. Every tab stays mounted while the
// panel is open, so the screen does not reload and a draft in Settings survives a tab switch.
import type { Notify } from '../../../lib/potato-trash';
import type { AvatarId } from '../../../lib/companion';
import type { CompanionTransport, CompanionView } from '../../../lib/companion';
import type { BrainKind, PotatoSettings, PotatoTransport } from '../../../lib/potato';
import { t as tr } from '../../../lib/i18n';
import { PANEL_COPY, PANEL_TABS, TAB_INTRO, type PanelTab } from '../../../lib/potato-panel';
import type { RoutinesTransport } from '../../../lib/potato-routines';
import type { FilesTransport } from '../../../lib/potato-files';
import type { SandboxTransport } from '../../../lib/potato-sandbox';
import type { BotSettingsTransport } from '../../../lib/potato-botsettings';
import type { ScreenTransport } from '../../../lib/potatoScreen';
import { BotAvatar } from './HelperAvatar';
import { SegTabs } from '../SegTabs';
import { AdvancedTab } from './AdvancedTab';
import { useBotComputerOff } from './useBotComputerOff';
import { ComputerTab } from './ComputerTab';
import { MemoryTab } from './MemoryTab';
import { RoutinesTab } from './RoutinesTab';
import { SkillsTab } from './SkillsTab';
import { LIFE_TAB, LifeTab, useLabsFlag, useLifeTabOn } from './LifeTab';
import { WatchesSection } from './WatchesSection'; // life-base: the Life tab slot (life-pc)
import type { SkillsTransport } from '../../../lib/potato-skills';
import { Glyph } from './ui/Glyph';
import '../../../styles/cockpit-potato-panel.css';

export interface BotPanelProps {
  bot: { id: string; name: string };
  avatar: AvatarId;
  tab: PanelTab;
  onTab: (tab: PanelTab) => void;
  onClose: () => void;
  screen?: ScreenTransport;
  /** The sandbox's commands (start, stop, set up). Absent: the Computer tab has no upkeep section. */
  sandbox?: SandboxTransport;
  /** The Computer tab's Files section. Absent: no Files section. */
  files?: FilesTransport;
  /** Opens Settings > Potato Bot (Sandbox). */
  onOpenSettings?: () => void;
  /** "Through my agents": the bot has no computer of its own. */
  through: boolean;
  onNotify: Notify;
  /** The Settings brain: what a bot without its own brain uses (the Settings tab's Model row). */
  defaultBrain?: BrainKind;
  /** After a rename or a delete: the page reads its state again. */
  onChanged?: () => void;
  /** Tests pass a fake; the app passes nothing. */
  botSettings?: BotSettingsTransport;
  /** The Read replies aloud switch: the page's settings and the transport that saves them. */
  settings?: PotatoSettings;
  transport?: PotatoTransport;
  /** The bot's companion: the TUI agent "Through my agents" runs on. */
  companion?: CompanionView | null;
  companionTransport?: CompanionTransport;
  /** Opens a running helper's pane from the Memory tab's Open work. */
  onOpenPane?: (paneId: string) => void;
  /** The Routines tab's calls. Tests pass a fake; the app passes nothing. */
  routines?: RoutinesTransport;
  /** A routine run's "Show reply": scrolls the thread to that message. */
  onOpenMessage?: (messageId: string) => void;
  /** The Skills tab's calls. Tests pass a fake; the app passes nothing. */
  skills?: SkillsTransport;
  /** Labs `potato_lend_app_enabled` on Windows: the Computer tab shows "Apps from your PC". */
  lendOn?: boolean;
}

export function BotPanel({ bot, avatar, tab, onTab, onClose, screen, sandbox, files, onOpenSettings, through, onNotify, defaultBrain, onChanged, botSettings, settings, transport, companion, companionTransport, onOpenPane, routines, onOpenMessage, skills, lendOn = false }: BotPanelProps) {
  const computerOff = useBotComputerOff(bot.id, tab === 'computer', botSettings);
  const watchOn = useLabsFlag('potato_watch_enabled'); // life-pc: "Wake me when" under Routines
  const lifeOn = useLifeTabOn(); // life-base: false until life-pc builds the tab AND the Labs switch is on
  return (
    <div className="ck-potato-botpanel">
      <header className="ck-potato-panel-head">
        <span className="ck-potato-panel-face">
          <BotAvatar id={bot.id} size={64} />
        </span>
        <h2 className="ck-potato-panel-title">{bot.name}</h2>
        <button type="button" className="ck-icon-btn" aria-label={PANEL_COPY.close} title={PANEL_COPY.close} onClick={onClose}>
          <Glyph name="close" />
        </button>
      </header>
      <div className="ck-potato-panel-tabs">
        <SegTabs options={[...PANEL_TABS, ...(lifeOn ? [LIFE_TAB] : [])].map((tab) => ({ ...tab, label: tr(tab.label) }))} value={tab} onChange={onTab} label={tr('Helper panel')} small idPrefix="ck-potato" />
      </div>
      <div className="ck-scroll ck-potato-panel-body">
        <div className="ck-potato-tabpanel" role="tabpanel" id="ck-potato-panel-computer" aria-label={tr('Its computer')} hidden={tab !== 'computer'}>
          <p className="ck-sub ck-potato-tab-intro">{TAB_INTRO.computer}</p>
          <ComputerTab bot={bot} avatar={avatar} screen={screen} sandbox={sandbox} files={files} through={through} onNotify={onNotify} onOpenSettings={onOpenSettings} computerOff={computerOff} onOpenTools={() => onTab('advanced')} lendOn={lendOn} />
        </div>
        <div className="ck-potato-tabpanel" role="tabpanel" id="ck-potato-panel-routines" aria-label={tr('Routines')} hidden={tab !== 'routines'}>
          <p className="ck-sub ck-potato-tab-intro">{TAB_INTRO.routines}</p>
          <RoutinesTab bot={bot} transport={routines} onOpenMessage={onOpenMessage} onChangeModel={() => onTab('advanced')} />
          {watchOn ? <WatchesSection bot={bot} /> : null}
        </div>
        <div className="ck-potato-tabpanel" role="tabpanel" id="ck-potato-panel-skills" aria-label={tr('Skills')} hidden={tab !== 'skills'}>
          <p className="ck-sub ck-potato-tab-intro">{TAB_INTRO.skills}</p>
          <SkillsTab bot={bot} transport={skills} onNotify={onNotify} />
        </div>
        <div className="ck-potato-tabpanel" role="tabpanel" id="ck-potato-panel-memory" aria-label={tr('Memory')} hidden={tab !== 'memory'}>
          <p className="ck-sub ck-potato-tab-intro">{TAB_INTRO.memory}</p>
          <MemoryTab botId={bot.id} onOpenPane={onOpenPane} active={tab === 'memory'} />
        </div>
        {lifeOn && (
          // life-pc: the Life tab's panel (the tab itself is hidden until LIFE_TAB_READY is true and the Labs switch is on).
          <div className="ck-potato-tabpanel" role="tabpanel" id="ck-potato-panel-life" aria-label={tr('Notes')} hidden={tab !== 'life'}>
            <LifeTab bot={bot} active={tab === 'life'} />
          </div>
        )}
        <div className="ck-potato-tabpanel" role="tabpanel" id="ck-potato-panel-advanced" aria-label={tr('Settings')} hidden={tab !== 'advanced'}>
          <p className="ck-sub ck-potato-tab-intro">{TAB_INTRO.advanced(bot.name)}</p>
          <AdvancedTab bot={bot} defaultBrain={defaultBrain} transport={botSettings} onChanged={onChanged} onNotify={onNotify} settings={settings} potatoTransport={transport} companion={companion} companionTransport={companionTransport} />
        </div>
      </div>
    </div>
  );
}
