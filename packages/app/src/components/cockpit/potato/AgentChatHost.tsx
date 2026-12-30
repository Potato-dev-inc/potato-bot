// What happens after a model menu picks a chat agent. A chat that is already there is just shown; anything else is asked
// first, with Install or sign-in where that is what stands in the way. The bot's brain is saved only after the chat
// started, so Cancel leaves the earlier model as it was.
import { useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import { tauri } from '../../../lib/tauri';
import { readAcpPane, readAgentChoice, writeAcpPane } from '../../../lib/potato-agent-choice';
import { blockOf, tauriAcpAddonApi } from '../../../lib/acpAddon';
import { tauriAcpChatApi } from '../../../lib/acpChat';
import { AGENT_CHAT_ASK_EVENT, chatRunning, loadChatAgents, showAgentChat, startAgentChat, stopOldAgents, type ChatAgent } from '../../../lib/potato-agent-chat';
import { MODEL_CHANGED_EVENT, type BotSettingsTransport } from '../../../lib/potato-botsettings';
import { SignInCard } from '../../acp/SignInCard';
import { Sheet } from '../Sheet';
import { MissingAgentSheet, StartAgentSheet } from './StartAgentSheet';

export interface AgentChatHostProps {
  settings: Pick<BotSettingsTransport, 'setBrain'>;
  /** The bot's own folder (its companion's): where the chat starts. */
  folderOf: (botId: string) => string | null;
  /** Opens a terminal pane of the agent, for its sign-in. */
  newAgent?: (agentId: string, accountId?: string, isolated?: boolean, projectPath?: string) => Promise<string | null>;
  onOpenPane?: (paneId: string) => void;
  onChanged: () => void;
  onNotify: (text: string) => void;
}

interface Ask {
  botId: string;
  agent: ChatAgent;
  signIn?: boolean;
}

export function AgentChatHost({ settings, folderOf, newAgent, onOpenPane, onChanged, onNotify }: AgentChatHostProps) {
  const [ask, setAsk] = useState<Ask | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Cancel while a start or an install is on its way: its answer changes nothing.
  const run = useRef(0);

  /** Saves the brain and shows the chat in the bot's thread. */
  const use = async (botId: string, agentId: string) => {
    const terminalWas = readAgentChoice(botId) === 'tui';
    showAgentChat(botId, agentId);
    await settings.setBrain(botId, 'agents');
    stopOldAgents(botId, agentId, terminalWas);
    window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: botId }));
    onChanged();
  };
  const latest = useRef(use);
  latest.current = use;

  useEffect(() => {
    const onAsk = (event: Event) => {
      const { botId, agentId } = (event as CustomEvent<{ botId: string; agentId: string }>).detail;
      const mine = ++run.current;
      void (async () => {
        const agent = (await loadChatAgents()).find((a) => a.id === agentId);
        if (!agent) throw new Error(t('That agent is not available.'));
        const running = await chatRunning(botId, agentId);
        if (run.current !== mine) return;
        if (running) return latest.current(botId, agentId);
        setError(null);
        setBusy(false);
        setAsk({ botId, agent });
      })().catch((cause) => onNotify(plainError(cause, t('Could not change the model.'))));
    };
    window.addEventListener(AGENT_CHAT_ASK_EVENT, onAsk);
    return () => window.removeEventListener(AGENT_CHAT_ASK_EVENT, onAsk);
  }, [onNotify]);

  const installing = busy && !!ask?.agent.install;
  // The install runs in the background: its progress and end come as events.
  useEffect(() => {
    if (!installing || !ask) return;
    let stop = () => {};
    let gone = false;
    void tauriAcpAddonApi
      .watch((s) => {
        if (s.agent.toLowerCase() !== ask.agent.id.toLowerCase() || s.state === 'installing') return;
        setBusy(false);
        if (s.state === 'installed') setAsk({ ...ask, agent: { ...ask.agent, install: false } });
        else setError(s.detail || t('The install did not finish.'));
      })
      .then((fn) => (gone ? fn() : (stop = fn)));
    return () => {
      gone = true;
      stop();
    };
  }, [installing, ask]);

  if (!ask) return null;
  const { botId, agent } = ask;
  const close = () => {
    run.current++;
    setAsk(null);
  };
  const install = async () => {
    setError(null);
    setBusy(true);
    try {
      const status = await tauriAcpAddonApi.install(agent.id);
      if (status.state === 'installed') {
        setBusy(false);
        setAsk({ botId, agent: { ...agent, install: false } });
      }
    } catch (cause) {
      setBusy(false);
      setError(plainError(cause, t('Could not install it.')));
    }
  };
  /** Rejects with the reason, so the sign-in card can show it. */
  const start = async () => {
    const folder = folderOf(botId);
    if (!folder) throw new Error(t('This bot has no home folder to start a chat in.'));
    const mine = ++run.current;
    const pane = await startAgentChat(botId, agent.id, folder, tauriAcpChatApi);
    if (run.current !== mine) {
      // Cancelled while it started (a sign-in retry): the agent it opened does not stay running.
      if (readAcpPane(botId, agent.id) === pane) writeAcpPane(botId, agent.id, null);
      await tauri.killPane(pane);
      return;
    }
    await use(botId, agent.id);
    setAsk(null);
  };
  const press = async () => {
    setError(null);
    setBusy(true);
    try {
      await start();
    } catch (cause) {
      const text = cause instanceof Error ? cause.message : String(cause);
      const block = blockOf(text);
      if (block === 'addon') setAsk({ botId, agent: { ...agent, install: true } });
      else if (block === 'signin') setAsk({ botId, agent, signIn: true });
      else setError(plainError(cause, t('Could not start the chat.')));
    } finally {
      setBusy(false);
    }
  };

  // said before anything is offered: an add-on would not help without the program itself
  if (agent.missing) return <MissingAgentSheet label={agent.label} getUrl={agent.getUrl} onCancel={close} />;
  if (ask.signIn) {
    return (
      <Sheet onClose={close} role="dialog" labelledBy="ck-potato-agent-signin">
        <h2 id="ck-potato-agent-signin">{t('Sign in to {program}', { program: agent.label })}</h2>
        <SignInCard
          label={agent.label}
          hint={agent.signinHint}
          onOpen={async () => {
            const pane = await newAgent?.(agent.id, undefined, false, folderOf(botId) ?? undefined);
            if (pane) onOpenPane?.(pane);
          }}
          onRetry={start}
        />
        <div className="ck-potato-name-actions">
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={close}>
            {t('Cancel')}
          </button>
        </div>
      </Sheet>
    );
  }
  return (
    <StartAgentSheet
      program={agent.label}
      note={agent.startNote ? t(agent.startNote) : agent.editsWithoutAsking ? t('It makes most edits without asking you.') : undefined}
      install={agent.install}
      busy={busy}
      error={error}
      onStart={() => void (agent.install ? install() : press())}
      onCancel={close}
    />
  );
}
