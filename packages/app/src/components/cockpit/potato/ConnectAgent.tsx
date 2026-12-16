// "Connect an agent" in the Computer mode bar: lets Claude Desktop (one click) or any other MCP agent on this PC use the
// bot's computer while Computer mode is on. The setup text for other agents is copied to the clipboard.
import { useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { plainError } from '../../../lib/potato';
import { t } from '../../../lib/i18n';

export function ConnectAgent() {
  const [open, setOpen] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const run = async (job: () => Promise<string>) => {
    setNote(null);
    try {
      setNote(await job());
    } catch (error) {
      setNote(plainError(error, t('Could not connect the agent.')));
    }
  };

  const connectClaude = () =>
    run(async () => {
      await invoke('potato_computer_connect_claude_desktop');
      return t('Connected. Restart Claude Desktop to use it.');
    });

  const copySetup = () =>
    run(async () => {
      const snippet = await invoke<unknown>('potato_computer_agent_setup_json');
      await navigator.clipboard.writeText(JSON.stringify(snippet, null, 2));
      return t('Copied. Paste it into the agent\'s MCP settings.');
    });

  return (
    <span className="ck-computer-agent">
      <button type="button" className="ck-btn ck-btn--secondary" aria-expanded={open} onClick={() => setOpen((v) => !v)}>
        {t('Connect an agent')}
      </button>
      {open && (
        <span className="ck-computer-agent-menu" role="group" aria-label={t('Connect an agent')}>
          <button type="button" className="ck-btn ck-btn--secondary" onClick={() => void connectClaude()}>
            {t('Connect Claude Desktop')}
          </button>
          <button type="button" className="ck-btn ck-btn--secondary" onClick={() => void copySetup()}>
            {t('Copy setup for other agents')}
          </button>
          {note && <span className="ck-sub" role="status">{note}</span>}
        </span>
      )}
    </span>
  );
}
