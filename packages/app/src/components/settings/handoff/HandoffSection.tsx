// Settings > Potato Bot > Connect another AI: the other AI apps on this computer that may offer jobs to a bot. A list (name, on/off,
// jobs today, last used, Remove), and "Add a connection". The setup text of a new connection is shown once, in a read-only box,
// and is forgotten when Done is pressed: it lives only in this component's state (never storage, never a log).
import { useCallback, useEffect, useState } from 'react';
import { t } from '../../../lib/i18n';
import { formatWhen, plainError } from '../../../lib/potato';
import { tauriHandoffTransport, type HandoffConnection, type HandoffSetup, type HandoffTransport } from '../../../lib/potato-handoff';
import '../../../styles/settings-handoff.css';
import { Switch } from '../controls';
import { Btn, FieldInput, Note, SettingBlock } from '../settings-ui';

export const HANDOFF_ABOUT = 'Let an AI app on this computer hand a job to one of your bots. You accept each job first.';

function ConnRow({ conn, busy, onToggle, onRemove }: { conn: HandoffConnection; busy: boolean; onToggle: (on: boolean) => void; onRemove: () => void }) {
  const [asking, setAsking] = useState(false);
  const used = conn.lastUsedAt ? t('Last used {when}', { when: formatWhen(conn.lastUsedAt, Date.now()) }) : t('Not used yet');
  return (
    <li className="hf-conn">
      <div className="hf-conn-main">
        <span className="hf-conn-name">{conn.name}</span>
        <small>{conn.jobsToday === 1 ? t('1 job today') : t('{n} jobs today', { n: conn.jobsToday })} · {used}</small>
      </div>
      {asking ? (
        <div className="hf-conn-ask" role="group" aria-label={t('Remove {name}', { name: conn.name })}>
          <small>{t('Remove this connection? Jobs that are open stop.')}</small>
          <Btn small primary disabled={busy} onClick={onRemove}>
            {t('Remove')}
          </Btn>
          <Btn small disabled={busy} onClick={() => setAsking(false)}>
            {t('Cancel')}
          </Btn>
        </div>
      ) : (
        <div className="hf-conn-actions">
          <Switch checked={conn.enabled} onChange={onToggle} label={t('Allow {name}', { name: conn.name })} disabled={busy} />
          <Btn small aria-label={t('Remove {name}', { name: conn.name })} disabled={busy} onClick={() => setAsking(true)}>
            {t('Remove')}
          </Btn>
        </div>
      )}
    </li>
  );
}

/** The one-time setup text: read-only, with Copy, and gone when Done is pressed. */
function SetupShown({ setup, onDone }: { setup: HandoffSetup; onDone: () => void }) {
  const [copied, setCopied] = useState(false);
  const copy = () => {
    void navigator.clipboard?.writeText(setup.config).then(
      () => setCopied(true),
      () => setCopied(false),
    );
  };
  return (
    <div className="hf-setup">
      <label className="st-field-label" htmlFor="hf-setup-text">
        {t('Setup text for {name}', { name: setup.name })}
      </label>
      <textarea id="hf-setup-text" className="st-field is-mono hf-setup-text" readOnly rows={6} spellCheck={false} value={setup.config} onFocus={(e) => e.currentTarget.select()} />
      <Note role="status">{t('Shown only once. Anyone with this text can send you jobs. Works only with AI apps on this computer.')}</Note>
      <div className="hf-buttons">
        <Btn onClick={copy}>{copied ? t('Copied') : t('Copy')}</Btn>
        <Btn primary onClick={onDone}>
          {t('Done')}
        </Btn>
      </div>
    </div>
  );
}

export function HandoffSection({ transport = tauriHandoffTransport }: { transport?: HandoffTransport }) {
  const [conns, setConns] = useState<HandoffConnection[] | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [name, setName] = useState('');
  const [setup, setSetup] = useState<HandoffSetup | null>(null);

  const load = useCallback(() => {
    setFailed(null);
    transport.list().then(setConns, (e: unknown) => setFailed(plainError(e, t('Could not load your connections.'))));
  }, [transport]);
  useEffect(() => {
    load();
    let off: (() => void) | undefined;
    let live = true;
    transport.onChanged(load).then(
      (un) => (live ? (off = un) : un()),
      () => {},
    );
    return () => {
      live = false;
      off?.();
    };
  }, [transport, load]);

  const run = async (call: () => Promise<unknown>, fallback: string) => {
    setBusy(true);
    setMessage(null);
    try {
      await call();
      load();
      return true;
    } catch (e) {
      setMessage(plainError(e, fallback));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const add = async () => {
    const wanted = name.trim();
    if (!wanted || busy) return;
    const ok = await run(async () => setSetup(await transport.connect(wanted)), t('Could not add that connection.'));
    if (ok) setName('');
  };

  return (
    <SettingBlock label="Connect another AI" description={HANDOFF_ABOUT}>
      <div className="hf">
        {failed ? (
          <div className="hf-state">
            <Note role="alert">{failed}</Note>
            <Btn onClick={load}>{t('Try again')}</Btn>
          </div>
        ) : conns === null ? (
          <span className="st-value" aria-busy="true">
            {t('Loading…')}
          </span>
        ) : conns.length === 0 ? (
          <Note>{t('No AI apps are connected yet.')}</Note>
        ) : (
          <ul className="hf-list" aria-label={t('Connected AI apps')}>
            {conns.map((c) => (
              <ConnRow
                key={c.id}
                conn={c}
                busy={busy}
                onToggle={(on) => void run(() => transport.set(c.id, on), t('Could not change that connection.'))}
                onRemove={() => void run(() => transport.remove(c.id), t('Could not remove that connection.'))}
              />
            ))}
          </ul>
        )}
        {setup ? (
          <SetupShown setup={setup} onDone={() => setSetup(null)} />
        ) : (
          <div className="hf-add">
            <label className="st-field-label" htmlFor="hf-new-name">
              {t('Name of the AI app')}
            </label>
            <div className="hf-add-row">
              <FieldInput
                id="hf-new-name"
                value={name}
                maxLength={60}
                placeholder={t('Example: My coding assistant')}
                autoComplete="off"
                onChange={(e) => setName(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void add();
                }}
              />
              <Btn primary disabled={busy || name.trim().length === 0} onClick={() => void add()}>
                {t('Add a connection')}
              </Btn>
            </div>
          </div>
        )}
        {message && <Note role="alert">{message}</Note>}
      </div>
    </SettingBlock>
  );
}
