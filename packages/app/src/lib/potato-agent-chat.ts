// "Agents on this PC": the agents a bot can chat with here over ACP, and the one way such a chat starts. Nothing in this
// file starts anything by itself; `startAgentChat` runs only after the person said yes (AgentChatHost).
import { tauriAcpAddonApi, needsInstall, addonFor, type AcpAddonApi, type AddonList, type AddonStatus } from './acpAddon';
import { chatCapable, tauriAcpChatApi, type AcpChatApi, type AcpLaneView } from './acpChat';
import { tauriCompanionTransport } from './companion';
import { announceAgentChoice, readAcpPane, readAcpPanes, writeAcpPane, writeAgentChoice } from './potato-agent-choice';

/** One chat agent as the menus show it. */
export interface ChatAgent {
  id: string;
  label: string;
  /** Its chat add-on still has to be installed. */
  install: boolean;
  /** Its program is not on this PC, and there is nothing the app can install. */
  missing: boolean;
  /** Where to get a missing program. */
  getUrl?: string;
  /** It makes most edits without asking (the agent's own data). */
  editsWithoutAsking: boolean;
  /** The agent's own words on what its chat may do without asking (English; show through `t`). */
  startNote?: string;
  /** What the sign-in card says. Empty: the general sentence. */
  signinHint: string;
}

export function chatAgents(view: AcpLaneView | null, addons: AddonList): ChatAgent[] {
  const byAgent: Record<string, AddonStatus> = Object.fromEntries(addons.addons.map((a) => [a.agent, a]));
  return chatCapable(view).map((a) => {
    const addon = addonFor(byAgent, a.id);
    const hint = addon?.signin_hint ?? '';
    return {
      id: a.id,
      label: a.menu_name || a.label,
      install: needsInstall(addon),
      missing: a.program_missing === true || (!addon && a.found === false),
      ...(a.get_url ? { getUrl: a.get_url } : {}),
      editsWithoutAsking: a.edits_without_asking === true,
      ...(a.start_note ? { startNote: a.start_note } : {}),
      // A hint that names a shell command is not for the person.
      signinHint: hint.includes('`') ? '' : hint,
    };
  });
}

export async function loadChatAgents(api: Pick<AcpChatApi, 'laneGet'> = tauriAcpChatApi, addons: Pick<AcpAddonApi, 'list'> = tauriAcpAddonApi): Promise<ChatAgent[]> {
  const [view, list] = await Promise.all([api.laneGet(), addons.list()]);
  return chatAgents(view, list);
}

/** The chat of this bot with this agent is there to talk to (asleep counts), so choosing it starts nothing. */
export async function chatRunning(botId: string, agentId: string, api: Pick<AcpChatApi, 'state'> = tauriAcpChatApi): Promise<boolean> {
  const pane = readAcpPane(botId, agentId);
  const state = pane ? await api.state(pane).catch(() => null) : null;
  return !!state && !state.closed && state.phase !== 'exited';
}

/** The bot's thread shows this agent's chat. */
export function showAgentChat(botId: string, agentId: string): void {
  writeAgentChoice(botId, `acp:${agentId}`);
  announceAgentChoice(botId);
}

/** Starts the chat in the bot's own folder and keeps its pane. The one start call for both model menus. */
export async function startAgentChat(botId: string, agentId: string, folder: string, api: Pick<AcpChatApi, 'start'> = tauriAcpChatApi): Promise<string> {
  const started = await api.start(agentId, folder, true, botId);
  writeAcpPane(botId, agentId, started.pane_id);
  return started.pane_id;
}

/**
 * After a switch has succeeded: the programs of what the bot talked to before stop. `keep`: the chat agent it talks to
 * now, `tui` for its terminal, or null. A chat is only put to sleep, so nothing said in it is lost.
 */
export function stopOldAgents(botId: string, keep: string | null, terminalWas = false, api: Pick<AcpChatApi, 'sleep'> = tauriAcpChatApi): void {
  for (const [agent, pane] of readAcpPanes(botId)) {
    if (agent !== keep) void api.sleep?.(pane).catch(() => {});
  }
  if (terminalWas && keep !== 'tui') void tauriCompanionTransport.sleep(botId).catch(() => {});
}

export const AGENT_CHAT_ASK_EVENT = 'pm.potato.agent.chat.ask';

/** A model menu picked a chat agent: the page asks first (AgentChatHost). */
export function requestAgentChat(botId: string, agentId: string): void {
  window.dispatchEvent(new CustomEvent(AGENT_CHAT_ASK_EVENT, { detail: { botId, agentId } }));
}
