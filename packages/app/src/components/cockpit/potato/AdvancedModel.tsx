// "Model" on the Advanced tab: which talk brain this bot uses. "Use the default" follows the Settings choice. The
// engine starts the bot on the new brain from its next message. "My TUI agent" also picks the agent and how it runs:
// the companion's own terminal or a Chat (ACP) session it starts in its own folder. A bot never borrows a pane from
// the main work area: its agent and provider belong to the bot. The chat box has the same picker (ComposerModelMenu).
import { useEffect, useState } from 'react';
import { t } from '../../../lib/i18n';
import type { CompanionAgentOption, CompanionTransport, CompanionView } from '../../../lib/companion';
import { chatCapable, tauriAcpChatApi, type AcpLaneAgent } from '../../../lib/acpChat';
import { isTauri } from '../../../lib/cockpit-api';
import { sendPaneMessage } from '../../../lib/paneOutbox';
import type { BrainKind } from '../../../lib/potato';
import { plainError } from '../../../lib/potato';
import { ADVANCED_COPY, brainChoices, brainFromValue, brainValue, pcAgentWarning, type AcpAgentChoice, type BotProvider } from '../../../lib/potato-botsettings';
import { GO_DEFAULT_MODEL, GO_MODELS, GO_REGION_HINT, goModelLabel } from '../../../lib/potato-go-models';
import { ApiKeyField } from '../../settings/ApiKeyField';
import { ClaudeBrain } from './ClaudeBrain';
import {
  SANDBOX_NOTICE,
  acpPaneOf,
  announceAgentChoice,
  readAcpPane,
  readAgentChoice,
  writeAcpPane,
  writeAgentChoice,
} from '../../../lib/potato-agent-choice';
import type { AgentsTransport } from '../../../lib/potato-agents';
import { AdvancedAgents } from './AdvancedAgents';
import { AdvancedSection } from './AdvancedSection';

export interface AdvancedModelProps {
  brain: BrainKind | null;
  defaultBrain: BrainKind;
  onChange: (brain: BrainKind | null) => void;
  /** The bot's own provider. `null`: the default in Settings. */
  custom?: BotProvider | null;
  /** Resolves true when the save went through (the "Saved" note under the fields). */
  onProviderChange?: (custom: BotProvider | null) => void | Promise<boolean>;
  /** The bot's own model on the Go plan. `null`: the default in Settings (`defaultGoModel`, empty for the brain's own). */
  goModel?: string | null;
  defaultGoModel?: string;
  onGoModelChange?: (model: string | null) => void;
  /** The bot's own Claude tier. `null`: the default in Settings (`defaultClaudeModel`). */
  anthropicModel?: string | null;
  defaultClaudeModel?: string;
  onClaudeModelChange?: (model: string | null) => void;
  /** The agents that can be this bot's brain inside its computer, and the one it uses. */
  acpAgents?: AcpAgentChoice[];
  acpBrain?: string | null;
  onAcpChange?: (agent: string | null) => void;
  /** Installs the agent in the computer; resolves when it is set up, rejects with a plain sentence. */
  onAcpSetup?: (agent: string) => Promise<void>;
  /** The bot these choices belong to. */
  botId: string;
  /** The bot's companion: its pane and the TUI agent it runs on ("My TUI agent"). */
  companion?: CompanionView | null;
  companionTransport?: CompanionTransport;
  onChanged?: () => void;
  onNotify?: (text: string) => void;
  /** The calls behind "Agents in the sandbox" (the app passes nothing; tests pass a fake). */
  agentsTransport?: AgentsTransport;
}

export function AdvancedModel({ brain, defaultBrain, onChange, custom, onProviderChange, goModel, defaultGoModel, onGoModelChange, anthropicModel, defaultClaudeModel, onClaudeModelChange, acpAgents: brainAgents = [], acpBrain = null, onAcpChange, onAcpSetup, botId, companion, companionTransport, onChanged, onNotify, agentsTransport }: AdvancedModelProps) {
  const usingAgents = (brain ?? defaultBrain) === 'agents';
  const usingCustom = (brain ?? defaultBrain) === 'custom';
  const usingGo = (brain ?? defaultBrain) === 'go';
  const claudeKind = (brain ?? defaultBrain) === 'anthropic' || (brain ?? defaultBrain) === 'anthropic_plan' ? ((brain ?? defaultBrain) as 'anthropic' | 'anthropic_plan') : null;
  const acpAgent = (brain ?? defaultBrain) === 'acp' ? brainAgents.find((a) => a.id === acpBrain) ?? null : null;
  const [acpBusy, setAcpBusy] = useState(false);
  const [acpError, setAcpError] = useState<string | null>(null);
  const setupAcp = async (id: string) => {
    setAcpBusy(true);
    setAcpError(null);
    try {
      await onAcpSetup?.(id);
    } catch (cause) {
      setAcpError(plainError(cause, t('Could not set that up.')));
    } finally {
      setAcpBusy(false);
    }
  };
  const [baseUrl, setBaseUrl] = useState(custom?.baseUrl ?? '');
  const [model, setModel] = useState(custom?.model ?? '');
  useEffect(() => {
    setBaseUrl(custom?.baseUrl ?? '');
    setModel(custom?.model ?? '');
  }, [custom?.baseUrl, custom?.model]);
  const [providerSaved, setProviderSaved] = useState(false);
  const saveProvider = (base: string, name: string) => {
    const next = { baseUrl: base.trim(), model: name.trim() };
    if (next.baseUrl === (custom?.baseUrl ?? '') && next.model === (custom?.model ?? '')) return;
    setProviderSaved(false);
    void Promise.resolve(onProviderChange?.(next.baseUrl || next.model ? next : null)).then((ok) => {
      if (ok !== true) return;
      setProviderSaved(true);
      setTimeout(() => setProviderSaved(false), 2500);
    });
  };
  const [agents, setAgents] = useState<CompanionAgentOption[] | null>(null);
  const [acpAgents, setAcpAgents] = useState<AcpLaneAgent[]>([]);
  const [listFailed, setListFailed] = useState(false);
  const [choice, setChoice] = useState<string>(() => readAgentChoice(botId));
  const acpAgentId = acpPaneOf(choice);
  const [acpPane, setAcpPane] = useState<string | null>(() => (acpAgentId ? readAcpPane(botId, acpAgentId) : null));
  const [busy, setBusy] = useState(false);
  const [starting, setStarting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [told, setTold] = useState(false);
  const tellAboutSandbox = async () => {
    const target = companion?.paneId;
    if (!target) return;
    try {
      await sendPaneMessage(target, SANDBOX_NOTICE);
      setTold(true);
      onNotify?.(t('Sent the sandbox and Vercel instructions to the agent.'));
    } catch (cause) {
      onNotify?.(plainError(cause, t('Could not send that to the agent.')));
    }
  };
  useEffect(() => {
    if (!usingAgents || !companionTransport) return;
    let live = true;
    companionTransport
      .agents()
      .then((list) => live && setAgents(list))
      .catch(() => live && (setAgents([]), setListFailed(true)));
    return () => {
      live = false;
    };
  }, [usingAgents, companionTransport]);
  useEffect(() => {
    if (!usingAgents || !isTauri()) return;
    let live = true;
    tauriAcpChatApi
      .laneGet()
      .then((view) => live && setAcpAgents(chatCapable(view)))
      .catch(() => live && (setAcpAgents([]), setListFailed(true)));
    return () => {
      live = false;
    };
  }, [usingAgents]);
  const announce = (value: string) => {
    setChoice(value);
    writeAgentChoice(botId, value);
    announceAgentChoice(botId);
  };
  const move = async (agentType: string) => {
    if (!companion || !companionTransport || busy) return;
    setBusy(true);
    try {
      await companionTransport.update(companion.id, { agentType });
      if (!companion.paneId) await companionTransport.wake(companion.id);
      onChanged?.();
    } catch (cause) {
      onNotify?.(plainError(cause, t('Could not change the agent.')));
    } finally {
      setBusy(false);
    }
  };
  const startAcp = async (agentId: string) => {
    if (!companion?.folder) {
      setError(t('This bot has no home folder to start a chat in.'));
      return;
    }
    if (starting) return;
    setStarting(true);
    setError(null);
    try {
      const started = await tauriAcpChatApi.start(agentId, companion.folder, true, botId);
      writeAcpPane(botId, agentId, started.pane_id);
      setAcpPane(started.pane_id);
      announceAgentChoice(botId);
      onChanged?.();
    } catch (cause) {
      setError(plainError(cause, t('Could not start the chat.')));
    } finally {
      setStarting(false);
    }
  };
  const pick = async (value: string) => {
    if (value.startsWith('acp:')) {
      const id = value.slice(4);
      announce(value);
      setAcpPane(readAcpPane(botId, id));
      await startAcp(id);
      return;
    }
    announce('tui');
    if (value.startsWith('tui:') && companion && value.slice(4) !== companion.agentType) {
      await move(value.slice(4));
    }
  };
  const needed = acpAgentId ? acpAgents.find((a) => a.id === acpAgentId)?.label ?? acpAgentId : null;
  const current = acpAgentId ? choice : `tui:${companion?.agentType ?? ''}`;
  return (
    <AdvancedSection title={ADVANCED_COPY.model} line={ADVANCED_COPY.modelLine} id="ck-adv-model">
      <select
        className="ck-potato-adv-input"
        aria-labelledby="ck-adv-model"
        value={acpAgent ? `acp:${acpAgent.id}` : brainValue(brain)}
        onChange={(event) => {
          const value = event.target.value;
          if (value.startsWith('acp:')) onAcpChange?.(value.slice(4));
          else onChange(brainFromValue(value));
        }}
      >
        {brainChoices(defaultBrain).map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
        {brainAgents.map((agent) => (
          <option key={`brain-${agent.id}`} value={`acp:${agent.id}`}>
            {agent.label}
          </option>
        ))}
      </select>
      {acpAgent?.onPc && (
        <div className="ck-potato-adv-provider">
          {pcAgentWarning(acpAgent.label).map((line) => (
            <p key={line} className="ck-sub">
              {line}
            </p>
          ))}
        </div>
      )}
      {acpAgent && !acpAgent.onPc && (
        <div className="ck-potato-adv-provider">
          <p className="ck-sub">{t("It runs inside the bot's computer and can use only the bot's own tools. Its key stays on this PC.")}</p>
          {!acpAgent.setupDone && (
            <>
              <p className="ck-sub">{t('Set it up once before the first message.')}</p>
              <button type="button" className="ck-btn ck-btn--secondary" disabled={acpBusy} onClick={() => void setupAcp(acpAgent.id)}>
                {acpBusy ? t('Setting up…') : t('Set up in its computer')}
              </button>
            </>
          )}
          {acpError && (
            <p className="ck-sub" role="alert">
              {acpError}
            </p>
          )}
        </div>
      )}
      {claudeKind && <ClaudeBrain kind={claudeKind} model={anthropicModel ?? null} defaultModel={defaultClaudeModel ?? ''} onModelChange={(model) => onClaudeModelChange?.(model)} onKeySaved={onChanged} />}
      {usingGo && (
        <div className="ck-potato-adv-provider">
          <label className="ck-potato-adv-field">
            <span className="ck-potato-adv-line">{t('OpenCode Go model')}</span>
            <select className="ck-potato-adv-input" aria-label={t('Go model')} value={goModel ?? ''} onChange={(event) => onGoModelChange?.(event.target.value || null)}>
              <option value="">{t('Use the default ({brain})', { brain: goModelLabel(defaultGoModel || GO_DEFAULT_MODEL) })}</option>
              {goModel && !GO_MODELS.some((m) => m.id === goModel) && <option value={goModel}>{goModel}</option>}
              {GO_MODELS.map((m) => (
                <option key={m.id} value={m.id}>
                  {m.label}
                </option>
              ))}
            </select>
          </label>
          <p className="ck-sub">{t('Only this bot. The Go key is one for all bots, in Settings.')}</p>
          <p className="ck-sub">{GO_REGION_HINT()}</p>
        </div>
      )}
      {usingCustom && (
        <div className="ck-potato-adv-provider">
          <p className="ck-sub">{t("This bot's own provider. Other bots keep theirs. Any service that works like OpenAI's will do, such as OpenRouter or a server on this PC.")}</p>
          <label className="ck-potato-adv-field">
            <span className="ck-potato-adv-line">{t('Base URL')}</span>
            <input
              className="ck-potato-adv-input"
              aria-label={t('Provider base URL')}
              value={baseUrl}
              placeholder="https://api.openai.com/v1"
              onChange={(event) => setBaseUrl(event.target.value)}
              onBlur={() => saveProvider(baseUrl, model)}
            />
          </label>
          <label className="ck-potato-adv-field">
            <span className="ck-potato-adv-line">{t('Model')}</span>
            <input
              className="ck-potato-adv-input"
              aria-label={t('Provider model')}
              value={model}
              placeholder="gpt-4.1"
              onChange={(event) => setModel(event.target.value)}
              onBlur={() => saveProvider(baseUrl, model)}
            />
          </label>
          <p className="ck-sub" role="status">
            {providerSaved ? t('Saved') : t('Saves when you leave a box. The model name is the one your provider uses.')}
          </p>
          <ApiKeyField
            label={t('Provider key')}
            name={`potato_provider_key_${botId}`}
            placeholder={t("The key for this bot's provider")}
            onSaved={() => onProviderChange?.(baseUrl.trim() || model.trim() ? { baseUrl: baseUrl.trim(), model: model.trim() } : null)}
          />
        </div>
      )}
      {usingAgents && <AdvancedAgents botId={botId} transport={agentsTransport} />}
      {usingAgents && (
        <div className="ck-potato-adv-agent">
          <label className="ck-sub" htmlFor="ck-adv-agent">
            {t('Agent and how it runs')}
          </label>
          {companion ? (
            <select id="ck-adv-agent" className="ck-potato-adv-input" value={current} disabled={busy || starting} onChange={(event) => void pick(event.target.value)}>
              <optgroup label={t('Terminal (TUI)')}>
                {agents === null ? (
                  <option value={`tui:${companion.agentType}`}>{t('{name} (looking for agents...)', { name: companion.agentLabel })}</option>
                ) : (
                  <>
                    {!agents.some((a) => a.id === companion.agentType) && <option value={`tui:${companion.agentType}`}>{companion.agentLabel}</option>}
                    {agents.map((agent) => (
                      <option key={agent.id} value={`tui:${agent.id}`} disabled={!agent.ok}>
                        {agent.label}
                        {agent.ok ? '' : ` (${agent.reason ?? t('not available')})`}
                      </option>
                    ))}
                  </>
                )}
              </optgroup>
              {acpAgents.length > 0 && (
                <optgroup label={t('Chat (ACP)')}>
                  {acpAgents.map((agent) => (
                    <option key={`acp-${agent.id}`} value={`acp:${agent.id}`} disabled={agent.disabled}>
                      {agent.label}
                      {agent.disabled && agent.disabled_note ? ` (${agent.disabled_note})` : ''}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
          ) : (
            <p className="ck-sub">{t('Make the companion first, then pick the agent it runs on.')}</p>
          )}
          {current.endsWith(':codex') && <p className="ck-sub">{t("Codex asks before it uses the bot's computer. Unattended work waits for your answer.")}</p>}
          <p className="ck-sub">
            {t("Terminal keeps the agent's own screen. Chat (ACP) starts a chat session in the bot's own folder, with the agent's model, mode and effort chips.")}
          </p>
          {listFailed && (
            <p className="ck-sub" role="alert">
              {t('Could not look for every agent. The list may be short; close and open this tab to try again.')}
            </p>
          )}
          {acpAgentId && !acpPane && (
            <div className="ck-potato-adv-agentstart">
              <p className="ck-sub" role={error ? 'alert' : undefined}>
                {error ?? t('Start {name} as a chat session.', { name: needed ?? '' })}
              </p>
              <button type="button" className="ck-btn ck-btn--secondary" disabled={starting} onClick={() => void startAcp(acpAgentId)}>
                {starting ? t('Starting…') : t('Start chat')}
              </button>
            </div>
          )}
          {acpPane && <p className="ck-sub">{t('The chat is running in pane {pane}.', { pane: acpPane })}</p>}
          {companion?.paneId && (
            <div className="ck-potato-adv-agentstart">
              <button type="button" className="ck-btn ck-btn--plain" onClick={() => void tellAboutSandbox()}>
                {told ? t('Instructions sent') : t('Tell the agent about the computer and Vercel')}
              </button>
              <p className="ck-sub">{t('Sends the exact sandbox and Vercel commands to the agent now, without restarting it.')}</p>
            </div>
          )}
        </div>
      )}
    </AdvancedSection>
  );
}

