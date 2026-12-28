// Settings > Potato Bot (spec section 5). It is shown only while Labs has Potato Bot on. The switch here is the kill
// switch (the same flag as General > Labs). Everything else is saved by Tauri commands in
// `<app data>/potato/settings.json`, never in the settings file the phone can patch. The DeepSeek key goes to the
// system keychain through the same key field as the other keys; this page only ever sees "set" and the last 4.
import { useState } from 'react';
import { t } from '../../../lib/i18n';
import { dollars, GET_KEY_URL, PERSONA_LABEL, plainError, tauriPotatoTransport, type PotatoTransport, type TalkPersona } from '../../../lib/potato';
import { tauriUsageTransport, type PotatoUsageTransport } from '../../../lib/potato-usage';
import { tauriMcpTransport, type McpTransport } from '../../../lib/potato-mcp';
import { secretsApi, type SecretsApi } from '../../../lib/secrets';
import { tauri } from '../../../lib/tauri';
import { ApiKeyField } from '../ApiKeyField';
import { NumberControl, Switch } from '../controls';
import type { RowDef, SettingsEnv } from '../model';
import { Btn, FieldSelect, Note, SettingBlock, SettingRow } from '../settings-ui';
import { LabsSwitch } from '../LabsSwitch';
import { makeSandboxRows } from '../sandbox/SandboxRows';
import { makePotatoVoiceRows } from './PotatoVoiceRows';
import { makeUpdateRows } from './UpdateRow';
import { makeThemeRows } from './ThemeRow';
import { makePotatoSubPageRows } from '../potato/PotatoSubPages';
import { RecentlyDeletedRow } from '../potato/RecentlyDeleted';
import { GoKeyField } from '../potato/GoKeyField';
import { usePotatoSettings } from '../potato/usePotatoSettings';
import { useComputerMode } from '../../../hooks/useComputerMode';
import { useNoSleep } from '../../../hooks/useNoSleep';
import { useComputerAutostart } from '../../../hooks/useComputerAutostart';

/** The limits of the daily limit, in cents ($0.05 to $20). Rust clamps again. */
export const MIN_LIMIT_CENTS = 5;
export const MAX_LIMIT_CENTS = 2000;
/** The limits of computer actions per bot per day. Rust clamps again. */
export const MIN_ACTIONS_PER_DAY = 10;
export const MAX_ACTIONS_PER_DAY = 20000;
export const DEFAULT_ACTIONS_PER_DAY = 3000;
const PERSONAS: TalkPersona[] = ['fish', 'potato', 'pro'];

/** Removing a key cannot be undone (it is pasted in again), so it is asked once. */
const confirmKeyRemove = (env: SettingsEnv, name: string) =>
  env.confirm({ title: t('Remove the {name} key?', { name }), body: t('The bot stops using it until you paste a key in again.'), confirmLabel: t('Remove') });

function KeyRow({ transport, api, env }: { transport: PotatoTransport; api: SecretsApi; env: SettingsEnv }) {
  const { settings } = usePotatoSettings(transport);
  const [checking, setChecking] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; text: string } | null>(null);
  const check = async () => {
    setChecking(true);
    setResult(null);
    try {
      setResult({ ok: true, text: t(await transport.checkKey()) });
    } catch (error) {
      setResult({ ok: false, text: plainError(error, t('Could not check the key.')) });
    } finally {
      setChecking(false);
    }
  };
  if (settings && settings.brain !== 'deepseek') {
    return <SettingRow label={t('DeepSeek key')} description={settings.brain === 'go' ? t('Not needed: this brain uses your OpenCode Go key.') : t('Not needed: this brain uses your own agents.')} />;
  }
  return (
    <SettingBlock label={t('DeepSeek key')} description={t('Kept in your system keychain. Only the last 4 characters are ever shown here, and the key never goes to the phone.')}>
      <ApiKeyField
        label={t('DeepSeek key')}
        name="deepseek_api_key"
        placeholder="sk-…"
        api={api}
        onSaved={() => {
          setResult(null);
          env.markSaved();
        }}
        onConfirmRemove={() => confirmKeyRemove(env, 'DeepSeek')}
        onFileChange={() => Promise.reject(new Error(t('Potato Bot keeps its key only in the system keychain, and this computer has none.')))}
      />
      <div className="st-key-check">
        <Btn disabled={checking} onClick={() => void check()}>
          {checking ? t('Checking…') : t('Check key')}
        </Btn>
        <Btn onClick={() => void Promise.resolve(tauri.openExternalUrl(GET_KEY_URL)).catch(() => {})}>{t('Get a key')}</Btn>
        {result && (
          <Note role={result.ok ? 'status' : 'alert'}>{result.text}</Note>
        )}
      </div>
    </SettingBlock>
  );
}

/** What a row shows until the settings are read: never the default values (they would look like the saved ones). */
function Pending({ failed, reload }: { failed: string | null; reload: () => void }) {
  return failed ? (
    <Btn small title={failed} onClick={reload}>
      {t('Could not load. Try again')}
    </Btn>
  ) : (
    <span className="pot-sub-loading" aria-busy="true">
      {t('Loading…')}
    </span>
  );
}

function PersonaRow({ transport, onSaved, setError }: { transport: PotatoTransport; onSaved: () => void; setError: (m: string | null) => void }) {
  const { settings, failed, reload, save } = usePotatoSettings(transport);
  return (
    <SettingRow label={t('Default persona')} description={t("The voice a new bot starts with. You can change a bot's voice any time in its chat.")}>
      {!settings ? <Pending failed={failed} reload={reload} /> : <FieldSelect
        aria-label={t('Default persona')}
        value={settings.defaultPersona ?? 'fish'}
        onChange={(e) => {
          setError(null);
          save({ defaultPersona: e.target.value as TalkPersona }).then(onSaved, (error) => setError(plainError(error, t('Could not save that.'))));
        }}
      >
        {PERSONAS.map((pack) => (
          <option key={pack} value={pack}>
            {PERSONA_LABEL[pack]}
          </option>
        ))}
      </FieldSelect>}
    </SettingRow>
  );
}

/** Dollars typed in the box, kept between $0.05 and $20 and to whole cents. */
export function limitCentsOf(dollarsTyped: number): number {
  return Math.min(MAX_LIMIT_CENTS, Math.max(MIN_LIMIT_CENTS, Math.round(dollarsTyped * 100)));
}

function LimitRow({ transport, onSaved, setError }: { transport: PotatoTransport; onSaved: () => void; setError: (m: string | null) => void }) {
  const { settings, failed, reload, save } = usePotatoSettings(transport);
  return (
    <SettingRow
      label={t('Daily limit')}
      description={t('The most one bot may spend in a day, on every chat. From {min} to {max}. At the limit it stops until tomorrow.', { min: dollars(MIN_LIMIT_CENTS), max: dollars(MAX_LIMIT_CENTS) })}
    >
      {!settings ? <Pending failed={failed} reload={reload} /> : <NumberControl
        aria-label={t('Daily limit in dollars')}
        value={settings.dailyLimitCents / 100}
        min={MIN_LIMIT_CENTS / 100}
        max={MAX_LIMIT_CENTS / 100}
        step={0.05}
        normalize={(n) => limitCentsOf(n) / 100}
        suffix={t('dollars a day')}
        disabled={settings.dailyLimitOff === true}
        onCommit={(next) => {
          setError(null);
          save({ dailyLimitCents: limitCentsOf(next) }).then(onSaved, (error) => setError(plainError(error, t('Could not save that.'))));
        }}
      />}
    </SettingRow>
  );
}

/** Actions typed in the box, whole numbers kept between 10 and 5000. */
export function actionsPerDayOf(typed: number): number {
  return Math.min(MAX_ACTIONS_PER_DAY, Math.max(MIN_ACTIONS_PER_DAY, Math.round(typed)));
}

function ActionsRow({ transport, onSaved, setError }: { transport: PotatoTransport; onSaved: () => void; setError: (m: string | null) => void }) {
  const { settings, failed, reload, save } = usePotatoSettings(transport);
  return (
    <SettingRow
      label={t('Computer actions per day')}
      description={t('How many times each bot can use its computer in a day. Every command, file read and screenshot counts. From {min} to {max}.', { min: MIN_ACTIONS_PER_DAY, max: MAX_ACTIONS_PER_DAY })}
    >
      {!settings ? <Pending failed={failed} reload={reload} /> : <NumberControl
        aria-label={t('Computer actions per day')}
        value={settings.sandboxActionsPerDay ?? DEFAULT_ACTIONS_PER_DAY}
        min={MIN_ACTIONS_PER_DAY}
        max={MAX_ACTIONS_PER_DAY}
        step={10}
        normalize={actionsPerDayOf}
        suffix={t('actions a day')}
        onCommit={(next) => {
          setError(null);
          save({ sandboxActionsPerDay: actionsPerDayOf(next) }).then(onSaved, (error) => setError(plainError(error, t('Could not save that.'))));
        }}
      />}
    </SettingRow>
  );
}

/** The plain note beside the No limit switch. */
export const NO_LIMIT_NOTE = "Spending won't stop by itself.";

function NoLimitRow({ transport, onSaved, setError }: { transport: PotatoTransport; onSaved: () => void; setError: (m: string | null) => void }) {
  const { settings, failed, reload, save } = usePotatoSettings(transport);
  const off = settings?.dailyLimitOff === true;
  return (
    <SettingRow label={t('No limit')} description={t(NO_LIMIT_NOTE)}>
      {!settings ? <Pending failed={failed} reload={reload} /> : <Switch
        label={t('No limit')}
        checked={off}
        onChange={(next) => {
          setError(null);
          save({ dailyLimitOff: next }).then(onSaved, (error) => setError(plainError(error, t('Could not save that.'))));
        }}
      />}
    </SettingRow>
  );
}

/** Computer mode's switch: the app window becomes the bot's computer (the saved switch; the app turns the screen on or off). */
function ComputerModeRow() {
  const computer = useComputerMode();
  const [error, setError] = useState<string | null>(null);
  return (
    <SettingRow label={t('Computer mode')} description={t("Full window. The screen is the bot's computer, and you control it with your mouse and keyboard.")}>
      <Switch
        label={t('Computer mode')}
        checked={computer.on}
        disabled={!computer.ready || computer.busy}
        onChange={(next) => {
          setError(null);
          computer.set(next).catch((failure) => setError(plainError(failure, t('Could not change computer mode.'))));
        }}
      />
      {error && <Note>{error}</Note>}
    </SettingRow>
  );
}

/** No sleep: keeps this PC and the bot's computer awake (the app holds Windows awake and the bot's computer up). */
function NoSleepRow() {
  const noSleep = useNoSleep();
  const [error, setError] = useState<string | null>(null);
  return (
    <SettingRow label={t('No sleep')} description={t("Keeps this PC and the bot's computer awake.")}>
      <Switch
        label={t('No sleep')}
        checked={noSleep.on}
        disabled={!noSleep.ready}
        onChange={(next) => {
          setError(null);
          noSleep.set({ on: next }).catch((failure) => setError(plainError(failure, t('Could not change no sleep.'))));
        }}
      />
      {error && <Note>{error}</Note>}
    </SettingRow>
  );
}

/** Start the bot computer when the app opens (the app starts the active computer in the background; nothing opens). */
function ComputerAutostartRow() {
  const autostart = useComputerAutostart();
  const [error, setError] = useState<string | null>(null);
  return (
    <SettingRow label={t('Start the bot computer when the app opens')} description={t("Starts the bot's computer in the background when Potato opens, if one is set up.")}>
      <Switch
        label={t('Start the bot computer when the app opens')}
        checked={autostart.on}
        disabled={!autostart.ready}
        onChange={(next) => {
          setError(null);
          autostart.set(next).catch((failure) => setError(plainError(failure, t('Could not change this setting.'))));
        }}
      />
      {error && <Note>{error}</Note>}
    </SettingRow>
  );
}

const KEYWORDS = 'potato fish bot chat friend brain deepseek opencode go agents persona limit budget cost';

export function makePotatoRows(transport: PotatoTransport = tauriPotatoTransport, api: SecretsApi = secretsApi, usage: PotatoUsageTransport = tauriUsageTransport, mcp: McpTransport = tauriMcpTransport): RowDef[] {
  const [models, usageRow, connectorsRow, mcpRow] = makePotatoSubPageRows(transport, usage, mcp);
  const rows: RowDef[] = [
    {
      id: 'potato-bot',
      label: t('Potato Bot'),
      hint: t('The on and off switch. Off stops every helper brain now and takes back any agent request.'),
      keywords: `${KEYWORDS} kill switch off on stop`,
      group: 'Potato Bot',
      render: (env) => (
        <LabsSwitch
          label={t('Potato Bot')}
          description={t('On: your helpers can chat and ask you to start agents. Off: every brain stops now and open agent requests are taken back. Turn it back on here.')}
          checked={env.settings.potato_bot_enabled ?? false}
          onChange={(value) => void env.patch({ potato_bot_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-computer-mode',
      label: t('Computer mode'),
      hint: t("The app becomes your bot's computer. You control it with your mouse and keyboard."),
      keywords: `${KEYWORDS} computer mode screen vm remote take over control full window`,
      group: 'Potato Bot',
      render: () => <ComputerModeRow />,
    },
    {
      id: 'potato-no-sleep',
      label: t('No sleep'),
      hint: t("Keeps this PC and the bot's computer awake."),
      keywords: `${KEYWORDS} no sleep awake keep awake display screen off idle`,
      group: 'Potato Bot',
      render: () => <NoSleepRow />,
    },
    {
      id: 'potato-computer-autostart',
      label: t('Start the bot computer when the app opens'),
      hint: t("Starts the bot's computer in the background when Potato opens, if one is set up."),
      keywords: `${KEYWORDS} start computer autostart open launch startup boot mint panacea`,
      group: 'Potato Bot',
      render: () => <ComputerAutostartRow />,
    },
    {
      id: 'potato-groups-labs',
      label: t('Teams'),
      hint: t('Make a team of 2 to 10 of your helpers and talk to them in one chat. Needs Potato Bot on too.'),
      keywords: `${KEYWORDS} groups group rooms chat labs early`,
      group: 'Labs',
      labs: { name: t('Teams'), about: t('Chat with 2 to 10 of your helpers in one team. Needs Potato Bot.') },
      render: (env) => (
        <LabsSwitch
          label={t('Teams')}
          description={t('On: you can make a team of 2 to 10 of your helpers. Off: teams are hidden and nothing in them runs. Needs Potato Bot on too.')}
          checked={env.settings.potato_groups_enabled ?? false}
          onChange={(value) => void env.patch({ potato_groups_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-duet-labs',
      label: t('New look'),
      hint: t('A calmer look for Potato Bot: paper colours, soft cards and face avatars. Off keeps the current look.'),
      keywords: `${KEYWORDS} new look design theme style duet avatar avatars labs early`,
      group: 'Labs',
      labs: { name: t('New look'), about: t('A calmer look for Potato Bot.') },
      render: (env) => (
        <LabsSwitch
          label={t('New look')}
          description={t('On: Potato Bot uses paper colours, soft cards and face avatars. Off: the current look. Follows your light or dark setting.')}
          checked={env.settings.potato_duet_enabled ?? false}
          onChange={(value) => void env.patch({ potato_duet_enabled: value })}
        />
      ),
    },
    {
      id: 'potato-pc-agents-labs',
      label: t('Agents on this PC'),
      hint: t('Let a bot talk through an agent installed on this PC, with your own sign-in.'),
      keywords: `${KEYWORDS} agent agents this pc computer own plan labs early`,
      group: 'Labs',
      labs: { name: t('Agents on this PC'), about: t('An agent on your PC as a bot\'s model.') },
      render: (env) => (
        <LabsSwitch
          label={t('Agents on this PC')}
          description={t("On: an agent found on this PC can be picked in a bot's model menu. Its own tools are off. It can use only the bot's tools, in the bot's own computer, or just talk if the bot has none. It answers only you.")}
          checked={env.settings.potato_pc_agents_enabled ?? false}
          onChange={(value) => void env.patch({ potato_pc_agents_enabled: value })}
        />
      ),
    },
    models,
    {
      id: 'potato-recently-deleted',
      label: t('Recently deleted'),
      hint: t('Notes, routines, groups and bots you deleted in the last 7 days. Bring them back here.'),
      keywords: 'potato recently deleted trash undo restore bring back bin 7 days delete',
      group: 'Potato Bot',
      render: () => <RecentlyDeletedRow />,
    },
    {
      id: 'potato-key',
      label: t('DeepSeek key'),
      hint: t('The secret code Potato Bot uses with DeepSeek, an AI service. No code yet? Use Get a key. Check key sends one tiny message to see that it works.'),
      keywords: `${KEYWORDS} api key check test keychain`,
      group: 'Potato Bot',
      render: (env) => <KeyRow transport={transport} api={api} env={env} />,
    },
    {
      id: 'potato-go-key',
      label: t('OpenCode Go key'),
      hint: t('The key for your OpenCode Go plan. Pick OpenCode Go as the brain, then choose its model on Models and fallbacks.'),
      keywords: `${KEYWORDS} opencode go api key plan models glm kimi deepseek keychain`,
      group: 'Potato Bot',
      render: (env) => (
        <SettingBlock label={t('OpenCode Go key')} description={t('Kept in your system keychain. Only the last 4 characters are ever shown here, and the key never goes to the phone, a chat, an export or a log. Without one, the sign-in OpenCode already has on this computer is used.')}>
          <GoKeyField transport={transport} api={api} onSaved={env.markSaved} onConfirmRemove={() => confirmKeyRemove(env, 'OpenCode Go')} />
        </SettingBlock>
      ),
    },
    {
      id: 'potato-persona',
      label: t('Default persona'),
      hint: t('The voice a new bot starts with, Fish or Potato.'),
      keywords: KEYWORDS,
      group: 'Potato Bot',
      render: (env) => <PersonaRow transport={transport} onSaved={env.markSaved} setError={env.setError} />,
    },
    {
      id: 'potato-limit',
      label: t('Daily limit'),
      hint: t('The most one bot may spend in a day, and how many computer actions it may take. From $0.05 to $20, or No limit.'),
      keywords: `${KEYWORDS} dollars money spend no limit unlimited computer actions sandbox`,
      group: 'Potato Bot',
      render: (env) => (
        <>
          <LimitRow transport={transport} onSaved={env.markSaved} setError={env.setError} />
          <NoLimitRow transport={transport} onSaved={env.markSaved} setError={env.setError} />
          <ActionsRow transport={transport} onSaved={env.markSaved} setError={env.setError} />
        </>
      ),
    },
    connectorsRow,
    mcpRow,
    usageRow,
  ];
  // The common choices come first (brain, key, voice, limits), the computer's switches after, Labs last so the group is not split.
  const order = ['potato-bot', 'potato-models', 'potato-key', 'potato-go-key', 'potato-persona', 'potato-limit', 'potato-computer-mode', 'potato-no-sleep', 'potato-computer-autostart', 'potato-connectors', 'potato-mcp', 'potato-usage', 'potato-recently-deleted', 'potato-groups-labs', 'potato-duet-labs', 'potato-pc-agents-labs'];
  return order.map((id) => rows.find((row) => row.id === id)!);
}

/** Potato Bot's rows, then the sandbox's (its switch is in General > Labs; its other rows show only while that is on). */
export const potatoRows: RowDef[] = [...makePotatoRows(), ...makeThemeRows(), ...makePotatoVoiceRows(), ...makeSandboxRows(), ...makeUpdateRows()];
