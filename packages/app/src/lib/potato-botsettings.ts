// The per-bot settings of Potato Bot, on the bot panel's Advanced tab: the bot's own talk brain (or the default), its
// instructions with their history, its three tool switches, Rename, Delete and "Export chat". The names mirror
// src-tauri/src/potato/bot_settings.rs and src-tauri/src/commands/potato_bot_settings.rs, in camelCase. Desktop only.
// `fakeBotSettingsTransport` is the in-memory twin for tests.
import { invoke } from '@tauri-apps/api/core';
import { chatExportSave } from './chatExport';
import type { BrainKind } from './potato';
import { getLocale, localized, t } from './i18n';
import { GO_DEFAULT_MODEL, GO_MODELS, goModelLabel } from './potato-go-models';
import type { ModelChipData } from './acpChat';
import type { ChatAgent } from './potato-agent-chat';

/** The three tool switches of a bot. All on by default. */
export interface ToolSwitches {
  /** Local helper agents (`ask_helper`). */
  helpers: boolean;
  /** The sandbox screen tools. Shown only when the sandbox Labs switch is on. */
  computer: boolean;
  /** Reading the web in the sandbox browser. */
  web: boolean;
}

export type ToolName = keyof ToolSwitches;

/** How much a bot asks before it acts in its computer. Set only here, by the owner; the bot has no tool for it. */
export type BotLevel = 'ask_first' | 'ask_when_risky' | 'full';
export const BOT_LEVELS: readonly BotLevel[] = ['ask_first', 'ask_when_risky', 'full'];

export interface InstructionVersion {
  /** When it was saved (epoch milliseconds). The key Restore uses. */
  at: number;
  text: string;
}

/** An OpenAI-compatible endpoint for one bot. Its key is kept in the OS credential store. */
export interface BotProvider {
  baseUrl: string;
  model: string;
}

/** One saved "Always allow" rule: a command class this bot may run without a card. */
export interface AlwaysRule {
  /** The class the engine keeps it under (`git push`). */
  class: string;
  /** The class in plain words (`pushes to a remote`). */
  description: string;
  /** When the owner chose it (epoch milliseconds). */
  at: number;
}

/** The owner's limit on the sites the bot's web tools open (`SiteLimit` in bot_settings.rs). Off by default. */
export interface SiteLimit {
  enabled: boolean;
  /** Plain host names; each includes its subdomains. */
  sites: string[];
}

export const SITES_COPY = localized({
  title: 'Sites',
  line: 'Choose the only sites the bot’s web tools may open. Only you can change this.',
  switchLabel: 'Only these sites',
  offLine: 'Off. The bot’s web tools can open any public site.',
  onLine: 'On. The bot’s web tools open only the sites below.',
  switchedOn: 'The bot now opens only the sites in the list.',
  switchedOff: 'The bot can open any public site again.',
  listLabel: 'Sites the bot may open, one per line',
  placeholder: 'example.com\ndocs.rs',
  subdomains: 'Each site includes its subdomains (example.com also allows www.example.com).',
  save: 'Save sites',
  saved: 'Saved the list of sites.',
  emptyOn: 'The list is empty, so the bot’s web tools will open nothing.',
  cannotTitle: 'What this does not cover.',
  cannot:
    'It limits the bot’s web tools: reading a page, opening a site in its browser, and opening an address in an app. It does not stop commands the bot runs in its terminal, links the bot clicks inside a page, other programs in its computer, or anything you do yourself when you take over. It is a guard on the tools, not a firewall.',
} as const);

/** What the Advanced tab reads. `versions` are newest first. `brain` null is "Use the default". */
/** One agent a bot can use as its brain. `setupDone`: it was installed in its computer, or (`onPc`) found on this PC. */
export interface AcpAgentChoice {
  id: string;
  label: string;
  setupDone: boolean;
  /** It runs on this PC, not in the bot's computer. */
  onPc?: boolean;
  /** For an agent on this PC: how it stands. Only `ready` can be picked. */
  state?: 'ready' | 'not_found' | 'untested' | 'stopped';
}

/** The group of agents on this PC: not the "Claude" plan and key brains above it, but the programs themselves. */
export const pcGroup = (): string => t('Agents on this PC');
export const pcGroupNote = (): string => t('The programs themselves, on this PC. Not the plans and keys listed as brains.');

/** Why an agent on this PC cannot be picked now; `On this PC` when it can. */
export function pcStateHint(agent: AcpAgentChoice): string {
  if (agent.setupDone) return t('On this PC');
  if (agent.state === 'untested') return t('This version has not been checked yet');
  if (agent.state === 'stopped') return t('Stopped until the app restarts');
  return t('Not found on this PC');
}

/** What the person reads where an agent on this PC is picked. */
export const pcAgentWarning = (agent: string): string[] => [
  t("{agent} runs on this PC with your own sign-in. Its own tools are off. If this bot has a computer it may use, it can use the bot's tools there, never on this PC; without one it can only talk. It answers only you.", { agent }),
  t('It uses your own {agent} plan, so it is not counted in this bot\'s cost or daily limit.', { agent }),
];

export interface BotOptions {
  brain: BrainKind | null;
  /** Which agent the `acp` brain is. Absent from an older app: none. */
  acpBrain?: string | null;
  /** The agents that can be a brain. Absent from an older app: none. */
  acpAgents?: AcpAgentChoice[];
  /** The saved agent's name, also when it is not listed. */
  acpLabel?: string | null;
  /** The bot's own provider. `null`: the default in Settings. */
  custom: BotProvider | null;
  /** The bot's own Go plan model. `null`: the default in Settings. Absent from an older app: the default. */
  goModel?: string | null;
  /** The bot's own Claude tier (sonnet, haiku, opus). `null`: the default in Settings. Absent from an older app: the default. */
  anthropicModel?: string | null;
  tools: ToolSwitches;
  /** `ask_when_risky` unless the owner chose otherwise. */
  level: BotLevel;
  sandboxOn: boolean;
  /** For an agent on this PC: the tools that can bring in outside text are on. Absent or false: files only. */
  pcOutsideTools?: boolean;
  instructions: string;
  versions: InstructionVersion[];
  /** The saved Always allow rules, oldest first. */
  alwaysAllow: AlwaysRule[];
  /** The limit on the sites the bot's web tools open. Absent from an older app: off. */
  siteLimit?: SiteLimit;
}

/** A chat as Markdown (the text, for the preview) and the one-time token that saves exactly that text. */
export interface BotExport {
  markdown: string;
  token: string;
}

export const INSTRUCTIONS_MAX = 4000;
/** Above this many characters the counter shows, so the limit is never a surprise. */
export const INSTRUCTIONS_COUNT_FROM = 3000;

export interface BotSettingsTransport {
  options(botId: string): Promise<BotOptions>;
  /** `null` goes back to the default brain. */
  setBrain(botId: string, brain: BrainKind | null): Promise<BotOptions>;
  /** Uses an agent in the bot's computer as its brain; `null` goes back to the default brain. */
  setAcpBrain(botId: string, agent: string | null): Promise<BotOptions>;
  /** Installs the agent in the computer. Rejects with a plain sentence. */
  setupAcpBrain(agent: string): Promise<void>;
  /** `null` goes back to the default provider in Settings. */
  setProvider(botId: string, custom: BotProvider | null): Promise<BotOptions>;
  /** The model this bot uses on the Go plan. `null` goes back to the default in Settings. */
  setGoModel(botId: string, model: string | null): Promise<BotOptions>;
  /** The Claude tier this bot uses on either Claude brain. `null` goes back to the default in Settings. */
  setClaudeModel(botId: string, model: string | null): Promise<BotOptions>;
  setTools(botId: string, tools: ToolSwitches): Promise<BotOptions>;
  /** For an agent on this PC: terminal, browser, screen and reading files in the bot's computer. */
  setPcOutsideTools(botId: string, on: boolean): Promise<BotOptions>;
  setLevel(botId: string, level: BotLevel): Promise<BotOptions>;
  /** Saves the limit on the sites the bot's web tools open. An invalid site rejects with a plain sentence and saves nothing. */
  setSites(botId: string, limit: SiteLimit): Promise<BotOptions>;
  /** Removes one saved Always allow rule; the next command of that class asks again. */
  removeAlways(botId: string, cls: string): Promise<BotOptions>;
  saveInstructions(botId: string, text: string): Promise<BotOptions>;
  restoreInstructions(botId: string, at: number): Promise<BotOptions>;
  rename(botId: string, name: string): Promise<void>;
  /** The name must be typed exactly; the engine checks it again. `deleteCompanion` frees its companion slot. */
  remove(botId: string, typedName: string, deleteCompanion?: boolean): Promise<void>;
  exportChat(botId: string): Promise<BotExport>;
  /** Writes the export behind `token` to `path` (what the save dialog returned). Resolves to the path written. */
  saveExport(token: string, path: string): Promise<string>;
}

export const tauriBotSettingsTransport: BotSettingsTransport = {
  options: (botId) => invoke<BotOptions>('potato_bot_options_get', { botId }),
  setBrain: (botId, brain) => invoke<BotOptions>('potato_bot_brain_set', { botId, brain }),
  setAcpBrain: (botId, agent) => invoke<BotOptions>('potato_bot_acp_brain_set', { botId, agent }),
  setupAcpBrain: (agent) => invoke<void>('potato_acp_brain_setup', { agent }),
  setProvider: (botId, custom) => invoke<BotOptions>('potato_bot_provider_set', { botId, custom }),
  setGoModel: (botId, model) => invoke<BotOptions>('potato_bot_go_model_set', { botId, model }),
  setClaudeModel: (botId, model) => invoke<BotOptions>('potato_bot_claude_model_set', { botId, model }),
  setTools: (botId, tools) => invoke<BotOptions>('potato_bot_tools_set', { botId, tools }),
  setPcOutsideTools: (botId, on) => invoke<BotOptions>('potato_bot_pc_outside_tools_set', { botId, on }),
  setLevel: (botId, level) => invoke<BotOptions>('potato_bot_level_set', { botId, level }),
  setSites: (botId, limit) => invoke<BotOptions>('potato_bot_sites_set', { botId, enabled: limit.enabled, sites: limit.sites }),
  removeAlways: (botId, cls) => invoke<BotOptions>('potato_bot_always_remove', { botId, class: cls }),
  saveInstructions: (botId, text) => invoke<BotOptions>('potato_bot_instructions_save', { botId, text }),
  restoreInstructions: (botId, at) => invoke<BotOptions>('potato_bot_instructions_restore', { botId, at }),
  rename: async (botId, name) => {
    await invoke('potato_bot_rename', { botId, name });
  },
  remove: async (botId, typedName, deleteCompanion = false) => {
    await invoke('potato_bot_delete', { botId, typedName, deleteCompanion });
  },
  exportChat: (botId) => invoke<BotExport>('potato_bot_export_markdown', { botId }),
  saveExport: chatExportSave,
};

// ---- copy and small rules -----------------------------------------------------------------------

/** The labels are read when asked, so a language change shows at once. */
export const BRAIN_CHOICE_LABEL: Record<BrainKind, string> = {
  deepseek: 'DeepSeek',
  go: 'OpenCode Go',
  get agents() {
    return t('Agent on this PC');
  },
  get custom() {
    return t('API provider (OpenAI-compatible)');
  },
  get acp() {
    return t('Agent in its computer');
  },
  get anthropic() {
    return t('Claude (API key)');
  },
  get anthropic_plan() {
    return t('Claude (my plan)');
  },
};

/** The choices of the Model row, in order. The first is the default; its label names the default brain. */
export function brainChoices(defaultBrain: BrainKind): { value: BrainKind | 'default'; label: string }[] {
  return [
    { value: 'default', label: t('Use the default ({brain})', { brain: BRAIN_CHOICE_LABEL[defaultBrain] }) },
    { value: 'deepseek', label: BRAIN_CHOICE_LABEL.deepseek },
    { value: 'go', label: BRAIN_CHOICE_LABEL.go },
    { value: 'anthropic', label: BRAIN_CHOICE_LABEL.anthropic },
    { value: 'anthropic_plan', label: BRAIN_CHOICE_LABEL.anthropic_plan },
    { value: 'custom', label: BRAIN_CHOICE_LABEL.custom },
    { value: 'agents', label: BRAIN_CHOICE_LABEL.agents },
  ];
}

// ---- the composer's model menu: the same choices and calls as the Advanced tab's Model row ----------

export interface ModelMenuItem {
  /** `default`, `deepseek`, `custom`, `chat:<id>`, `agents` (the terminal), `agent:<id>`, `go:<model>` or `amodel:<model>`. */
  id: string;
  label: string;
  hint?: string;
  group: string;
  disabled?: boolean;
}

/** "… in its computer" rows: only when that computer is on, or the bot already uses the agent. */
export function inComputerAgents(agents: AcpAgentChoice[] | undefined, computerOn: boolean, used?: string | null): AcpAgentChoice[] {
  return (agents ?? []).filter((a) => !a.onPc && (computerOn || a.id === used));
}

/** The brains and the Go models, as menu rows. A saved Go model the list does not know still gets its row. */
export function modelMenuItems(opts: BotOptions, defaultBrain: BrainKind, defaultGoModel = '', chats: ChatAgent[] = []): ModelMenuItem[] {
  const brain = t('Brain');
  const setup = t('Set it up in Advanced');
  const [use, deepseek, , claude, claudePlan, custom] = brainChoices(defaultBrain);
  const pc = pcGroup();
  const locked = (opts.acpAgents ?? []).filter((a) => a.onPc);
  const goId = opts.goModel ?? (defaultGoModel || GO_DEFAULT_MODEL);
  const goIds = GO_MODELS.some((m) => m.id === goId) ? GO_MODELS : [...GO_MODELS, { id: goId, label: goModelLabel(goId) }];
  return [
    { id: 'default', label: use.label, group: brain },
    { id: 'deepseek', label: deepseek.label, group: brain },
    { id: 'custom', label: custom.label, group: brain, hint: opts.custom ? undefined : setup, disabled: !opts.custom },
    ...inComputerAgents(opts.acpAgents, opts.sandboxOn, opts.brain === 'acp' ? opts.acpBrain : null).map((a) => ({ id: `agent:${a.id}`, label: t('{agent} in its computer', { agent: a.label }), group: brain, hint: a.setupDone ? undefined : setup, disabled: !a.setupDone })),
    { id: 'anthropic', label: claude.label, group: brain },
    { id: 'anthropic_plan', label: claudePlan.label, group: brain },
    { id: 'chatgpt', label: 'ChatGPT', group: brain, hint: t('Not yet'), disabled: true },
    // An agent that is a locked brain here is never also a chat agent (that chat would give it its own tools).
    ...chats
      .filter((c) => !locked.some((a) => a.id === c.id))
      .map((c) => ({ id: `chat:${c.id}`, label: c.label, group: pc, hint: c.missing ? t('Not found on this PC') : c.install ? t('Chat add-on not installed yet') : undefined, disabled: c.missing && !c.getUrl })),
    ...locked.map((a) => ({ id: `agent:${a.id}`, label: a.label, group: pc, hint: pcStateHint(a), disabled: !a.setupDone })),
    { id: 'agents', label: t('Open in a terminal'), group: pc },
    ...goIds.map((m) => ({ id: `go:${m.id}`, label: m.label, group: BRAIN_CHOICE_LABEL.go })),
  ];
}

/** The brain that answers: the bot's own, else the default in Settings. */
const effectiveBrain = (opts: BotOptions, defaultBrain: BrainKind): BrainKind => opts.brain ?? defaultBrain;

/** The checked row. "Use the default" stays checked while the bot follows Settings; the Go model is checked on the Go brain only.
 *  `choice`: where a bot on an agent of this PC talks (`readAgentChoice`). */
export function currentModelId(opts: BotOptions, defaultBrain: BrainKind, defaultGoModel = '', choice = 'tui'): string {
  if (opts.brain === null) return 'default';
  if (opts.brain === 'agents') return choice.startsWith('acp:') ? `chat:${choice.slice(4)}` : 'agents';
  if (opts.brain === 'go') return `go:${opts.goModel ?? (defaultGoModel || GO_DEFAULT_MODEL)}`;
  if (opts.brain === 'acp') return `agent:${opts.acpBrain ?? ''}`;
  return opts.brain;
}

/** The button's words: the Go model, the agent, or the brain's name. */
export function currentModelLabel(opts: BotOptions, defaultBrain: BrainKind, defaultGoModel = '', choice = 'tui', chats: ChatAgent[] = []): string {
  const brain = effectiveBrain(opts, defaultBrain);
  const chat = choice.startsWith('acp:') ? chats.find((c) => c.id === choice.slice(4)) : undefined;
  const name =
    brain === 'agents'
      ? chat
        ? t('{agent} on this PC', { agent: chat.label })
        : BRAIN_CHOICE_LABEL.agents
      : brain === 'go'
      ? goModelLabel(opts.goModel ?? (defaultGoModel || GO_DEFAULT_MODEL))
      : brain === 'acp'
        ? opts.acpAgents?.find((a) => a.id === opts.acpBrain)?.label ?? opts.acpLabel ?? BRAIN_CHOICE_LABEL.acp
        : BRAIN_CHOICE_LABEL[brain];
  // Following Settings reads "Default (DeepSeek)", so it never looks like the explicit DeepSeek row.
  return opts.brain === null ? t('Default ({brain})', { brain: name }) : name;
}

/** Said on `window` after the composer menu changes a bot, so an open Advanced tab reads its settings again. */
export const MODEL_CHANGED_EVENT = 'pm:potato-model-changed';

/** The agent's own models (Opus, Sonnet ...) when the bot's brain is an agent that is set up; else none. */
export function agentModelItems(opts: BotOptions, data: ModelChipData | null): { agent: string; items: ModelMenuItem[]; current: string | null } | null {
  const agent = opts.acpAgents?.find((a) => a.id === opts.acpBrain);
  // Only the bot's own agent brain: a saved model restarts the brain only then (set_acp_model), a default one would not take effect.
  if (opts.brain !== 'acp' || !agent?.setupDone || !data?.models || data.models.length < 2) return null;
  return { agent: agent.id, current: data.saved ?? data.current ?? null, items: data.models.map((m) => ({ id: `amodel:${m.value}`, label: m.name, group: t('{agent} models', { agent: agent.label }) })) };
}

/** Applies a row with the same calls as the Model row, in order; the first failure stops the rest. */
export async function pickModel(transport: BotSettingsTransport, botId: string, id: string): Promise<BotOptions> {
  if (id === 'default') return transport.setBrain(botId, null);
  if (id.startsWith('agent:')) return transport.setAcpBrain(botId, id.slice(6));
  if (id.startsWith('go:')) {
    const model = id.slice(3);
    // Always set the brain: the cached options may be stale, and the call is harmless when it is already Go.
    await transport.setBrain(botId, 'go');
    return transport.setGoModel(botId, model);
  }
  return transport.setBrain(botId, brainFromValue(id));
}

/** The Model row's value for a saved choice. */
export function brainValue(brain: BrainKind | null): BrainKind | 'default' {
  return brain ?? 'default';
}

/** The row's value back to what is saved: `default` is `null`. */
export function brainFromValue(value: string): BrainKind | null {
  return value === 'deepseek' || value === 'go' || value === 'agents' || value === 'custom' || value === 'anthropic' || value === 'anthropic_plan' ? value : null;
}

export const TOOL_ROWS: readonly { id: ToolName; label: string; line: string }[] = [
  { id: 'helpers', label: 'Local agents', line: 'Start local agents to do work on this computer. You still press Start.' },
  { id: 'computer', label: 'Computer', line: "Let the bot use its sandbox computer: the screen, a terminal, files and the wallpaper." },
  { id: 'web', label: 'Web reading', line: 'Let the bot open and read web pages in the sandbox, in its browser or as plain text.' },
];

/** The tool rows this bot can show: the computer row only when the sandbox Labs switch is on. */
export function toolRows(sandboxOn: boolean): typeof TOOL_ROWS {
  return TOOL_ROWS.filter((row) => row.id !== 'computer' || sandboxOn).map((row) => ({ ...row, label: t(row.label), line: t(row.line) }));
}

/** Typing the name is the only way to delete. Spaces at the ends do not count. */
export function nameTypedRight(typed: string, name: string): boolean {
  return name.trim() !== '' && typed.trim() === name.trim();
}

/** `Nov 1, 3:10 PM`: the date and the clock of one saved version. */
export function versionWhen(at: number): string {
  return new Date(at).toLocaleString(getLocale() === 'zh-TW' ? 'zh-TW' : 'en-US', { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
}

/** The first line of a version, cut to 80 characters: the row's preview. */
export function versionPreview(text: string): string {
  const first = text.split('\n').find((line) => line.trim() !== '') ?? '';
  return first.length > 80 ? `${first.slice(0, 79)}…` : first;
}

export const ADVANCED_COPY = localized({
  name: 'Name',
  nameLabel: 'Bot name',
  saveName: 'Save name',
  model: 'Model',
  modelLine: 'The brain that talks for this helper. The change applies from its next message.',
  instructions: 'Instructions',
  instructionsPlaceholder: 'Extra things this helper should always keep in mind.',
  saveInstructions: 'Save',
  saved: 'Saved.',
  restored: 'Restored.',
  inUse: 'In use',
  restore: 'Restore',
  show: 'Show',
  hide: 'Hide',
  history: 'History',
  noHistory: 'No saved versions yet.',
  instructionsLine: 'Takes effect the next time the helper starts. Every save keeps an older version.',
  tools: 'Tools',
  toolsLine: 'Turn off what this bot may do. A switch that is off refuses the tool at once.',
  bot: 'Bot',
  exportChat: 'Export chat',
  exporting: 'Saving…',
  exported: (path: string) => t('Saved the chat to {path}.', { path }),
  remove: 'Move to Recently deleted',
  removeTitle: (name: string) => t('Delete {name}?', { name }),
  removeLine: "Its chat and brain memory move to the removed folder. Tick the box below to delete its companion too, which frees one of the three companion slots.",
  alsoDeleteCompanion: 'Delete its companion too',
  alsoDeleteCompanionLine: 'Deletes the companion from the sidebar and the three-companion limit. Its home folder is kept.',
  typeToConfirm: (name: string) => t('Type {name} to confirm', { name }),
  cancel: 'Cancel',
  deleteNow: 'Delete',
  renamed: 'Name saved.',
});

// ---- the fake -----------------------------------------------------------------------------------

export interface FakeBotSettingsSeed {
  /** What each bot starts with. */
  options?: Partial<BotOptions>;
  /** Whether the sandbox Labs switch is on. */
  sandboxOn?: boolean;
  /** Makes the next call of this kind fail with this sentence. */
  fail?: Partial<Record<keyof BotSettingsTransport, string>>;
  /** What exportChat answers. */
  markdown?: string;
  /** The bot's name: a delete succeeds only when the typed name matches it. Default: `Nimbus`. */
  name?: string;
  /** The clock for saved versions (epoch milliseconds). */
  now?: () => number;
}

export interface FakeBotSettingsTransport extends BotSettingsTransport {
  readonly calls: { method: keyof BotSettingsTransport; args: unknown[] }[];
}

export function fakeBotSettingsTransport(seed: FakeBotSettingsSeed = {}): FakeBotSettingsTransport {
  const calls: FakeBotSettingsTransport['calls'] = [];
  let state: BotOptions = {
    brain: null,
    custom: null,
    tools: { helpers: true, computer: true, web: true },
    level: 'ask_when_risky',
    sandboxOn: seed.sandboxOn ?? true,
    instructions: '',
    versions: [],
    alwaysAllow: [],
    siteLimit: { enabled: false, sites: [] },
    ...seed.options,
  };
  const now = seed.now ?? (() => 1_700_000_000_000);
  const run = <T>(method: keyof BotSettingsTransport, args: unknown[], change: () => T): Promise<T> => {
    calls.push({ method, args });
    const message = seed.fail?.[method];
    if (message) return Promise.reject(new Error(message));
    try {
      return Promise.resolve(change());
    } catch (error) {
      return Promise.reject(error);
    }
  };
  const snapshot = (): BotOptions => ({ ...state, siteLimit: state.siteLimit ? { enabled: state.siteLimit.enabled, sites: [...state.siteLimit.sites] } : undefined, alwaysAllow: state.alwaysAllow.map((r) => ({ ...r })), custom: state.custom ? { ...state.custom } : null, tools: { ...state.tools }, versions: state.versions.map((v) => ({ ...v })) });
  const saveText = (text: string) => {
    const clean = text.trim();
    if (clean.length > INSTRUCTIONS_MAX) throw new Error(`Instructions can be ${INSTRUCTIONS_MAX} characters at most.`);
    if (clean === state.instructions) return;
    state.instructions = clean;
    const at = Math.max(now(), (state.versions[0]?.at ?? 0) + 1);
    state.versions = [{ at, text: clean }, ...state.versions];
  };
  return {
    calls,
    options: (botId) => run('options', [botId], snapshot),
    setBrain: (botId, brain) =>
      run('setBrain', [botId, brain], () => {
        state.brain = brain;
        return snapshot();
      }),
    setAcpBrain: (botId, agent) =>
      run('setAcpBrain', [botId, agent], () => {
        state.brain = agent ? 'acp' : null;
        state.acpBrain = agent;
        return snapshot();
      }),
    setupAcpBrain: (agent) =>
      run('setupAcpBrain', [agent], () => {
        state.acpAgents = (state.acpAgents ?? []).map((a) => (a.id === agent ? { ...a, setupDone: true } : a));
      }),
    setProvider: (botId, custom) =>
      run('setProvider', [botId, custom], () => {
        state.custom = custom;
        return snapshot();
      }),
    setGoModel: (botId, model) =>
      run('setGoModel', [botId, model], () => {
        state.goModel = model && model.trim() !== '' ? model.trim() : null;
        return snapshot();
      }),
    setClaudeModel: (botId, model) =>
      run('setClaudeModel', [botId, model], () => {
        state.anthropicModel = model && model.trim() !== '' ? model.trim() : null;
        return snapshot();
      }),
    setTools: (botId, tools) =>
      run('setTools', [botId, tools], () => {
        state.tools = { ...tools };
        return snapshot();
      }),
    setPcOutsideTools: (botId, on) =>
      run('setPcOutsideTools', [botId, on], () => {
        state.pcOutsideTools = on;
        return snapshot();
      }),
    setLevel: (botId, level) =>
      run('setLevel', [botId, level], () => {
        if (!BOT_LEVELS.includes(level)) throw new Error('That is not one of the levels.');
        state.level = level;
        return snapshot();
      }),
    setSites: (botId, limit) =>
      run('setSites', [botId, limit], () => {
        const sites: string[] = [];
        for (const raw of limit.sites) {
          const site = raw.trim().toLowerCase().replace(/^https?:\/\//, '').replace(/^\*\./, '').replace(/[/?#].*$/, '').replace(/\.$/, '');
          const plain = /^([a-z0-9]([a-z0-9-]*[a-z0-9])?\.)+[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(site) && !/^[0-9.]+$/.test(site);
          if (!plain) throw new Error('POTATO_SITE_INVALID: Type a site name like example.com.');
          if (!sites.includes(site)) sites.push(site);
        }
        state.siteLimit = { enabled: limit.enabled, sites };
        return snapshot();
      }),
    removeAlways: (botId, cls) =>
      run('removeAlways', [botId, cls], () => {
        state.alwaysAllow = state.alwaysAllow.filter((r) => r.class !== cls);
        return snapshot();
      }),
    saveInstructions: (botId, text) =>
      run('saveInstructions', [botId, text], () => {
        saveText(text);
        return snapshot();
      }),
    restoreInstructions: (botId, at) =>
      run('restoreInstructions', [botId, at], () => {
        const version = state.versions.find((v) => v.at === at);
        if (!version) throw new Error('That version of the instructions is gone.');
        saveText(version.text);
        return snapshot();
      }),
    rename: (botId, name) => run('rename', [botId, name], () => undefined),
    remove: (botId, typedName, deleteCompanion = false) =>
      run('remove', [botId, typedName, deleteCompanion], () => {
        if (!nameTypedRight(typedName, seed.name ?? 'Nimbus')) throw new Error("Type the bot's name exactly to delete it.");
      }),
    exportChat: (botId) => run('exportChat', [botId], () => ({ markdown: seed.markdown ?? '# Chat', token: 'tok-fake' })),
    saveExport: (token, path) => run('saveExport', [token, path], () => path),
  };
}
