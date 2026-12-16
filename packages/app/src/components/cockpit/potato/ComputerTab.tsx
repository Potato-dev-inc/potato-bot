// The Computer tab of the bot panel: the live preview of the bot's screen with Take control (ComputerPanel), the upkeep of
// the sandbox under it (ComputerMaintenance), or a short line that says why there is none: Sandbox is off in Labs, or the
// bot talks through the person's agents. While the sandbox is not set up there is a "Set up the computer" card that opens
// the wizard.
import { useState, type ReactNode } from 'react';
import type { AvatarId } from '../../../lib/companion';
import { PANEL_COPY } from '../../../lib/potato-panel';
import type { FilesTransport } from '../../../lib/potato-files';
import type { SandboxTransport } from '../../../lib/potato-sandbox';
import type { ScreenTransport } from '../../../lib/potatoScreen';
import { useSandbox } from '../../settings/sandbox/useSandbox';
import type { LendTransport } from '../../../lib/potatoLend';
import { ComputerFiles } from './ComputerFiles';
import { ComputerLentApps } from './ComputerLentApps';
import { ComputerMaintenance, SetUpCard, UnfinishedCard, useSandboxActions } from './ComputerMaintenance';
import { ComputerPanel } from './ComputerPanel';
import { SandboxWizardHost } from './SandboxWizardHost';

export interface ComputerTabProps {
  bot: { id: string; name: string };
  avatar?: AvatarId;
  screen?: ScreenTransport;
  /** The sandbox's commands. Absent: the tab has no upkeep section and shows the screen as it is. */
  sandbox?: SandboxTransport;
  /** The Files section's calls. Absent: the tab has no Files section. */
  files?: FilesTransport;
  through: boolean;
  onNotify: (text: string) => void;
  /** Opens Settings > Potato Bot (where the Sandbox rows are). */
  onOpenSettings?: () => void;
  /** This bot's Computer tool switch is off (Advanced > Tools): the tab shows one calm card and links there (no screen). */
  computerOff?: boolean;
  /** Opens the Advanced tab. */
  onOpenTools?: () => void;
  /** Labs `potato_lend_app_enabled` on a Windows PC (see useLendOn): shows "Apps from your PC". Off: no card. */
  lendOn?: boolean;
  /** The lend calls. Tests pass a fake; the app passes nothing. */
  lend?: LendTransport;
}

export function ComputerTab({ bot, avatar, screen, sandbox, files, through, onNotify, onOpenSettings, computerOff = false, onOpenTools, lendOn = false, lend }: ComputerTabProps) {
  // `through` only changes who drives the bot: the sandbox screen stays available to watch or take over.
  void through;
  const off = <p className="ck-sub ck-potato-panel-empty">{PANEL_COPY.noComputer(bot.name)}</p>;
  if (!screen) return off;
  // Off for this bot: one calm card (what the computer is for + the one way to turn it on), no screen, Retry or Take control.
  if (computerOff) {
    return (
      <div className="ck-sub ck-potato-computer-toolsoff" role="note">
        <strong>{PANEL_COPY.computerOff}</strong>
        <p>{PANEL_COPY.computerOffWhy(bot.name)}</p>
        {onOpenTools && (
          <button type="button" className="ck-potato-link" onClick={onOpenTools}>
            {PANEL_COPY.computerOffLink}
          </button>
        )}
      </div>
    );
  }
  const lendCard = lendOn ? <ComputerLentApps bot={bot} transport={lend} /> : null;
  const body = sandbox ? (
    <WithSandbox bot={bot} avatar={avatar} screen={screen} sandbox={sandbox} files={files} onNotify={onNotify} onOpenSettings={onOpenSettings} whenOff={off} lendCard={lendCard} />
  ) : (
    <>
      <ComputerPanel bot={bot} avatar={avatar} transport={screen} onNotify={onNotify} whenOff={off} />
      {lendCard}
      {files && <ComputerFiles bot={bot} transport={files} awake onNotify={onNotify} />}
    </>
  );
  return body;
}

function WithSandbox({
  bot,
  avatar,
  screen,
  sandbox,
  files,
  onNotify,
  onOpenSettings,
  whenOff,
  lendCard,
}: Pick<ComputerTabProps, 'bot' | 'avatar' | 'onNotify' | 'onOpenSettings' | 'files'> & { screen: ScreenTransport; sandbox: SandboxTransport; whenOff: ReactNode; lendCard: ReactNode }) {
  const { view, refresh } = useSandbox(sandbox);
  const [wizard, setWizard] = useState(false);
  const actions = useSandboxActions(sandbox, refresh, onNotify);
  const unfinished = view !== null && view.state === 'incomplete';
  const notSetUp = view !== null && (view.state === 'not_installed' || view.state === 'installing' || unfinished);
  return (
    <>
      <ComputerPanel
        bot={bot}
        avatar={avatar}
        transport={screen}
        onNotify={onNotify}
        whenOff={whenOff}
        sandboxState={view ? view.state : null}
        onWake={() => void actions.start()}
        waking={actions.busy === 'start'}
        notSetUp={
          notSetUp && view ? (
            unfinished ? (
              <UnfinishedCard transport={sandbox} view={view} refresh={refresh} onSetUp={() => setWizard(true)} onNotify={onNotify} />
            ) : (
              <SetUpCard botName={bot.name} view={view} onSetUp={() => setWizard(true)} />
            )
          ) : undefined
        }
        after={view && !notSetUp ? <ComputerMaintenance transport={sandbox} view={view} refresh={refresh} onOpenSettings={onOpenSettings} onNotify={onNotify} /> : null}
      />
      {lendCard}
      {files && view && !notSetUp && (
        <ComputerFiles bot={bot} transport={files} awake={view.state === 'running'} onWake={() => void actions.start()} onNotify={onNotify} />
      )}
      {wizard && (
        <SandboxWizardHost
          transport={sandbox}
          onClose={() => {
            setWizard(false);
            void refresh();
          }}
        />
      )}
    </>
  );
}
