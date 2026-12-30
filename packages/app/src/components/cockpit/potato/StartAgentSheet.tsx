// Asked before a coding agent is started on the person's PC because they picked it in a model menu (a chat with it, or
// its terminal). `install`: its chat add-on has to be installed first.
import { useEffect, useState } from 'react';
import { loadChatAgents, type ChatAgent } from '../../../lib/potato-agent-chat';
import { tauri } from '../../../lib/tauri';
import { t } from '../../../lib/i18n';
import { Sheet } from '../Sheet';

export interface StartAgentSheetProps {
  program: string;
  /** One more line this agent needs said. */
  note?: string;
  /** Without `note`: the agent to read that line for (its own data says whether it edits without asking). */
  agentId?: string;
  install?: boolean;
  /** It starts in a terminal, not in a chat. */
  terminal?: boolean;
  busy?: boolean;
  error?: string | null;
  onStart: () => void;
  onCancel: () => void;
}

/** The program is not on this PC: said instead of a Start that could do nothing. */
export function MissingAgentSheet({ label, getUrl, onCancel }: { label: string; getUrl?: string; onCancel: () => void }) {
  return (
    <Sheet onClose={onCancel} role="dialog" labelledBy="ck-potato-agent-missing">
      <h2 id="ck-potato-agent-missing">{t('{name} is not installed on this PC', { name: label })}</h2>
      <div className="ck-potato-name-actions">
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onCancel}>
          {t('Cancel')}
        </button>
        {getUrl && (
          <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" onClick={() => void Promise.resolve(tauri.openExternalUrl(getUrl)).catch(() => {})}>
            {t('How to get {name}', { name: label })}
          </button>
        )}
      </div>
    </Sheet>
  );
}

export function StartAgentSheet({ program, note, agentId, install, terminal, busy, error, onStart, onCancel }: StartAgentSheetProps) {
  const [found, setFound] = useState<ChatAgent>();
  // Start waits until it is known whether the program is there.
  const [loading, setLoading] = useState(!!agentId);
  useEffect(() => {
    if (!agentId) return;
    let gone = false;
    loadChatAgents()
      .then((agents) => !gone && setFound(agents.find((a) => a.id === agentId)))
      .catch(() => {})
      .finally(() => !gone && setLoading(false));
    return () => {
      gone = true;
    };
  }, [agentId]);
  if (found?.missing) return <MissingAgentSheet label={found.label} getUrl={found.getUrl} onCancel={onCancel} />;
  const warning = note ?? (found?.editsWithoutAsking ? t('It makes most edits without asking you.') : undefined);
  return (
    <Sheet onClose={onCancel} role="dialog" labelledBy="ck-potato-agent-start-title">
      <h2 id="ck-potato-agent-start-title">{terminal ? t('Start {program} in a terminal on your PC?', { program }) : t('Start {program} on your PC?', { program })}</h2>
      <p className="ck-sub">{t('{program} is a coding program. It starts on this computer and works with your own account and files.', { program })}</p>
      <p className="ck-sub">{t('It uses its own tools on this PC and can change your files.')}</p>
      {warning && <p className="ck-sub">{warning}</p>}
      {install && <p className="ck-sub">{t('Chat needs a small add-on for {program}. Install it first.', { program })}</p>}
      {error && (
        <p className="ck-sub" role="alert">
          {error}
        </p>
      )}
      <div className="ck-potato-name-actions">
        <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onCancel}>
          {t('Cancel')}
        </button>
        <button type="button" className="ck-btn ck-btn--primary ck-btn--sm" disabled={busy || loading} onClick={onStart}>
          {install ? (busy ? t('Installing…') : t('Install')) : busy ? t('Starting…') : t('Start')}
        </button>
      </div>
    </Sheet>
  );
}
