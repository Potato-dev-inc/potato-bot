// Settings > Phone > "Sign in with Discord". The Cloudflare token and the Discord secret live only in this component's
// state while you type, are sent once, and are cleared after use. Neither is ever shown back or logged.
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { t } from '../../lib/i18n';
import { tauri } from '../../lib/tauri';
import { makePhoneApi, phoneErrorText, type DiscordApi, type DiscordSetupArgs, type DiscordSetupResult, type DiscordStatus } from '../../lib/phone-api';
import { ConfirmSheet } from './controls';
import { Btn, FieldInput, FieldLabel, Note, SettingBlock } from './settings-ui';

const tauriApi: DiscordApi = makePhoneApi((command, args) => invoke(command, args));
export const DISCORD_POLL_MS = 3000;
const DISCORD_PORTAL_URL = 'https://discord.com/developers/applications';
export const CONNECT_POLL_MS = 1000;
export const CLAIM_WAIT_MS = 5 * 60_000;

/** Every sentence of the card, in one place so the zh-TW dictionary can be checked against it. */
export const DISCORD_COPY = {
  title: 'Sign in with Discord',
  intro: 'Sign in on your phone with your Discord account instead of a code. Only you can sign in.',
  tokenLabel: 'Cloudflare API token',
  tokenHint: 'Make one with the "Edit Cloudflare Workers" template. It is used once and never shown again.',
  connect: 'Connect Cloudflare',
  connectHint: 'Your browser opens. Sign in to Cloudflare and press Allow. Potato Bot does the rest.',
  connectedAs: 'Connected as',
  reconnect: 'Connect again',
  cancel: 'Cancel',
  stageTools: 'Getting Cloudflare tools…',
  stageBrowser: 'Waiting for you to press Allow in the browser…',
  stageSetup: 'Setting up…',
  useToken: 'Use an API token instead',
  openPortal: 'Open Discord Developer Portal',
  setUp: 'Set up',
  working: 'Working…',
  needToken: 'Press Connect Cloudflare first, or paste an API token.',
  needDiscord: 'Fill in the Discord Client ID and Client Secret first.',
  pickAccount: 'Which Cloudflare account?',
  useAccount: 'Use this account',
  redirectLabel: 'Redirect address',
  copy: 'Copy',
  copied: 'Copied',
  stepsTitle: 'Next, in the Discord Developer Portal:',
  step1: 'Open your app, then OAuth2, then Redirects.',
  step2: 'Press Add Redirect and paste the address above.',
  step3: 'Press Save.',
  clientIdLabel: 'Discord Client ID',
  clientSecretLabel: 'Discord Client Secret',
  discordNote: 'They go straight to your own Cloudflare Worker. The secret is never shown again.',
  saveDiscord: 'Save Discord app',
  saved: 'Saved',
  claim: 'Claim with my Discord',
  ownerClaimed: 'Owner: claimed',
  changeOwner: 'Change owner',
  changeOwnerTitle: 'Change the owner?',
  changeOwnerBody: 'The next person to sign in with Discord becomes the owner. Use this only if you want to switch accounts.',
  changeOwnerConfirm: 'Change owner',
  workerUp: 'Worker up',
  linkRegistered: 'Link registered',
  ownerClaimedFact: 'Owner claimed',
  yes: 'yes',
  no: 'no',
  keysMismatch: 'The saved keys do not match the Worker. Press Set up again.',
  loadFailed: 'Could not read the Discord sign-in status.',
  failed: 'That did not work.',
  statusLabel: 'Discord sign-in status',
  step1Title: 'Connect Cloudflare',
  step2Title: 'Set up the Worker (automatic)',
  step3Title: 'Add the Redirect address in Discord',
  step4Title: 'Save your Discord app keys',
  step5Title: 'Claim this PC with your Discord',
  stateDone: 'Done',
  stateNext: 'Next',
  stateLater: 'Later',
  workerLabel: 'Worker address',
  laterSetUp: 'Available after Set up.',
  laterClaim: 'Available after step 4.',
  tryAgain: 'Try again',
  claimWaiting: 'Finish in the browser window that just opened. This updates by itself.',
} as const;

const c = (k: keyof typeof DISCORD_COPY): string => t(DISCORD_COPY[k]);

/** A backend sentence (`CODE: Sentence.`) is shown as it is; anything else (a script error, nothing at all) gets the plain fallback. */
const errorLine = (e: unknown, fallback: string): string => (e instanceof Error && !/^[A-Z][A-Z0-9_]{2,}:/.test(e.message) ? t(fallback) : phoneErrorText(e, t(fallback)));

type StepState = 'done' | 'next' | 'later';

/** One numbered step of the guide: a number, a title, where it stands (Done / Next / Later), and its body. */
function Step({ n, title, state, children }: { n: number; title: string; state: StepState; children?: ReactNode }) {
  return (
    <li className="st-step" data-state={state} aria-current={state === 'next' ? 'step' : undefined}>
      <span className="st-step-n" aria-hidden="true">
        {state === 'done' ? '✓' : n}
      </span>
      <div className="st-step-body">
        <div className="st-step-head">
          <strong>{`${n}. ${title}`}</strong>
          <span className="st-step-state">{c(state === 'done' ? 'stateDone' : state === 'next' ? 'stateNext' : 'stateLater')}</span>
        </div>
        {children}
      </div>
    </li>
  );
}

type Pending = { discord: boolean; connected: boolean; accounts: Array<{ id: string; name: string }> };

export function DiscordLoginCard({ api = tauriApi }: { api?: DiscordApi }) {
  const [status, setStatus] = useState<DiscordStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [token, setToken] = useState('');
  const [clientId, setClientId] = useState('');
  const [clientSecret, setClientSecret] = useState('');
  const [pending, setPending] = useState<Pending | null>(null);
  const [accountId, setAccountId] = useState('');
  const [busy, setBusy] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [saved, setSaved] = useState(false);
  const [copied, setCopied] = useState<'redirect' | 'worker' | null>(null);
  const [askOwner, setAskOwner] = useState(false);
  const [claiming, setClaiming] = useState(false);
  const alive = useRef(true);

  const refresh = useCallback(async () => {
    try {
      const next = await api.discordStatus();
      if (!alive.current) return;
      setStatus(next);
      setLoadFailed(false);
    } catch (e) {
      if (!alive.current) return;
      setLoadFailed(true);
      setError(errorLine(e, DISCORD_COPY.loadFailed));
    }
  }, [api]);

  useEffect(() => {
    alive.current = true;
    void refresh();
    return () => {
      alive.current = false;
    };
  }, [refresh]);

  // Fill the Client ID from the saved one once.
  const savedClientId = status?.clientId ?? '';
  useEffect(() => {
    setClientId((cur) => cur || savedClientId);
  }, [savedClientId]);

  // Light poll, only while the Worker link is being registered, or while a claim is open in the browser.
  const registering = status?.link === 'registering';
  const waitingClaim = claiming && !status?.ownerClaimed;
  useEffect(() => {
    if (!registering && !waitingClaim && !connecting) return;
    const id = setInterval(() => void refresh(), connecting ? CONNECT_POLL_MS : DISCORD_POLL_MS);
    // Each poll asks the Worker: a claim left unfinished stops being watched (pressing Claim again restarts it).
    const giveUp = waitingClaim ? setTimeout(() => setClaiming(false), CLAIM_WAIT_MS) : undefined;
    return () => {
      clearInterval(id);
      clearTimeout(giveUp);
    };
  }, [registering, waitingClaim, connecting, refresh]);
  useEffect(() => {
    if (status?.ownerClaimed) setClaiming(false);
  }, [status?.ownerClaimed]);

  const act = async (action: () => Promise<void>) => {
    setError(null);
    setBusy(true);
    try {
      await action();
    } catch (e) {
      if (alive.current) setError(errorLine(e, DISCORD_COPY.failed));
    } finally {
      if (alive.current) setBusy(false);
      await refresh();
    }
  };

  /** With no pasted token, the Cloudflare connection is used (the PC keeps it; the page never sees it). */
  const setup = (discord: boolean, chosen?: string) => {
    if (!token.trim() && !status?.accountName && !pending?.connected) return setError(c('needToken'));
    if (discord && (!clientId.trim() || !clientSecret)) return setError(c('needDiscord'));
    const args: DiscordSetupArgs = {};
    if (token.trim()) args.token = token.trim();
    if (chosen) args.accountId = chosen;
    if (discord) {
      args.clientId = clientId.trim();
      args.clientSecret = clientSecret;
    }
    setSaved(false);
    void act(async () => finish(await api.discordSetup(args), discord));
  };

  const finish = (out: DiscordSetupResult, discord: boolean, connected = !token.trim()) => {
    if (!alive.current) return;
    if (out.status === 'pick_account') {
      setPending({ discord, connected, accounts: out.accounts });
      setAccountId(out.accounts[0]?.id ?? '');
      return;
    }
    setPending(null);
    setToken('');
    if (discord) {
      setClientSecret('');
      setSaved(true);
    }
  };

  // One button: tools, browser sign-in, then Set up by itself.
  const connect = () => {
    setSaved(false);
    setConnecting(true);
    void act(async () => finish(await api.discordConnect(), false, true)).finally(() => alive.current && setConnecting(false));
  };
  const cancelConnect = () => void api.discordConnectCancel().catch(() => undefined);

  const copy = async (which: 'redirect' | 'worker', text: string | null | undefined) => {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopied(which);
    } catch {
      setError(c('failed'));
    }
  };

  const yn = (on: boolean) => (on ? c('yes') : c('no'));
  const linkText = status?.link === 'linked' ? c('yes') : status?.link === 'failed' ? `${c('no')}${status.linkProblem ? ` (${status.linkProblem})` : ''}` : status?.link === 'registering' ? c('working') : c('no');

  // Where each step stands. The first one not done is "Next"; steps after it are "Later".
  const done = [!!status?.accountName || !!status?.workerUp || token.trim() !== '', !!status?.workerUp, !!status?.discordSaved, !!status?.discordSaved, !!status?.ownerClaimed];
  const firstOpen = done.indexOf(false);
  const stateOf = (i: number): StepState => (done[i] ? 'done' : i === firstOpen ? 'next' : 'later');
  const haveWorker = !!status?.redirectUrl;
  const copyRow = (which: 'redirect' | 'worker', label: keyof typeof DISCORD_COPY, value: string) => (
    <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
      <FieldInput aria-label={c(label)} readOnly value={value} onFocus={(e) => e.currentTarget.select()} />
      <Btn aria-label={`${c('copy')}: ${c(label)}`} onClick={() => void copy(which, value)}>
        {copied === which ? DISCORD_COPY.copied : DISCORD_COPY.copy}
      </Btn>
    </div>
  );

  return (
    <>
      {askOwner && (
        <ConfirmSheet
          title={c('changeOwnerTitle')}
          body={c('changeOwnerBody')}
          confirmLabel={c('changeOwnerConfirm')}
          onCancel={() => setAskOwner(false)}
          onConfirm={() => {
            setAskOwner(false);
            void act(() => api.discordOwnerReset());
          }}
        />
      )}
      <SettingBlock label={DISCORD_COPY.title} description={DISCORD_COPY.intro}>
        <ol className="st-steps" aria-label={c('title')} aria-busy={status === null && !loadFailed}>
          <Step n={1} title={c('step1Title')} state={stateOf(0)}>
            {connecting ? (
              <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                <Note role="status">{c(status?.connectStage === 'browser' ? 'stageBrowser' : status?.connectStage === 'setup' ? 'stageSetup' : 'stageTools')}</Note>
                <Btn small onClick={cancelConnect}>
                  {DISCORD_COPY.cancel}
                </Btn>
              </div>
            ) : (
              <>
                <div>
                  <Btn primary={!done[0]} disabled={busy} onClick={connect}>
                    {status?.accountName ? DISCORD_COPY.reconnect : DISCORD_COPY.connect}
                  </Btn>
                </div>
                {status?.accountName ? (
                  <p className="st-note">
                    {c('connectedAs')} <strong>{status.accountName}</strong>
                  </p>
                ) : (
                  <p className="st-note">{c('connectHint')}</p>
                )}
              </>
            )}
            <details>
              <summary className="st-note" style={{ cursor: 'pointer' }}>
                {c('useToken')}
              </summary>
              <FieldInput aria-label={c('tokenLabel')} type="password" autoComplete="off" disabled={busy} value={token} onChange={(e) => setToken(e.target.value)} />
              <p className="st-note">{c('tokenHint')}</p>
            </details>
          </Step>

          <Step n={2} title={c('step2Title')} state={stateOf(1)}>
            <div>
              <Btn primary={!done[1]} disabled={busy} onClick={() => setup(false)}>
                {busy ? DISCORD_COPY.working : DISCORD_COPY.setUp}
              </Btn>
            </div>
            {pending && (
              <div role="group" aria-label={c('pickAccount')}>
                <FieldLabel>{DISCORD_COPY.pickAccount}</FieldLabel>
                {pending.accounts.map((a) => (
                  <label key={a.id} style={{ display: 'block' }}>
                    <input type="radio" name="discord-account" value={a.id} checked={accountId === a.id} onChange={() => setAccountId(a.id)} /> {a.name}
                  </label>
                ))}
                <Btn primary disabled={busy || !accountId} onClick={() => setup(pending.discord, accountId)}>
                  {DISCORD_COPY.useAccount}
                </Btn>
              </div>
            )}
            {status?.workerUrl && (
              <div>
                <FieldLabel>{DISCORD_COPY.workerLabel}</FieldLabel>
                {copyRow('worker', 'workerLabel', status.workerUrl)}
              </div>
            )}
          </Step>

          <Step n={3} title={c('step3Title')} state={stateOf(2)}>
            {status?.redirectUrl ? (
              <>
                <FieldLabel>{DISCORD_COPY.redirectLabel}</FieldLabel>
                {copyRow('redirect', 'redirectLabel', status.redirectUrl)}
                <div>
                  <Btn onClick={() => void Promise.resolve(tauri.openExternalUrl(DISCORD_PORTAL_URL)).catch(() => undefined)}>{DISCORD_COPY.openPortal}</Btn>
                </div>
                <p className="st-note">{c('stepsTitle')}</p>
                <ol className="st-note" style={{ margin: 0, paddingLeft: 18, listStyleType: 'decimal' }}>
                  <li>{c('step1')}</li>
                  <li>{c('step2')}</li>
                  <li>{c('step3')}</li>
                </ol>
              </>
            ) : (
              <p className="st-note">{c('laterSetUp')}</p>
            )}
          </Step>

          <Step n={4} title={c('step4Title')} state={stateOf(3)}>
            {haveWorker ? (
              <>
                <FieldLabel>{DISCORD_COPY.clientIdLabel}</FieldLabel>
                <FieldInput aria-label={c('clientIdLabel')} type="text" autoComplete="off" disabled={busy} value={clientId} onChange={(e) => setClientId(e.target.value)} />
                <FieldLabel>{DISCORD_COPY.clientSecretLabel}</FieldLabel>
                <FieldInput aria-label={c('clientSecretLabel')} type="password" autoComplete="off" disabled={busy} value={clientSecret} onChange={(e) => setClientSecret(e.target.value)} />
                <p className="st-note">{c('discordNote')}</p>
                <Btn disabled={busy} onClick={() => setup(true)}>
                  {busy ? DISCORD_COPY.working : DISCORD_COPY.saveDiscord}
                </Btn>
                {saved && <Note role="status">{DISCORD_COPY.saved}</Note>}
              </>
            ) : (
              <p className="st-note">{c('laterSetUp')}</p>
            )}
          </Step>

          <Step n={5} title={c('step5Title')} state={stateOf(4)}>
            {status?.workerUp && status.discordSaved ? (
              <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                {status.ownerClaimed ? (
                  <>
                    <span className="st-value">{c('ownerClaimed')}</span>
                    <Btn small onClick={() => setAskOwner(true)}>
                      {DISCORD_COPY.changeOwner}
                    </Btn>
                  </>
                ) : (
                  <Btn primary disabled={busy} onClick={() => void act(async () => { await api.discordClaim(); if (alive.current) setClaiming(true); })}>
                    {DISCORD_COPY.claim}
                  </Btn>
                )}
              </div>
            ) : (
              <p className="st-note">{c('laterClaim')}</p>
            )}
            {waitingClaim && <Note role="status">{DISCORD_COPY.claimWaiting}</Note>}
          </Step>
        </ol>

        {status && (
          <ul aria-label={c('statusLabel')} style={{ margin: 0, paddingLeft: 16, textAlign: 'left' }}>
            <li className="st-value" style={{ textAlign: 'left' }}>{`${c('workerUp')}: ${yn(status.workerUp)}`}</li>
            <li className="st-value" style={{ textAlign: 'left' }}>{`${c('linkRegistered')}: ${linkText}`}</li>
            <li className="st-value" style={{ textAlign: 'left' }}>{`${c('ownerClaimedFact')}: ${yn(status.ownerClaimed)}`}</li>
          </ul>
        )}
        {status?.workerUp && !status.keysMatch && <Note role="alert">{DISCORD_COPY.keysMismatch}</Note>}
        {error && <Note role="alert">{error}</Note>}
        {loadFailed && (
          <div>
            <Btn small onClick={() => void act(async () => undefined)}>
              {DISCORD_COPY.tryAgain}
            </Btn>
          </div>
        )}
      </SettingBlock>
    </>
  );
}
