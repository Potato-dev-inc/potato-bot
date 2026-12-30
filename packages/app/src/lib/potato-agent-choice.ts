// Where a bot on an agent of this PC ("Agents on this PC") talks: the companion's terminal, an ACP chat it started, or a running agent pane picked
// from the full New agent flow. The choice is per bot and kept on this computer; the bot thread and the Advanced
// panel both read it, and a small window event keeps them in step.

import type { BrainKind } from './potato';

export const AGENT_CHOICE_EVENT = 'pm.potato.agent.changed';

const choiceKey = (botId: string): string => `pm.potato.agent.${botId}`;
const acpKey = (botId: string, agentId: string): string => `pm.potato.acp.${botId}.${agentId}`;

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string | null): void {
  try {
    if (value === null) window.localStorage.removeItem(key);
    else window.localStorage.setItem(key, value);
  } catch {
    // Blocked storage: the choice simply is not kept.
  }
}

/** `tui` (the companion's own terminal), `acp:<agentId>`, or `pane:<paneId>`. */
export function readAgentChoice(botId: string): string {
  return read(choiceKey(botId)) ?? 'tui';
}

export function writeAgentChoice(botId: string, value: string): void {
  write(choiceKey(botId), value);
}

export function acpPaneOf(choice: string): string | null {
  return choice.startsWith('acp:') ? choice.slice(4) : null;
}

export function boundPaneOf(choice: string): string | null {
  return choice.startsWith('pane:') ? choice.slice(5) : null;
}

export function readAcpPane(botId: string, agentId: string): string | null {
  return read(acpKey(botId, agentId));
}

/** Every chat this bot has started, as [agent, pane]. */
export function readAcpPanes(botId: string): [string, string][] {
  const prefix = acpKey(botId, '');
  try {
    return Object.keys(window.localStorage)
      .filter((k) => k.startsWith(prefix))
      .map((k) => [k.slice(prefix.length), window.localStorage.getItem(k) ?? '']);
  } catch {
    return [];
  }
}

export function writeAcpPane(botId: string, agentId: string, paneId: string | null): void {
  write(acpKey(botId, agentId), paneId);
}

/** Helpers whose person just picked "Open in a terminal": the page turns their start on. Opening a chat alone never does. */
const startAsked = new Set<string>();
const startBefore = new Map<string, { brain: BrainKind | null; choice: string }>();

/** `terminal`: the terminal row itself was picked (not "Use the default"), so the thread leaves an earlier chat. */
export function askAgentStart(botId: string, before: BrainKind | null = null, terminal = true): void {
  startAsked.add(botId);
  startBefore.set(botId, { brain: before, choice: readAgentChoice(botId) });
  // kept past a quit: an unanswered question is undone at the next start (`takeUnanswered`)
  write(unansweredKey(botId), JSON.stringify(startBefore.get(botId)));
  if (terminal) writeAgentChoice(botId, 'tui');
  announceAgentChoice(botId);
}

/** The helper's own brain before that pick (null: the default), for Cancel. */
export function beforeAgentStart(botId: string): BrainKind | null {
  return startBefore.get(botId)?.brain ?? null;
}

/** Cancel: the thread shows again what it showed before the pick. */
export function restoreAgentChoice(botId: string): void {
  agentAskAnswered(botId);
  const before = startBefore.get(botId);
  if (!before) return;
  writeAgentChoice(botId, before.choice);
  announceAgentChoice(botId);
}

const unansweredKey = (botId: string): string => `pm.potato.ask.${botId}`;

/** Start or Cancel was pressed, or nothing had to be asked. */
export function agentAskAnswered(botId: string): void {
  write(unansweredKey(botId), null);
}

/** The app closed while the terminal question was open: the choice goes back, and the brain to save back is returned. */
export function takeUnanswered(botId: string): { brain: BrainKind | null } | null {
  const left = startBefore.has(botId) ? null : read(unansweredKey(botId));
  if (!left) return null;
  agentAskAnswered(botId);
  try {
    const { brain, choice } = JSON.parse(left) as { brain: BrainKind | null; choice: string };
    writeAgentChoice(botId, choice);
    announceAgentChoice(botId);
    return { brain };
  } catch {
    return null;
  }
}

const acceptedKey = (botId: string): string => `pm.potato.accepted.${botId}`;

/** The person pressed Start on the terminal question for this bot, on this computer. */
export function acceptStart(botId: string): void {
  write(acceptedKey(botId), '1');
}

export function startAccepted(botId: string): boolean {
  return read(acceptedKey(botId)) !== null;
}

/** True once per pick. */
export function takeAgentStart(botId: string): boolean {
  return startAsked.delete(botId);
}

/** The bot thread and the Advanced panel both listen for this. */
export function announceAgentChoice(botId: string): void {
  try {
    window.dispatchEvent(new CustomEvent(AGENT_CHOICE_EVENT, { detail: { botId } }));
  } catch {
    // No window (tests with no DOM): nothing to tell.
  }
}

/** The plain message sent to a TUI agent that did not learn about the sandbox from its brief. */
export const SANDBOX_NOTICE =
  "Puppet Master instruction (no reply needed): this computer has a Linux sandbox you can use. " +
  "Run it from this Windows shell with: wsl.exe -d pm-sbx-main -u pm --exec /usr/local/bin/pm-sbx-cli run \"<command>\". " +
  "If your own sandbox blocks it, ask the person to approve running it outside that sandbox. " +
  "The same CLI drives its desktop: status, page (text of the front Chrome tab), shot /tmp/shot.png, " +
  "click X Y, move X Y, drag X Y TO_X TO_Y, type \"text\", key ctrl+l, scroll X Y down 3, " +
  "and open chrome / terminal / files / editor / paint. " +
  "If the person set up Vercel tools in the sandbox, the Vercel CLI and mcp-remote are in ~/.local/bin there: " +
  "pm-sbx-cli run \"vercel whoami\", pm-sbx-cli run \"vercel deploy --yes\", or pm-sbx-cli run \"mcp-remote https://mcp.vercel.com\" (sign in inside the sandbox's Chrome). " +
  "If pm-sbx-cli is missing, stop and start the sandbox in Settings > Potato Bot > Sandbox; Puppet Master installs the current tools when it starts.";
