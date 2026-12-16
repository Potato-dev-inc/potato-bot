// Settings > Phone: use your bots from your phone. Pair with a QR, see and sign out devices, and the "can't connect"
// help (Windows Firewall, a tunnel from outside your Wi-Fi, your own address, the port). The one-time pairing link
// lives only in this component's state and is dropped when it closes. Nothing here ever sees or logs a phone token.
import { useCallback, useEffect, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { t } from '../../lib/i18n';
import { makePhoneApi, PHONE_CHANGED_EVENT, phoneErrorText, type PairVia, type PhoneApi, type PhoneDevice, type PhoneStatus } from '../../lib/phone-api';
import { ConfirmSheet, Switch } from './controls';
import { availableWays, countdownText, defaultWay, groupCode, lastUsedText, pairedText, qrDataUrl } from './phone-model';
import { DiscordLoginCard } from './DiscordLoginCard';
import { Btn, FieldInput, FieldLabel, FieldSelect, Note, SettingBlock } from './settings-ui';

export const TUNNEL_SENTENCE =
  "This makes your PC reachable from the internet through a Cloudflare tunnel. Only phones you paired can use it, and every request needs the phone's token. The address changes if the tunnel restarts, and then you scan a new QR. Cloudflare says this free tunnel is for testing and may stop at any time.";
export const POLL_MS = 1000;
export const POLL_MAX_MS = 40_000;

const tauriApi: PhoneApi = makePhoneApi((command, args) => invoke(command, args));
const tauriListen = (cb: () => void): Promise<() => void> => listen(PHONE_CHANGED_EVENT, cb);

interface Pairing {
  code: string;
  expiresAtMs: number;
  qr: string;
  via: PairVia;
  /** The tunnel address this QR was made for (only when it is a tunnel QR). */
  tunnelUrl: string | null;
  relink: boolean;
}

/** A re-link in progress: the phone's last-seen time when the QR was made. A later time means it came back. */
interface RelinkWatch {
  id: string;
  lastSeen: number | null;
}

interface Ask {
  title: string;
  body: string;
  confirmLabel: string;
  run: () => void;
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const asVia = (via: string): PairVia => (via === 'custom' || via === 'tunnel' ? via : 'lan');

const TUNNEL_PHASE_TEXT: Record<string, string> = {
  off: 'Off',
  starting: 'Starting…',
  running: 'On',
  reconnecting: 'Reconnecting…',
  error: 'Something went wrong',
};

export function PhoneSettings({ api = tauriApi, subscribe = tauriListen }: { api?: PhoneApi; subscribe?: (cb: () => void) => Promise<() => void> }) {
  const [status, setStatus] = useState<PhoneStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pairing, setPairing] = useState<Pairing | null>(null);
  const [wayPick, setWayPick] = useState<PairVia | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [paired, setPaired] = useState<string | null>(null);
  const [pairedAgain, setPairedAgain] = useState(false);
  const relinkWatch = useRef<RelinkWatch | null>(null);
  const baseIds = useRef<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const [portText, setPortText] = useState('');
  const [portMsg, setPortMsg] = useState<string | null>(null);
  const [addrText, setAddrText] = useState('');
  const [addrMsg, setAddrMsg] = useState<string | null>(null);
  // Which Advanced field is being saved now, and which one just was ("Saved" under it for a moment).
  const [saving, setSaving] = useState<'port' | 'addr' | null>(null);
  const [justSaved, setJustSaved] = useState<'port' | 'addr' | null>(null);
  const alive = useRef(true);
  const pairingRef = useRef<Pairing | null>(null);
  const statusRef = useRef<PhoneStatus | null>(null);
  pairingRef.current = pairing;
  statusRef.current = status;

  const apply = useCallback((next: PhoneStatus) => {
    if (!alive.current) return;
    statusRef.current = next;
    setStatus(next);
  }, []);

  const refresh = useCallback(async () => {
    try {
      apply(await api.status());
    } catch (e) {
      if (alive.current) setError(phoneErrorText(e, t('Could not read the phone settings.')));
    }
  }, [api, apply]);

  useEffect(() => {
    alive.current = true;
    void refresh();
    let off: (() => void) | null = null;
    let closed = false;
    void subscribe(() => void refresh()).then(
      (fn) => {
        if (closed) fn();
        else off = fn;
      },
      () => undefined,
    );
    return () => {
      alive.current = false;
      closed = true;
      off?.();
      pairingRef.current = null;
    };
  }, [refresh, subscribe]);

  // Fill the advanced fields from the saved values (and again when they change elsewhere).
  const savedPort = status?.port;
  const savedAddr = status?.customAddress ?? '';
  useEffect(() => {
    if (savedPort !== undefined) setPortText(String(savedPort));
  }, [savedPort]);
  useEffect(() => {
    setAddrText(savedAddr);
  }, [savedAddr]);

  // The clock ticks only while a QR is shown or a device list needs "last used" to stay fresh.
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(id);
  }, []);

  const startPairing = useCallback(
    async (opts: { via?: PairVia; relinkDeviceId?: string }) => {
      setError(null);
      try {
        const started = await api.pairingStart(opts);
        if (!alive.current) return;
        const via = asVia(started.via);
        setNow(Date.now());
        setPaired(null);
        relinkWatch.current = opts.relinkDeviceId ? { id: opts.relinkDeviceId, lastSeen: statusRef.current?.devices.find((d) => d.id === opts.relinkDeviceId)?.lastSeenSecs ?? null } : null;
        baseIds.current = (opts.relinkDeviceId ? [] : statusRef.current?.devices.map((d) => d.id)) ?? [];
        setPairing({
          code: started.code,
          expiresAtMs: started.expiresAtSecs * 1000,
          qr: qrDataUrl(started.qrUrl),
          via,
          tunnelUrl: via === 'tunnel' ? statusRef.current?.tunnel.url ?? null : null,
          relink: Boolean(opts.relinkDeviceId),
        });
      } catch (e) {
        if (alive.current) setError(phoneErrorText(e, t('Could not make a pairing code.')));
      }
    },
    [api],
  );

  // The tunnel address changed while a tunnel QR is up: tell the person and make a fresh one.
  const tunnelUrl = status?.tunnel.url ?? null;
  useEffect(() => {
    const p = pairingRef.current;
    if (!p || p.via !== 'tunnel' || !tunnelUrl || p.tunnelUrl === tunnelUrl) return;
    setNotice(t('The address changed. Scan the new QR'));
    void startPairing({ via: 'tunnel' });
  }, [tunnelUrl, startPairing]);

  // A new phone showed up while the QR was up: say so and put the QR away (it was one-time anyway).
  const newDevice = pairing && !pairing.relink ? status?.devices.find((d) => !baseIds.current.includes(d.id)) : undefined;
  useEffect(() => {
    if (!newDevice) return;
    setPaired(newDevice.name);
    setPairedAgain(false);
    setPairing(null);
  }, [newDevice]);
  // A re-linked phone keeps its id; the PC stamps it as seen when it takes the new link.
  const watch = relinkWatch.current;
  const relinked = pairing?.relink && watch ? status?.devices.find((d) => d.id === watch.id && d.lastSeenSecs !== null && d.lastSeenSecs > (watch.lastSeen ?? 0)) : undefined;
  useEffect(() => {
    if (!relinked) return;
    relinkWatch.current = null;
    setPaired(relinked.name);
    setPairedAgain(true);
    setPairing(null);
  }, [relinked]);
  // Keep the list fresh while a QR is up, in case the "phone changed" event is missed.
  useEffect(() => {
    if (!pairing) return;
    const id = setInterval(() => void refresh(), 3000);
    return () => clearInterval(id);
  }, [pairing, refresh]);

  const run = async (action: () => Promise<PhoneStatus>, onError?: (message: string) => void): Promise<boolean> => {
    setError(null);
    try {
      apply(await action());
      return true;
    } catch (e) {
      const message = phoneErrorText(e, t('That did not work.'));
      if (alive.current) {
        if (onError) onError(message);
        else setError(message);
      }
      return false;
    }
  };

  /** An Advanced save: the button says Saving… and stays off while it runs, then "Saved" shows for a moment. */
  const saveField = async (field: 'port' | 'addr', action: () => Promise<PhoneStatus>, onError: (message: string) => void) => {
    setSaving(field);
    setJustSaved(null);
    const ok = await run(action, onError);
    if (!alive.current) return;
    setSaving(null);
    if (ok) {
      setJustSaved(field);
      setTimeout(() => alive.current && setJustSaved((cur) => (cur === field ? null : cur)), 2500);
    }
  };

  const waitForTunnel = async (first: PhoneStatus): Promise<boolean> => {
    let current = first;
    const deadline = Date.now() + POLL_MAX_MS;
    while (alive.current) {
      if (current.tunnel.phase === 'running') return true;
      if (current.tunnel.phase === 'error' || Date.now() >= deadline) return false;
      await sleep(POLL_MS);
      try {
        current = await api.status();
        apply(current);
      } catch {
        return false;
      }
    }
    return false;
  };

  /** Turns the phone server on when it is off (the same start the app does), then carries on. */
  const turnOn = async (): Promise<boolean> => (status?.enabled ? true : (await run(() => api.enable())) && !statusRef.current?.portError);

  const connectAnywhere = async () => {
    setBusy(true);
    setError(null);
    try {
      // The phone server must be on before the tunnel can reach it; a failed enable shows its reason and stops here.
      if (!(await turnOn())) return;
      const first = await api.tunnelSet(true);
      apply(first);
      if (await waitForTunnel(first)) {
        setWayPick('tunnel');
        await startPairing({ via: 'tunnel' });
      }
      else if (alive.current) setError(t('The tunnel did not start in time. Try again in a moment.'));
    } catch (e) {
      if (alive.current) setError(phoneErrorText(e, t('Could not turn on the tunnel.')));
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  if (!status) {
    // Inside a block: settings.css hides a group with no `.st-rowwrap > .st-row`, so a bare line here drew nothing.
    return <SettingBlock label="Phone">{error ? <Note role="alert">{error}</Note> : <p className="st-note">{t('Loading…')}</p>}</SettingBlock>;
  }

  const ways = availableWays(status);
  const way = wayPick && ways.some((w) => w.via === wayPick) ? wayPick : defaultWay(status);
  const addresses = [...(status.customAddress ? [status.customAddress] : []), ...status.lanUrls, ...(status.tunnel.url ? [status.tunnel.url] : [])];
  const secsLeft = pairing ? (pairing.expiresAtMs - now) / 1000 : 0;

  const statusLine = !status.enabled
    ? t('The phone server is off.')
    : status.portError
      ? status.portError
      : status.devices.length === 0
        ? t('Ready. No phone is paired yet.')
        : t(status.devices.length === 1 ? 'Ready. {n} phone is paired.' : 'Ready. {n} phones are paired.', { n: status.devices.length });

  const ready = status.enabled && !status.portError && status.firewall.state !== 'missing';
  // Not ready but a phone is listed: the line above says "1 phone is paired", so step 3 must not say todo.
  const stepStates: Array<'done' | 'current' | 'todo'> = !ready ? ['current', 'todo', paired || status.devices.length > 0 ? 'done' : 'todo'] : paired ? ['done', 'done', 'done'] : pairing ? ['done', 'current', 'todo'] : ['done', 'todo', 'todo'];
  const steps = [
    { text: ready ? t('Your PC is ready') : !status.enabled ? t('Phone access is off') : t('Your PC needs a fix first'), state: stepStates[0] },
    { text: t('Scan the QR with your phone camera'), state: stepStates[1] },
    { text: t('Your phone is paired'), state: stepStates[2] },
  ];

  const askRevoke = (d: PhoneDevice) =>
    setAsk({
      title: t('Sign out {name}?', { name: d.name }),
      body: t('This phone will be signed out at once.'),
      confirmLabel: t('Revoke'),
      run: () => void run(() => api.deviceRevoke(d.id)),
    });

  const askTunnel = (then: () => void) => setAsk({ title: t('Use your bot away from home?'), body: t(TUNNEL_SENTENCE), confirmLabel: t('Turn on'), run: then });

  return (
    // No wrapper element: the blocks must be direct children of the row (`.st-rowwrap > .st-row`) or settings.css hides the page.
    <>
      {ask && (
        <ConfirmSheet
          title={ask.title}
          body={ask.body}
          confirmLabel={ask.confirmLabel}
          onCancel={() => setAsk(null)}
          onConfirm={() => {
            const go = ask.run;
            setAsk(null);
            go();
          }}
        />
      )}

      <SettingBlock label="Connect your phone" description={statusLine}>
        <ol className="st-steps" aria-label={t('Steps')} style={{ margin: '0 0 8px', paddingLeft: 18, display: 'flex', flexDirection: 'column', gap: 4, listStyle: 'decimal' }}>
          {steps.map((s) => (
            <li key={s.text} data-state={s.state} style={{ opacity: s.state === 'todo' ? 0.6 : 1 }}>
              {s.state === 'done' ? '✓ ' : ''}
              {s.text}
            </li>
          ))}
        </ol>
        {status.firewall.state === 'missing' && (
          <div style={{ display: 'flex', flexDirection: 'column', gap: 8, alignItems: 'flex-start' }}>
            <p className="st-note">{t('Windows Firewall may be blocking your phone. Press Allow to add a rule for private networks and port {port} only. Windows will ask you to confirm.', { port: status.port })}</p>
            <Btn onClick={() => void run(() => api.firewallAllow())}>Allow in Windows Firewall</Btn>
          </div>
        )}
        {ways.length > 1 && (
          <div>
            <FieldLabel>Where will your phone be?</FieldLabel>
            <FieldSelect aria-label={t('How the phone will reach this PC')} value={way} onChange={(e) => setWayPick(e.target.value as PairVia)}>
              {ways.map((w) => (
                <option key={w.via} value={w.via}>
                  {w.label}
                </option>
              ))}
            </FieldSelect>
          </div>
        )}
        {paired && <Note role="status">{t(pairedAgain ? '{name} is connected again.' : '{name} is paired. You can use your bots on it now.', { name: paired })}</Note>}
        <div style={{ marginTop: 8 }}>
          <Btn
            primary
            onClick={() =>
              void (async () => {
                if (await turnOn()) await startPairing({ via: way });
              })()
            }
          >
            {pairing ? 'Get a new code' : status.enabled ? 'Show my QR' : 'Turn on phone access and show my QR'}
          </Btn>
        </div>
        {pairing && (
          <div aria-label={t('Pairing')}>
            <img src={pairing.qr} alt={t('QR code to pair your phone')} width={280} height={280} style={{ display: 'block', background: 'white', borderRadius: 8, maxWidth: '100%', height: 'auto', margin: '12px 0 4px' }} />
            <p className="st-value" aria-label={t('Pairing code')} style={{ fontSize: 20, letterSpacing: 2, textAlign: 'left' }}>
              {groupCode(pairing.code)}
            </p>
            <p className="st-note" role="status">
              {secsLeft > 0 ? t('Works once, for 10 minutes. Time left {time}.', { time: countdownText(secsLeft) }) : t('This code ran out. Press "Get a new code".')}
            </p>
            {notice && <Note role="status">{notice}</Note>}
            <ol className="st-note" style={{ margin: 0, paddingLeft: 18, listStyleType: 'decimal' }}>
              <li>{t('Scan this with your phone camera.')}</li>
              <li>{t('Add it to your home screen.')}</li>
            </ol>
          </div>
        )}
        <p className="st-note">{t('At home, your phone and this PC must be on the same Wi-Fi. Away from home, turn on "Use my bot away from home" below.')}</p>
      </SettingBlock>

      <SettingBlock label="Use my bot away from home" description="Lets your paired phone reach this PC when it is not on your home Wi-Fi. Your PC must stay on.">
        <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
          <Switch
            label={t('Use my bot away from home')}
            checked={status.tunnel.on}
            onChange={(next) => {
              if (next) askTunnel(() => void connectAnywhere());
              else void run(() => api.tunnelSet(false));
            }}
          />
          <span className="st-value">{busy ? t('Turning on…') : t(TUNNEL_PHASE_TEXT[status.tunnel.phase] ?? '')}</span>
        </div>
        {status.tunnel.on && status.tunnel.url && <p className="st-value">{status.tunnel.url}</p>}
        {status.tunnel.on && <p className="st-note">{t('This address can change. If your phone stops connecting, press "Re-link" on it below and scan the new QR.')}</p>}
        {status.tunnel.phase === 'error' && status.tunnel.error && <Note role="alert">{phoneErrorText(status.tunnel.error, t('The tunnel stopped.'))}</Note>}
      </SettingBlock>

      <SettingBlock label="Phones" description="The phones that can use your bots.">
        {status.devices.length === 0 ? (
          <p className="st-note">{t('No phones yet.')}</p>
        ) : (
          <ul aria-label={t('Paired phones')} style={{ margin: 0, padding: 0, listStyle: 'none' }}>
            {status.devices.map((d) => (
              <li key={d.id} data-device={d.id} style={{ padding: '6px 0' }}>
                <div style={{ display: 'flex', gap: 12, alignItems: 'center', justifyContent: 'space-between' }}>
                  <span>
                    <span>{d.name}</span>
                    <small className="st-note" style={{ display: 'block', margin: 0 }}>
                      {pairedText(d.pairedAtSecs)} · {lastUsedText(d.lastSeenSecs, now)}
                      {d.expired ? ` · ${t('Needs a new link')}` : ''}
                    </small>
                  </span>
                  <span style={{ display: 'flex', gap: 6 }}>
                    <Btn small title={t('Use when your address changed. The phone keeps its name and settings.')} aria-label={t('Re-link {name}', { name: d.name })} onClick={() => void (async () => { if (await turnOn()) await startPairing({ via: way, relinkDeviceId: d.id }); })()}>
                      Re-link
                    </Btn>
                    <Btn small aria-label={t('Revoke {name}', { name: d.name })} onClick={() => askRevoke(d)}>
                      Revoke
                    </Btn>
                  </span>
                </div>
                <div data-control-row style={{ display: 'flex', gap: 12, alignItems: 'center', justifyContent: 'space-between', marginTop: 6 }}>
                  <span>
                    <span>{t("Can control the bot's computer")}</span>
                    <small className="st-note" style={{ display: 'block', margin: 0 }}>{t("Lets this phone use the mouse and keyboard on your bots' computer.")}</small>
                  </span>
                  <Switch label={t("Can control the bot's computer")} checked={d.controlComputer === true} onChange={(next) => void run(() => api.deviceControlSet(d.id, next))} />
                </div>
              </li>
            ))}
          </ul>
        )}
        {status.devices.length > 0 && <p className="st-note">{t('Re-link: use when your address changed. The phone keeps its name and settings.')}</p>}
        {status.devices.length > 0 && status.signInCode && (
          <div style={{ marginTop: 8 }}>
            <FieldLabel>Sign-in code</FieldLabel>
            <p className="st-value" aria-label={t('Sign-in code')} style={{ textAlign: 'left' }}>{status.signInCode}</p>
            <p className="st-note">{t('When you type a password for a bot in the Android app, the app may ask you to compare this code once. Continue there only if both are the same.')}</p>
          </div>
        )}
      </SettingBlock>

      <details>
        <summary>{t('Sign in with Discord instead of scanning (optional)')}</summary>
        <DiscordLoginCard />
      </details>

      <details>
        <summary>{t('Advanced')}</summary>
        <SettingBlock label="Can't connect?" description="Some Wi-Fi networks (guest, mesh, hotspot) stop phones from reaching your PC. Windows Firewall can block it too.">
          {addresses.length > 0 ? (
            <ul aria-label={t('Phone addresses')} style={{ margin: 0, paddingLeft: 16 }}>
              {addresses.map((a) => (
                <li key={a} className="st-value">
                  {a}
                </li>
              ))}
            </ul>
          ) : (
            <p className="st-note">{t('No phone address yet. Join a Wi-Fi network, or turn on "Use my bot away from home".')}</p>
          )}
        </SettingBlock>
        <SettingBlock label="Port" description="Only the phone server restarts; the tunnel follows.">
          <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
            <FieldInput aria-label={t('Port')} type="number" min={1024} max={65535} value={portText} onChange={(e) => setPortText(e.target.value)} />
            <Btn
              disabled={saving !== null}
              onClick={() => {
                setPortMsg(null);
                const n = Number(portText);
                if (!Number.isInteger(n) || n < 1024 || n > 65535) {
                  setPortMsg(t('Pick a number from 1024 to 65535.'));
                  return;
                }
                void saveField('port', () => api.setPort(n), setPortMsg);
              }}
            >
              {saving === 'port' ? t('Saving…') : 'Save port'}
            </Btn>
          </div>
          {justSaved === 'port' && !portMsg && <Note role="status">Saved</Note>}
          {(portMsg || status.portError) && <Note role="alert">{portMsg ?? status.portError}</Note>}
        </SettingBlock>
        <SettingBlock
          label="My own address"
          description={t('For a reverse proxy or a named Cloudflare tunnel in front of port {port}. Example: https://bot.example.com. It is tried before the tunnel.', { port: status.port })}
        >
          <div style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
            <FieldInput aria-label={t('My own address')} type="text" placeholder="https://bot.example.com" value={addrText} onChange={(e) => setAddrText(e.target.value)} />
            <Btn
              disabled={saving !== null}
              onClick={() => {
                setAddrMsg(null);
                void saveField('addr', () => api.setCustomAddress(addrText.trim() || null), setAddrMsg);
              }}
            >
              {saving === 'addr' ? t('Saving…') : 'Save address'}
            </Btn>
            <Btn
              disabled={saving !== null}
              onClick={() => {
                setAddrMsg(null);
                setAddrText('');
                void saveField('addr', () => api.setCustomAddress(null), setAddrMsg);
              }}
            >
              Clear
            </Btn>
          </div>
          {justSaved === 'addr' && !addrMsg && <Note role="status">Saved</Note>}
          {addrMsg && <Note role="alert">{addrMsg}</Note>}
          {status.customWarning && (
            <Note role="alert">
              <strong>{status.customWarning}</strong>
            </Note>
          )}
        </SettingBlock>
      </details>

      {error && <Note role="alert">{error}</Note>}
    </>
  );
}
