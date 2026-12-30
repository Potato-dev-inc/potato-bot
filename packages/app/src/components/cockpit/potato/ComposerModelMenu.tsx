// The model button in the helper chat's message box: the brain and its model, changed without leaving the chat. It makes
// the same calls as the Advanced tab's Model row (`pickModel`), and when the brain is an agent that is set up it adds that
// agent's own models (the ones the chat chip offers; a pick is saved with `potato_bot_acp_model_set`). Nothing is shown
// until the choices are read, so a failed read never blocks the box.
import { useCallback, useEffect, useId, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { plainError } from '../../../lib/potato';
import { tauriPotatoTransport, type BrainKind, type PotatoTransport } from '../../../lib/potato';
import { brainWords, type BrainWords } from '../../../lib/potato-brains';
import { AGENT_CHOICE_EVENT, askAgentStart, readAgentChoice, restoreAgentChoice, takeAgentStart } from '../../../lib/potato-agent-choice';
import { loadChatAgents, requestAgentChat, stopOldAgents, type ChatAgent } from '../../../lib/potato-agent-chat';
import { tauriClaudePlanApi, type ClaudePlanApi } from '../../../lib/potato-claude';
import { tauriAcpChatApi, type AcpChatApi, type ModelChipData } from '../../../lib/acpChat';
import {
  agentModelItems,
  currentModelId,
  currentModelLabel,
  MODEL_CHANGED_EVENT,
  modelMenuItems,
  pcGroup,
  pcGroupNote,
  pickModel,
  tauriBotSettingsTransport,
  type BotOptions,
  type BotSettingsTransport,
  type ModelMenuItem,
} from '../../../lib/potato-botsettings';

export interface ComposerModelMenuProps {
  botId: string;
  /** The default brain and Go model in Settings. */
  defaultBrain: BrainKind;
  defaultGoModel: string;
  transport?: BotSettingsTransport;
  /** For the states next to each brain (the welcome's). */
  potato?: Pick<PotatoTransport, 'state' | 'goPlanState'>;
  claudeApi?: ClaudePlanApi;
  /** The agent's models (the chat chip's data). Tests pass a fake. */
  acpApi?: Pick<AcpChatApi, 'models' | 'saveBotModel'>;
  /** Anything that changes when the page reads the bot again (the bot itself): the choices are read again, so the button never goes stale. */
  refresh?: unknown;
  /** The bot is answering: a pick would stop the answer, so the button waits. */
  busy?: boolean;
  onChanged: () => void;
  onNotify: (text: string) => void;
  onOpenSettings?: () => void;
  /** Where the list opens: above the button (the message box) or below it (a header). */
  placement?: 'up' | 'down';
}

export function ComposerModelMenu({ botId, defaultBrain, defaultGoModel, transport = tauriBotSettingsTransport, potato = tauriPotatoTransport, claudeApi = tauriClaudePlanApi, acpApi = tauriAcpChatApi, refresh, busy, onChanged, onNotify, onOpenSettings, placement = 'up' }: ComposerModelMenuProps) {
  const [opts, setOpts] = useState<BotOptions | null>(null);
  const [models, setModels] = useState<ModelChipData | null>(null);
  const [open, setOpen] = useState(false);
  const [words, setWords] = useState<BrainWords>({});
  useEffect(() => {
    if (!open) return;
    let live = true;
    void brainWords(potato, claudeApi).then((w) => live && setWords(w));
    return () => {
      live = false;
    };
  }, [open, potato, claudeApi]);
  const [active, setActive] = useState(0);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const rows = useRef<(HTMLButtonElement | null)[]>([]);
  const search = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState('');
  // Focus is in the search box until Arrow Down moves it into the list.
  const [inList, setInList] = useState(false);
  const listId = useId();

  const load = useCallback(() => {
    let live = true;
    transport
      .options(botId)
      .then((o) => live && setOpts(o))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [transport, botId]);
  useEffect(() => load(), [load, refresh]);
  // Any change of this bot's model, from anywhere (the Advanced tab, the placeholder's menu, this menu): read again.
  useEffect(() => {
    let stop = () => {};
    const again = (e: Event) => {
      if ((e as CustomEvent<string>).detail !== botId) return;
      stop();
      stop = load();
    };
    window.addEventListener(MODEL_CHANGED_EVENT, again);
    return () => {
      window.removeEventListener(MODEL_CHANGED_EVENT, again);
      stop();
    };
  }, [botId, load]);
  useEffect(() => {
    if (open) return load();
  }, [open, load]);

  // Where a bot on an agent of this PC talks (a chat, or the terminal), and the chat agents to list. Reading them starts nothing.
  const [choice, setChoice] = useState(() => readAgentChoice(botId));
  const [chats, setChats] = useState<ChatAgent[]>([]);
  useEffect(() => {
    const again = () => setChoice(readAgentChoice(botId));
    again();
    window.addEventListener(AGENT_CHOICE_EVENT, again);
    return () => window.removeEventListener(AGENT_CHOICE_EVENT, again);
  }, [botId]);
  const onChat = choice.startsWith('acp:');
  useEffect(() => {
    if (!open && !onChat) return;
    let live = true;
    loadChatAgents().then((list) => live && setChats(list)).catch(() => {});
    return () => {
      live = false;
    };
  }, [open, onChat]);

  // The agent's own models, only while the brain is an agent that is set up.
  const agentId = opts && opts.acpAgents?.find((a) => a.id === opts.acpBrain && a.setupDone)?.id;
  const acpOn = opts?.brain === 'acp';
  useEffect(() => {
    setModels(null);
    if (!acpOn || !agentId || !acpApi.models) return;
    let live = true;
    acpApi.models(agentId, null, botId).then((d) => live && setModels(d)).catch(() => {});
    return () => {
      live = false;
    };
  }, [acpOn, agentId, acpApi, botId, refresh]);

  useEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('pointerdown', away);
    return () => document.removeEventListener('pointerdown', away);
  }, [open]);

  // Focus: the search box on open; the active row once the person goes down into the list (one row is tabbable at a time).
  useEffect(() => {
    if (!open) return;
    if (inList) rows.current[active]?.focus();
    else search.current?.focus();
  }, [open, active, inList]);
  useEffect(() => {
    if (!busy) return;
    setOpen(false);
  }, [busy]);

  // The list is short and long: it opens showing the row that is ticked.
  useEffect(() => {
    if (open) root.current?.querySelector('[role="menuitemradio"][aria-checked="true"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [open, opts]);
  if (!opts) return null;
  const agentModels = agentModelItems(opts, models);
  const items: ModelMenuItem[] = [...modelMenuItems(opts, defaultBrain, defaultGoModel, chats), ...(agentModels?.items ?? [])].map((i) => {
    const word = words[(i.id.startsWith('go:') ? 'go' : i.id) as BrainKind];
    return word && !i.hint ? { ...i, hint: word } : i;
  });
  const checked = (id: string) => (id.startsWith('amodel:') ? id === `amodel:${agentModels?.current}` : id === currentModelId(opts, defaultBrain, defaultGoModel, choice));
  const needle = query.trim().toLowerCase();
  const shown = needle ? items.filter((i) => `${i.label}
${i.hint ?? ''}`.toLowerCase().includes(needle)) : items;
  const currentName = agentModels?.items.find((i) => checked(i.id))?.label;
  const brainName = currentModelLabel(opts, defaultBrain, defaultGoModel, choice, chats);
  const label = currentName ? `${brainName} · ${currentName}` : brainName;

  // Closing by a pick or Esc gives the focus back to the button.
  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };

  const choose = async (item: ModelMenuItem) => {
    // Nothing to set up for these: the row's own words say why.
    if (item.id === 'chatgpt' || (item.disabled && item.group === pcGroup())) return;
    if (item.disabled) {
      close();
      onOpenSettings?.();
      return;
    }
    close();
    // The page asks first; nothing is saved or started here.
    if (item.id.startsWith('chat:')) {
      requestAgentChat(botId, item.id.slice(5));
      return;
    }
    let asked = false;
    try {
      if (item.id.startsWith('amodel:') && agentModels) {
        if (!acpApi.saveBotModel) return;
        await acpApi.saveBotModel(botId, agentModels.agent, item.id.slice(7));
        setModels((d) => (d ? { ...d, saved: item.id.slice(7) } : d));
      } else {
        // Asked before the save: the page may see the new brain before this call returns.
        asked = item.id === 'agents' || (item.id === 'default' && defaultBrain === 'agents');
        if (asked) askAgentStart(botId, opts?.brain ?? null, item.id === 'agents');
        // An agent of this PC is asked for its version before it is saved, which takes a moment.
        const pc = opts?.acpAgents?.find((a) => `agent:${a.id}` === item.id && a.onPc);
        if (pc) onNotify(t('Checking {program}…', { program: pc.label }));
        setOpts(await pickModel(transport, botId, item.id));
        if (!asked && (opts?.brain ?? defaultBrain) === 'agents') stopOldAgents(botId, null, readAgentChoice(botId) === 'tui');
        if (pc) onNotify(t('{program} is ready.', { program: pc.label }));
      }
      window.dispatchEvent(new CustomEvent(MODEL_CHANGED_EVENT, { detail: botId }));
      onChanged();
    } catch (cause) {
      takeAgentStart(botId); // the pick did not happen
      if (asked) restoreAgentChoice(botId);
      onNotify(plainError(cause, t('Could not change the model.')));
      load();
    }
  };

  const openMenu = () => {
    setQuery('');
    setInList(false);
    setActive(0);
    setOpen(true);
  };
  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape' && open) {
      e.preventDefault();
      // The first Esc clears the search, the next one closes.
      if (query !== '') {
        setQuery('');
        setInList(false);
        setActive(0);
      } else close();
    } else if (e.key === 'Tab' && open) {
      // Tab closes the menu and keeps the focus on the button.
      e.preventDefault();
      close();
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (!open) openMenu();
      else if (!inList) {
        if (e.key === 'ArrowDown' && shown.length > 0) {
          setActive(0);
          setInList(true);
        }
      } else if (e.key === 'ArrowUp' && active === 0) setInList(false);
      else setActive((a) => Math.max(0, Math.min(shown.length - 1, a + (e.key === 'ArrowDown' ? 1 : -1))));
    } else if ((e.key === 'Home' || e.key === 'End') && open && inList) {
      e.preventDefault();
      setActive(e.key === 'Home' ? 0 : shown.length - 1);
    } else if (e.key === 'Enter' && open && !inList && shown[0]) {
      e.preventDefault();
      void choose(shown[0]);
    }
  };

  const groups = shown.reduce<{ name: string; rows: { item: ModelMenuItem; i: number }[] }[]>((all, item, i) => {
    const last = all[all.length - 1];
    if (last?.name === item.group) last.rows.push({ item, i });
    else all.push({ name: item.group, rows: [{ item, i }] });
    return all;
  }, []);
  return (
    <div className="ck-potato-model" ref={root} onKeyDown={onKey}>
      <button
        ref={trigger}
        type="button"
        className="ck-potato-model-btn"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        title={busy ? t('Wait for it to finish') : t('Change model')}
        aria-label={t('Change model')}
        disabled={busy}
        onClick={() => (open ? close() : openMenu())}
      >
        <span className="ck-potato-model-name">{label}</span>
        <svg viewBox="0 0 16 16" width="12" height="12" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M4 6.5l4 4 4-4" />
        </svg>
      </button>
      {open && (
        <div className={placement === 'down' ? 'ck-potato-model-menu ck-potato-model-menu--down' : 'ck-potato-model-menu'}>
          <input
            ref={search}
            type="text"
            className="ck-potato-model-search"
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-label={t('Search models')}
            placeholder={t('Search models')}
            autoComplete="off"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
              setInList(false);
            }}
          />
          {shown.length === 0 && <p className="ck-potato-model-empty">{t('No models found')}</p>}
          <div className="ck-potato-model-list" id={listId} role="menu" aria-label={t('Model')} hidden={shown.length === 0}>
          {groups.map((g) => (
            <div key={g.name} role="group" aria-label={g.name}>
              <div className="ck-potato-model-group" aria-hidden="true">
                {g.name}
              </div>
              {g.name === pcGroup() && <p className="ck-potato-model-empty">{pcGroupNote()}</p>}
              {g.rows.map(({ item, i }) => {
                const on = checked(item.id);
                return (
                  <button
                    key={item.id}
                    ref={(el) => {
                      rows.current[i] = el;
                    }}
                    type="button"
                    role="menuitemradio"
                    aria-checked={on}
                    aria-disabled={item.disabled || undefined}
                    tabIndex={i === active ? 0 : -1}
                    className={i === active ? 'ck-potato-model-row ck-potato-model-row--active' : 'ck-potato-model-row'}
                    onMouseEnter={() => !inList && setActive(i)}
                    onClick={() => void choose(item)}
                  >
                    <span className="ck-potato-model-rowname">{item.label}</span>
                    {on && (
                      <svg className="ck-potato-model-check" viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                        <path d="M3.5 8.5l3 3 6-7" />
                      </svg>
                    )}
                    {/* after the check: the hint takes a whole line, and before it the check would fall to a line of its own */}
                    {item.hint && <span className="ck-potato-model-hint">{item.hint}</span>}
                  </button>
                );
              })}
            </div>
          ))}
          </div>
        </div>
      )}
    </div>
  );
}
