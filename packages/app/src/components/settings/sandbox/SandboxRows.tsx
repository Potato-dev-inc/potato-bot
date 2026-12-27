// Settings > Potato Bot > Sandbox: the status, Set up, Start, Stop, Reset, Remove and the idle-stop minutes. The rows are shown only
// while Labs has the sandbox on (`labsFlag`); the Labs switch itself is a row of General > Labs (collected there by `labs`).
// Reset asks first; Remove needs the word "remove" typed; the Windows' Linux feature button opens a confirm dialog and nothing
// runs until its button is pressed.
import { useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import {
  LOOK_LABEL,
  OS_CHOICES,
  PANACEA_CHOICE,
  REMOVE_WORD,
  STATE_WORD,
  formatSize,
  osLabel,
  osRecipe,
  installFailure,
  plainSandboxError,
  tauriSandboxTransport,
  type FeatureAsk,
  type Look,
  type SandboxTransport,
  type SandboxView,
  type VercelTools,
} from '../../../lib/potato-sandbox';
import '../../../styles/potato-sandbox.css';
import { ConfirmSheet, NumberControl } from '../controls';
import type { RowDef, SettingsEnv } from '../model';
import { Btn, Note, SettingBlock, SettingRow } from '../settings-ui';
import { LabsSwitch } from '../LabsSwitch';
import { HandoffSection } from '../handoff/HandoffSection';
import { LimitsRow, MemoryReturnRow } from './LimitsRow';
import { InstallProgress, SandboxWizard } from './SandboxWizard';
import { useSandbox } from './useSandbox';

export const MIN_IDLE = 1;
export const MAX_IDLE = 240;

/** What the sandbox is, in the words under its name. */
export const SANDBOX_ABOUT = 'A small private Linux computer the bot can use, with its own browser and files. It cannot see your files, programs or accounts.';

/** The sheet that asks for the word "remove". The button stays off until it is typed. */
export function RemoveSheet({ busy, onConfirm, onCancel }: { busy?: boolean; onConfirm: () => void; onCancel: () => void }) {
  const [typed, setTyped] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => input.current?.focus(), []);
  const ok = typed.trim().toLowerCase() === REMOVE_WORD;
  return (
    <div
      className="st-scrim"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
      onKeyDown={(e) => {
        if (e.key === 'Escape') onCancel();
      }}
    >
      <div className="st-sheet" role="dialog" aria-modal="true" aria-labelledby="sbx-remove-title">
        <h2 id="sbx-remove-title">{t('Remove the sandbox?')}</h2>
        <p>{t('Everything in it is deleted: its files, its sign-ins and its reset point. If you added Panacea, that computer is removed too. You can set it up again later. To go on, type the word {word}.', { word: REMOVE_WORD })}</p>
        <input
          ref={input}
          className="st-field sbx-typed"
          aria-label={t('Type {word} to confirm', { word: REMOVE_WORD })}
          value={typed}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => setTyped(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && ok && !busy) onConfirm();
          }}
        />
        <div className="st-sheet-actions">
          <Btn onClick={onCancel}>Cancel</Btn>
          <Btn primary disabled={!ok || busy} onClick={onConfirm}>
            Remove sandbox
          </Btn>
        </div>
      </div>
    </div>
  );
}

/** Pick an OS to add to the sandbox. The ones already installed are left out. */
export function AddOsSheet({
  installed,
  busy,
  panacea,
  onAdd,
  onCancel,
}: {
  installed: string[];
  busy?: boolean;
  /** The Labs switch for Panacea is on: it is offered too. */
  panacea?: boolean;
  onAdd: (id: Look) => void;
  onCancel: () => void;
}) {
  const taken = new Set(installed.map(osRecipe).filter(Boolean));
  const choices = [...OS_CHOICES, ...(panacea ? [PANACEA_CHOICE] : [])].filter((o) => !taken.has(o.recipe));
  const [pick, setPick] = useState<Look | null>(choices[0]?.id ?? null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onCancel();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [onCancel]);
  return (
    <div
      className="st-scrim"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onCancel();
      }}
    >
      <div className="st-sheet" role="dialog" aria-modal="true" aria-labelledby="sbx-add-os-title">
        <h2 id="sbx-add-os-title">{t('Add another OS')}</h2>
        <p>{t('It is added beside the one you have. The sandbox stops while it installs, then comes back in the new OS. You can switch back at any time.')}</p>
        {choices.length === 0 ? (
          <p className="sbx-hint">{t('Every OS this version offers is already installed.')}</p>
        ) : (
          <div className="sbx-choices">
            {choices.map((o) => (
              <label key={o.id} className={`sbx-choice${pick === o.id ? ' is-on' : ''}`}>
                <input type="radio" name="sbx-add-os" checked={pick === o.id} onChange={() => setPick(o.id)} />
                <span className="sbx-choice-text">
                  <span className="sbx-choice-title">{LOOK_LABEL[o.id]}</span>
                  <small>{t(o.description)}</small>
                </span>
              </label>
            ))}
          </div>
        )}
        <div className="st-sheet-actions">
          <Btn onClick={onCancel}>Cancel</Btn>
          <Btn primary disabled={!pick || busy || choices.length === 0} onClick={() => pick && onAdd(pick)}>
            {busy ? t('Adding…') : t('Add and switch')}
          </Btn>
        </div>
      </div>
    </div>
  );
}

const osRank = (id: string) => {
  const at = OS_CHOICES.findIndex((o) => o.id === id);
  return at < 0 ? OS_CHOICES.length : at;
};

function statusLine(view: SandboxView): string {
  const state = STATE_WORD[view.state];
  if (!view.reason || view.state === 'installing' || view.state === 'incomplete' || view.restartPending) return state;
  return t('{state}. {reason}', { state, reason: view.reason }).replace(/\.\./g, '.');
}

function SandboxPanel({ transport, env }: { transport: SandboxTransport; env: SettingsEnv }) {
  const { view, failed, refresh } = useSandbox(transport);
  const [wizard, setWizard] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [addingOs, setAddingOs] = useState(false);
  // "Start over" is a remove (same typed word) that goes straight on to the wizard.
  const [startOver, setStartOver] = useState(false);
  const [ask, setAsk] = useState<FeatureAsk | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  const run = async (what: string, call: () => Promise<unknown>, done?: string) => {
    setBusy(what);
    setMessage(null);
    try {
      await call();
      if (done) setMessage({ ok: true, text: done });
    } catch (error) {
      setMessage({ ok: false, text: plainSandboxError(error, 'That did not work.') });
    } finally {
      setBusy(null);
      await refresh();
    }
  };

  const openAsk = async () => {
    setMessage(null);
    try {
      setAsk(await transport.linuxAsk());
    } catch (error) {
      setMessage({ ok: false, text: plainSandboxError(error, 'Could not ask Windows about its Linux feature.') });
    }
  };

  const confirmAsk = async () => {
    const current = ask;
    setAsk(null);
    if (!current) return;
    await run(
      'linux',
      async () => {
        const done = await transport.linuxEnable(current.token);
        // A restart is said by the status itself ("Restart your PC to finish, then come back."), never beside "is on".
        setMessage(done.restartNeeded ? null : { ok: true, text: t("Windows' Linux feature is on.") });
      },
    );
  };

  const reset = async () => {
    const yes = await env.confirm({
      title: t('Reset the sandbox?'),
      body: t('It goes back to how it was at the end of set up. Everything done in it since is lost, including sign-ins.'),
      confirmLabel: t('Reset'),
    });
    if (yes) await run('reset', () => transport.reset(), t('The sandbox is back to its reset point.'));
  };

  const addOs = async (desktop: Look) => {
    setBusy('add-os');
    setMessage(null);
    try {
      await transport.addOs(desktop);
      setAddingOs(false);
    } catch (error) {
      setMessage({ ok: false, text: plainSandboxError(error, 'Could not add that OS.') });
    } finally {
      setBusy(null);
      await refresh();
    }
  };

  const switchOs = async (desktop: string) => {
    if (desktop === view?.activeDesktop) return;
    await run('switch-os', () => transport.switchOs(desktop as Look), t('The sandbox now uses {os}.', { os: osLabel(desktop) }));
  };

  const removePanacea = async () => {
    const yes = await env.confirm({
      title: t('Remove Panacea?'),
      body: t('Only the Panacea computer is deleted, with its files and sign-ins. Your other computer stays as it is. You can add Panacea again from Add OS.'),
      confirmLabel: t('Remove Panacea'),
    });
    if (yes) await run('remove-panacea', () => transport.removeOs('panacea'), t('Panacea was removed.'));
  };

  const remove = async () => {
    setBusy('remove');
    setMessage(null);
    const again = startOver;
    try {
      await transport.remove(REMOVE_WORD);
      setRemoving(false);
      setStartOver(false);
      setMessage({ ok: true, text: t('The sandbox was removed.') });
      if (again) setWizard(true);
    } catch (error) {
      setMessage({ ok: false, text: plainSandboxError(error, 'Could not remove the sandbox.') });
    } finally {
      setBusy(null);
      await refresh();
    }
  };

  if (!view) {
    return (
      <SettingBlock label="Sandbox" description={SANDBOX_ABOUT}>
        {failed ? <Note role="alert">{failed}</Note> : <span className="st-value" aria-busy="true">{t('Loading…')}</span>}
      </SettingBlock>
    );
  }

  const installed = view.state === 'stopped' || view.state === 'running' || view.state === 'starting' || view.state === 'failed';
  const setting = view.state === 'installing';

  return (
    <SettingBlock label="Sandbox" description={SANDBOX_ABOUT}>
      <div className="sbx-status">
        <div className="sbx-status-line">
          <span className="sbx-state" data-state={view.state}>
            {statusLine(view)}
          </span>
          {installed && view.diskBytes !== null && <small>{t('Uses {size} on this computer', { size: formatSize(view.diskBytes) })}</small>}
          {installed && view.resetPointBytes !== null && <small>{t('Reset point: {size}', { size: formatSize(view.resetPointBytes) })}</small>}
        </div>

        {installed && view.desktops.length > 0 && (
          <div className="sbx-os" role="group" aria-label={t('Sandbox OS')}>
            <div className="sbx-os-head">
              <span className="sbx-os-label">{t('OS')}</span>
              <small>{view.desktops.length > 1 ? t('Pick the desktop the bot sees. Switching restarts the screen.') : t('Add another OS and switch between them at any time.')}</small>
            </div>
            <div className="sbx-os-chips">
              {[...view.desktops].sort((a, b) => osRank(a) - osRank(b)).map((id) => (
                <button
                  key={id}
                  type="button"
                  className={`sbx-os-chip${id === view.activeDesktop ? ' is-active' : ''}`}
                  aria-pressed={id === view.activeDesktop}
                  disabled={busy !== null || setting}
                  onClick={() => void switchOs(id)}
                >
                  {osLabel(id)}
                  {id === view.activeDesktop && <small>{t('Active')}</small>}
                </button>
              ))}
              <Btn disabled={busy !== null || setting} onClick={() => setAddingOs(true)}>
                Add OS…
              </Btn>
              {view.desktops.includes('panacea') && (
                <Btn disabled={busy !== null || setting} onClick={() => void removePanacea()}>
                  {t('Remove Panacea…')}
                </Btn>
              )}
            </div>
            {busy === 'switch-os' && (
              <small className="sbx-hint" role="status">
                {t('Switching the OS…')}
              </small>
            )}
          </div>
        )}

        {setting && (
          <>
            <InstallProgress install={view.install} />
            <div className="sbx-buttons">
              <Btn onClick={() => setWizard(true)}>Show</Btn>
              <Btn disabled={view.install.cancelling} onClick={() => void run('cancel', () => transport.cancelInstall())}>
                {view.install.cancelling ? t('Stopping…') : t('Stop set up')}
              </Btn>
            </div>
          </>
        )}

        {/* What really happened to the last set up: it stays until the wizard forgets it. */}
        {view.install.state === 'failed' && (
          <>
            <Note role="alert">{/LEFTOVER_DISK /.test(view.install.error?.message ?? '') ? t('Set up needs your OK before it can go on. Press Show.') : installFailure(view.install.error?.message, view.state === 'incomplete' && view.canContinue)}</Note>
            <div className="sbx-buttons">
              <Btn onClick={() => setWizard(true)}>Show</Btn>
            </div>
          </>
        )}

        {view.state === 'incomplete' && (
          <>
            {view.install.state !== 'failed' && (
              <Note>
                {view.install.state === 'cancelled'
                  ? t('Set up was stopped. What is already done is kept.')
                  : view.canContinue
                    ? t('Set up was cut off before it ended (the app was closed, or the computer slept). Continue where it stopped, or start over.')
                    : t('Set up was cut off before it ended (the app was closed, or the computer slept). Start over to set it up again.')}
              </Note>
            )}
            <div className="sbx-buttons">
              {view.canContinue && (
                <Btn primary disabled={busy !== null} onClick={() => void run('continue', () => transport.continueInstall())}>
                  {busy === 'continue' ? t('Continuing…') : t('Continue setup')}
                </Btn>
              )}
              <Btn
                primary={!view.canContinue}
                disabled={busy !== null}
                onClick={() => {
                  setStartOver(true);
                  setRemoving(true);
                }}
              >
                Start over…
              </Btn>
            </div>
          </>
        )}

        {view.state === 'not_installed' && (
          <div className="sbx-buttons">
            {view.restartPending && <Note role="status">{t(view.reason || 'Restart your PC to finish, then come back.')}</Note>}
            {!view.linuxFeature && !view.restartPending && (
              <>
                <Note>Needs Windows' Linux feature (admin + restart).</Note>
                <Btn disabled={busy !== null} onClick={() => void openAsk()}>
                  Turn on Windows' Linux feature…
                </Btn>
              </>
            )}
            <Btn primary disabled={!view.linuxFeature} onClick={() => setWizard(true)}>
              Set up…
            </Btn>
          </div>
        )}

        {installed && (
          <div className="sbx-buttons">
            {view.state === 'running' ? (
              <Btn disabled={busy !== null} onClick={() => void run('stop', () => transport.stop())}>
                {busy === 'stop' ? t('Stopping…') : t('Stop')}
              </Btn>
            ) : (
              <Btn primary disabled={busy !== null || view.state === 'starting'} onClick={() => void run('start', () => transport.start())}>
                {busy === 'start' || view.state === 'starting' ? t('Starting…') : view.state === 'failed' ? t('Start again') : t('Start')}
              </Btn>
            )}
            <Btn disabled={busy !== null || !view.hasResetPoint} title={view.hasResetPoint ? undefined : t('No reset point was saved at set up.')} onClick={() => void reset()}>
              {busy === 'reset' ? t('Resetting…') : t('Reset…')}
            </Btn>
            <Btn disabled={busy !== null} onClick={() => setRemoving(true)}>
              Remove…
            </Btn>
          </div>
        )}

        {message && <Note role={message.ok ? 'status' : 'alert'}>{message.text}</Note>}
      </div>

      {wizard && (
        <SandboxWizard
          transport={transport}
          panacea={env.settings.potato_panacea_enabled ?? false}
          onClose={() => {
            setWizard(false);
            void refresh();
          }}
        />
      )}
      {removing && (
        <RemoveSheet
          busy={busy === 'remove'}
          onConfirm={() => void remove()}
          onCancel={() => {
            setRemoving(false);
            setStartOver(false);
          }}
        />
      )}
      {addingOs && (
        <AddOsSheet
          installed={view.desktops}
          panacea={env.settings.potato_panacea_enabled ?? false}
          busy={busy === 'add-os'}
          onAdd={(id) => void addOs(id)}
          onCancel={() => setAddingOs(false)}
        />
      )}
      {ask && <ConfirmSheet title={t(ask.title)} body={t(ask.body)} confirmLabel={t('Turn on')} onConfirm={() => void confirmAsk()} onCancel={() => setAsk(null)} />}
    </SettingBlock>
  );
}

function IdleRow({ transport, env }: { transport: SandboxTransport; env: SettingsEnv }) {
  const { view } = useSandbox(transport, { poll: false });
  const [minutes, setMinutes] = useState<number | null>(null);
  const shown = minutes ?? view?.idleMinutes ?? 15;
  return (
    <SettingRow label="Stop when idle" description="The sandbox stops by itself after this many minutes of not being used. It starts again when a bot needs it.">
      <NumberControl
        aria-label={t('Stop the sandbox after minutes idle')}
        value={shown}
        min={MIN_IDLE}
        max={MAX_IDLE}
        suffix={t('minutes')}
        disabled={!view}
        onCommit={async (next) => {
          env.setError(null);
          try {
            setMinutes(await transport.setIdle(next));
            env.markSaved();
          } catch (error) {
            env.setError(plainSandboxError(error, 'Could not save that.'));
          }
        }}
      />
    </SettingRow>
  );
}

const KEYWORDS = 'sandbox linux wsl vm virtual computer desktop ubuntu mint cinnamon zorin chrome coding daily os switch';

/** Vercel's CLI and MCP bridge, installed inside the sandbox where the bot's terminal can reach them. */
function VercelRow({ transport, env }: { transport: SandboxTransport; env: SettingsEnv }) {
  const { view } = useSandbox(transport, { poll: false });
  const [tools, setTools] = useState<VercelTools | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const running = view?.state === 'running';
  useEffect(() => {
    // Only look while the sandbox is up: a check must never start it by itself.
    if (!running) return;
    let alive = true;
    transport
      .vercelStatus()
      .then((next) => {
        if (alive) setTools(next);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, [transport, running]);
  const install = async () => {
    env.setError(null);
    setBusy(true);
    try {
      setTools(await transport.vercelInstall());
      setMessage(t('Installed in the sandbox. The bot can run vercel from its terminal.'));
      env.markSaved();
    } catch (error) {
      env.setError(plainSandboxError(error, 'Could not install the Vercel tools.'));
    } finally {
      setBusy(false);
    }
  };
  return (
    <SettingRow
      label="Vercel tools"
      description="Installs the Vercel CLI and the mcp-remote bridge inside the sandbox, in the bot's own folder. The bot can then use them from run_terminal. Needs Node.js in the sandbox (the Coding set up includes it)."
    >
      {tools?.installed ? (
        <Note>{message ?? 'Installed. The bot can run vercel from its terminal.'}</Note>
      ) : (
        <>
          <Btn onClick={() => void install()} disabled={busy}>
            {busy ? t('Installing…') : t('Install in sandbox')}
          </Btn>
          {!running && <Note>Start the sandbox to check whether the tools are already installed.</Note>}
          {message && <Note>{message}</Note>}
        </>
      )}
    </SettingRow>
  );
}

export function makeSandboxRows(transport: SandboxTransport = tauriSandboxTransport): RowDef[] {
  return [
    {
      id: 'potato-sandbox-labs',
      label: 'Sandbox',
      hint: "A small private Linux computer a Potato Bot can use. Turn it on to see its settings under Potato Bot. Needs Potato Bot on too.",
      keywords: `${KEYWORDS} labs early`,
      group: 'Labs',
      labs: { name: 'Sandbox', about: "A small private Linux computer the bot can use, away from your files." },
      render: (env) => (
        <LabsSwitch
          label="Sandbox"
          description="Set up a private Linux computer inside Windows for Potato Bot. It cannot see your files. Its settings appear under Potato Bot when this is on. It does nothing until you set it up."
          checked={env.settings.potato_sandbox_enabled ?? false}
          onChange={(value) => void env.patch({ potato_sandbox_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-lend-labs',
      label: 'Lend an App',
      hint: 'Lend an open Windows app, like LINE, to your bot. Windows only.',
      keywords: `${KEYWORDS} lend app apps windows share open line labs early`,
      group: 'Labs',
      labs: { name: 'Lend an App', about: 'Lend an open Windows app, like LINE, to your bot. Windows only.' },
      render: (env) => (
        <LabsSwitch
          label="Lend an App"
          description="Lend an open Windows app, like LINE, to your bot. It shows up on the bot's computer and the bot can use it while you watch. Windows only."
          checked={env.settings.potato_lend_app_enabled ?? false}
          onChange={(value) => void env.patch({ potato_lend_app_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-panacea-labs',
      label: 'Panacea computer',
      hint: t('Add a second bot computer, Panacea, to the OS list. The bot and you can both use it.'),
      keywords: `${KEYWORDS} panacea second computer arch labwc shell labs early`,
      group: 'Labs',
      labs: { name: 'Panacea computer', about: t('A second bot computer with a different look. The bot and you can both use it.') },
      render: (env) => (
        <LabsSwitch
          label="Panacea computer"
          description={t('Adds Panacea to Add OS in the sandbox settings. It is a separate computer that stops the Ubuntu one while it runs. The bot and you can both use it.')}
          checked={env.settings.potato_panacea_enabled ?? false}
          onChange={(value) => void env.patch({ potato_panacea_enabled: value })}
        />
      ),
    },
    // life-base: three Labs rows. Each feature session only changes its own row's text, never the keys.
    {
      id: 'potato-life-labs',
      label: t('Notes'),
      hint: t('Notebooks for the big parts of your life, like school or work, kept by your bot. Needs Potato Bot on too.'),
      keywords: `${KEYWORDS} life notebook notebooks school work todo dates people labs early`,
      group: 'Labs',
      labs: { name: t('Notes'), about: t('One notebook for each big part of your life. Needs Potato Bot.') },
      render: (env) => (
        <LabsSwitch
          label={t('Notes')}
          description={t('On: your bot can keep a notebook for school, work and more, and you can read and edit it. Off: nothing of this is shown or runs. Needs Potato Bot on too.')}
          checked={env.settings.potato_life_enabled ?? false}
          onChange={(value) => void env.patch({ potato_life_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-watch-labs',
      label: t('Watches'),
      hint: t('Wake a bot when an app on your phone sends you a notification. Needs Potato Bot on too.'),
      keywords: `${KEYWORDS} phone wake notification notifications watch android labs early`,
      group: 'Labs',
      labs: { name: t('Watches'), about: t('Wake a bot when a phone app notifies you. Needs Potato Bot.') },
      render: (env) => (
        <LabsSwitch
          label={t('Watches')}
          description={t('On: you can pick phone apps whose notifications wake a bot. Off: no wake-ups, and nothing is read from your phone. Needs Potato Bot on too.')}
          checked={env.settings.potato_watch_enabled ?? false}
          onChange={(value) => void env.patch({ potato_watch_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-handoff-labs',
      label: t('Job handoff'),
      hint: t("Let another company's AI hand a job to your bot. You accept each job first. Needs Potato Bot on too."),
      keywords: `${KEYWORDS} handoff hand off job jobs mcp other ai labs early`,
      group: 'Labs',
      labs: { name: t('Job handoff'), about: t("Another company's AI can hand a job to your bot. Needs Potato Bot.") },
      render: (env) => (
        <LabsSwitch
          label={t('Job handoff')}
          description={t('On: another AI can offer your bot a job, and nothing starts until you accept it. Off: no connection can be made. Needs Potato Bot on too.')}
          checked={env.settings.potato_handoff_enabled ?? false}
          onChange={(value) => void env.patch({ potato_handoff_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-workflows-labs',
      label: t('Workflows'),
      hint: t('Flowcharts your bot follows, with gates before anything is sent. Needs Potato Bot on too.'),
      keywords: `${KEYWORDS} workflow workflows flowchart runner steps labs early`,
      group: 'Labs',
      labs: { name: t('Workflows'), about: t('Flowcharts your bot follows. Needs Potato Bot.') },
      render: (env) => (
        <LabsSwitch
          label={t('Workflows')}
          description={t('On: a bot can follow a workflow you switched on, and every send waits for your tap. Off: no workflow runs. Needs Potato Bot on too.')}
          checked={env.settings.potato_workflows_enabled ?? false}
          onChange={(value) => void env.patch({ potato_workflows_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-templates-labs',
      label: t('Templates'),
      hint: t('Share a helper as a file, or open one from someone else after a preview. Needs Workflows on too.'),
      keywords: `${KEYWORDS} template templates share import export qr link pack labs early`,
      group: 'Labs',
      labs: { name: t('Templates'), about: t('Share and import helpers. Needs Workflows.') },
      render: (env) => (
        <LabsSwitch
          label={t('Templates')}
          description={t('On: you can share a helper as a template file and open templates from others. Nothing from a template runs until you have seen every step and done a practice run. Needs Workflows on too.')}
          checked={env.settings.potato_templates_enabled ?? false}
          onChange={(value) => void env.patch({ potato_templates_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-template-locks-labs',
      label: t('Template keys'),
      hint: t('Lock a template you share, so each key works on one computer and you can turn a key off. Needs Templates on too.'),
      keywords: `${KEYWORDS} template templates lock locked key keys license seller labs early`,
      group: 'Labs',
      labs: { name: t('Template keys'), about: t('Lock templates with keys. Needs Templates.') },
      render: (env) => (
        <LabsSwitch
          label={t('Template keys')}
          description={t('On: you can lock a template you share, and open locked templates from others with a key. A lock stops casual sharing, it is not copy protection. Needs Templates on too.')}
          checked={env.settings.potato_template_locks_enabled ?? false}
          onChange={(value) => void env.patch({ potato_template_locks_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-handoff',
      label: t('Connect another AI'),
      hint: t('Let an AI app on this computer hand a job to one of your bots. You accept each job first.'),
      keywords: `${KEYWORDS} handoff hand off job jobs mcp other ai connect connection claude codex`,
      group: 'Job handoff',
      labsFlag: 'potato_handoff_enabled',
      render: () => <HandoffSection />,
    },
    {
      id: 'potato-sandbox',
      label: 'Sandbox',
      hint: 'Set up, start, stop, reset or remove the small Linux computer a bot can use.',
      keywords: `${KEYWORDS} set up install start stop reset remove wizard disk`,
      group: 'Sandbox',
      labsFlag: 'potato_sandbox_enabled',
      render: (env) => <SandboxPanel transport={transport} env={env} />,
    },
    {
      id: 'potato-sandbox-idle',
      label: 'Stop when idle',
      hint: 'How many minutes the sandbox may sit unused before it stops by itself.',
      keywords: `${KEYWORDS} idle minutes timeout`,
      group: 'Sandbox',
      labsFlag: 'potato_sandbox_enabled',
      render: (env) => <IdleRow transport={transport} env={env} />,
    },
    {
      id: 'potato-sandbox-limits',
      label: 'Computer limits',
      hint: "How much CPU and memory the bot's computer may use. Applies at once, no restart.",
      keywords: `${KEYWORDS} cpu memory ram limit slow fast lighter processor gigabytes`,
      group: 'Sandbox',
      labsFlag: 'potato_sandbox_enabled',
      render: (env) => <LimitsRow transport={transport} env={env} />,
    },
    {
      id: 'potato-sandbox-memory-return',
      label: 'Give unused memory back to Windows',
      hint: "Lets WSL hand memory the bot's computer no longer needs back to Windows. Needs a WSL restart to take effect.",
      keywords: `${KEYWORDS} memory ram vmmem vmmemwsl task manager wslconfig reclaim`,
      group: 'Sandbox',
      labsFlag: 'potato_sandbox_enabled',
      render: (env) => <MemoryReturnRow transport={transport} env={env} />,
    },
    {
      id: 'potato-sandbox-vercel',
      label: 'Vercel tools',
      hint: 'Install the Vercel CLI and MCP bridge in the sandbox for the bot.',
      keywords: `${KEYWORDS} vercel mcp cli deploy terminal tools`,
      group: 'Sandbox',
      labsFlag: 'potato_sandbox_enabled',
      render: (env) => <VercelRow transport={transport} env={env} />,
    },
  ];
}
