// The Settings tab of the bot panel (per-bot settings, spec Rakazo 1.9), in four groups: About this bot (Name, Instructions, Model),
// What it may do (Tools, Sites, When to ask, Always allowed), Alerts and voice (Notifications, Read replies aloud), then the bot's own actions (Export chat, Delete). Every section is a labelled card. The tab stays mounted while the panel is open, so
// a draft survives a tab switch. Its state is read once from the engine and replaced by each save's answer.
import type { Notify } from '../../../lib/potato-trash';
import { stopOldAgents } from '../../../lib/potato-agent-chat';
import { askAgentStart, readAgentChoice, restoreAgentChoice } from '../../../lib/potato-agent-choice';
import { t } from '../../../lib/i18n';
import { useCallback, useEffect, useState } from 'react';
import type { CompanionTransport, CompanionView } from '../../../lib/companion';
import type { BrainKind, PotatoSettings, PotatoTransport } from '../../../lib/potato';
import { plainError } from '../../../lib/potato';
import { ADVANCED_COPY, MODEL_CHANGED_EVENT, tauriBotSettingsTransport, type BotOptions, type BotSettingsTransport, type ToolSwitches } from '../../../lib/potato-botsettings';
import { AdvancedAlwaysAllow } from './AdvancedAlwaysAllow';
import { AdvancedAskLevel } from './AdvancedAskLevel';
import type { AgentsTransport } from '../../../lib/potato-agents';
import { AdvancedBot } from './AdvancedBot';
import { AdvancedInstructions } from './AdvancedInstructions';
import { AdvancedModel } from './AdvancedModel';
import { AdvancedPcTools } from './AdvancedPcTools';
import { AdvancedName } from './AdvancedName';
import { AdvancedSites } from './AdvancedSites';
import { AdvancedTools } from './AdvancedTools';
import { NotifySection } from './NotifySection';
import { ReadAloudSection } from './ReadAloudSection';
import '../../../styles/cockpit-potato-advanced.css';
import '../../../styles/cockpit-potato-settings.css';

export interface AdvancedTabProps {
  bot: { id: string; name: string; pcAgent?: string | null };
  /** The brain a bot gets when it has none of its own (the Settings choice). */
  defaultBrain?: BrainKind;
  /** The engine's calls. The app passes nothing; tests pass a fake. */
  transport?: BotSettingsTransport;
  /** After a change that the page should read again (a rename, a delete). */
  onChanged?: () => void;
  onNotify?: Notify;
  /** The page's Potato Bot settings and the transport that saves them: the Read replies aloud switch (`voice.readAloudBots`). */
  settings?: PotatoSettings;
  potatoTransport?: PotatoTransport;
  /** The bot's companion: the TUI agent "Through my agents" runs on. */
  companion?: CompanionView | null;
  companionTransport?: CompanionTransport;
  /** The calls behind "Agents in the sandbox" (the app passes nothing; tests pass a fake). */
  agentsTransport?: AgentsTransport;
}

export function AdvancedTab({ bot, defaultBrain = 'deepseek', transport = tauriBotSettingsTransport, onChanged, onNotify, settings, potatoTransport, companion, companionTransport, agentsTransport }: AdvancedTabProps) {
  const [options, setOptions] = useState<BotOptions | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => {
    setError(null);
    transport
      .options(bot.id)
      .then(setOptions)
      .catch((e: unknown) => setError(plainError(e, t('Could not read the bot settings.'))));
  }, [bot.id, transport]);

  useEffect(() => {
    load();
  }, [load]);
  // The chat box's model menu changed this bot: read the settings again, so this tab never shows the old model.
  useEffect(() => {
    const again = (e: Event) => {
      if ((e as CustomEvent<string>).detail === bot.id) load();
    };
    window.addEventListener(MODEL_CHANGED_EVENT, again);
    return () => window.removeEventListener(MODEL_CHANGED_EVENT, again);
  }, [bot.id, load]);

  const [checking, setChecking] = useState<string | null>(null);
  const leftAgent = () => (options?.brain ?? defaultBrain) === 'agents' && stopOldAgents(bot.id, null, readAgentChoice(bot.id) === 'tui');
  /** Runs one save. The answer replaces the state; a failure is shown in one line at the top. */
  const apply = useCallback(
    async (call: () => Promise<BotOptions>) => {
      try {
        setOptions(await call());
        setError(null);
        // The chat box's model button reads the bot again (a model or brain pick here changes its label).
        window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: bot.id }));
        return true;
      } catch (e) {
        setError(plainError(e, t('Could not save that.')));
        return false;
      }
    },
    [bot.id],
  );

  const rename = async (name: string): Promise<boolean> => {
    try {
      await transport.rename(bot.id, name);
      setError(null);
      onChanged?.();
      onNotify?.(ADVANCED_COPY.renamed);
      return true;
    } catch (e) {
      setError(plainError(e, t('Could not save the name.')));
      return false;
    }
  };

  if (!options) {
    return error ? (
      <div className="ck-potato-adv-loading">
        <p className="ck-potato-adv-error" role="alert">
          {error}
        </p>
        <button type="button" className="ck-btn ck-btn--secondary ck-btn--sm" onClick={load}>
          {t('Try again')}
        </button>
      </div>
    ) : (
      <p className="ck-loading ck-sub ck-potato-adv-loading">{t('Loading…')}</p>
    );
  }

  return (
    <div className="ck-potato-adv">
      {error && (
        <p className="ck-potato-adv-error" role="alert">
          {error}
        </p>
      )}
      {checking && (
        <p className="ck-sub" role="status">
          {checking}
        </p>
      )}
      <h3 className="ck-potato-adv-group">{t('About this helper')}</h3>
      <AdvancedName name={bot.name} onSave={rename} />
      <AdvancedInstructions
        instructions={options.instructions}
        versions={options.versions}
        onSave={(text) => apply(() => transport.saveInstructions(bot.id, text))}
        onRestore={(at) => apply(() => transport.restoreInstructions(bot.id, at))}
      />
      <AdvancedModel
        computerOn={options.sandboxOn}
        brain={options.brain}
        defaultBrain={defaultBrain}
        onChange={(brain) => {
          const asked = (brain ?? defaultBrain) === 'agents';
          if (asked) askAgentStart(bot.id, options.brain, brain === 'agents');
          void apply(() => transport.setBrain(bot.id, brain)).then((saved) => {
            if (asked && !saved) restoreAgentChoice(bot.id);
            if (!asked && saved) leftAgent();
          });
        }}
        custom={options.custom}
        onProviderChange={(custom) => apply(() => transport.setProvider(bot.id, custom))}
        acpAgents={options.acpAgents ?? []}
        acpBrain={options.acpBrain ?? null}
        onAcpChange={(agent) => {
          const pc = options.acpAgents?.find((a) => a.id === agent && a.onPc);
          if (pc) setChecking(t('Checking {program}…', { program: pc.label }));
          void apply(() => transport.setAcpBrain(bot.id, agent)).then((saved) => {
            if (saved) leftAgent();
            setChecking(pc && saved ? t('{program} is ready.', { program: pc.label }) : null);
          });
        }}
        onAcpSetup={async (agent) => {
          await transport.setupAcpBrain(agent);
          load();
        }}
        goModel={options.goModel ?? null}
        defaultGoModel={settings?.goModel ?? ''}
        onGoModelChange={(model) => void apply(() => transport.setGoModel(bot.id, model))}
        anthropicModel={options.anthropicModel ?? null}
        defaultClaudeModel={settings?.anthropicModel ?? ''}
        onClaudeModelChange={(model) => void apply(() => transport.setClaudeModel(bot.id, model))}
        botId={bot.id}
        companion={companion}
        companionTransport={companionTransport}
        onChanged={onChanged}
        onNotify={onNotify}
        agentsTransport={agentsTransport}
      />
      <h3 className="ck-potato-adv-group">{t('What it may do')}</h3>
      {bot.pcAgent && options.sandboxOn && <AdvancedPcTools on={options.pcOutsideTools ?? false} onChange={(on) => void apply(() => transport.setPcOutsideTools(bot.id, on))} />}
      {/* an agent on this PC has its own switch instead */}
      {!bot.pcAgent && (
        <AdvancedTools
          tools={options.tools}
          sandboxOn={options.sandboxOn}
          onChange={(tools: ToolSwitches) => void apply(() => transport.setTools(bot.id, tools))}
        />
      )}
      <AdvancedSites limit={options.siteLimit ?? { enabled: false, sites: [] }} onSave={(limit) => apply(() => transport.setSites(bot.id, limit))} />
      <AdvancedAskLevel
        value={options.level}
        onChange={(level) => void apply(() => transport.setLevel(bot.id, level))}
      />
      <AdvancedAlwaysAllow botName={bot.name} rules={options.alwaysAllow ?? []} onRemove={(cls) => void apply(() => transport.removeAlways(bot.id, cls))} />
      <h3 className="ck-potato-adv-group">{t('Alerts and voice')}</h3>
      <NotifySection botId={bot.id} />
      <ReadAloudSection bot={bot} settings={settings} transport={potatoTransport} onChanged={onChanged} />
      <h3 className="ck-potato-adv-group">{t('This helper')}</h3>
      <AdvancedBot
        bot={bot}
        transport={transport}
        onChanged={onChanged}
        onNotify={onNotify}
        companion={companion}
        companionTransport={companionTransport}
        potatoTransport={potatoTransport}
      />
    </div>
  );
}
