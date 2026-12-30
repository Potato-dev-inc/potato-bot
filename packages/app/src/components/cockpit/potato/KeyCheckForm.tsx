// One key: paste it, save it, check it. Used by the welcome's key path and by the chat's "Fix key" card. The key goes
// straight to the system keychain and is never read back. The check runs only when the person presses the button.
import { useEffect, useRef, useState } from 'react';
import { t } from '../../../lib/i18n';
import { plainError, type PotatoTransport } from '../../../lib/potato';
import { withTimeout } from '../../../lib/potato-brains';
import { goKeyShapeProblem } from '../../../lib/potato-go-models';
import { secretsApi, type SecretsApi } from '../../../lib/secrets';

/** The next step under each sentence `potato_check_key` answers with; any other sentence gets the general one. */
const NEXT_STEP: Record<string, string> = {
  'DeepSeek did not accept that key.': 'Copy the whole key again and paste it.',
  'The key works, but the DeepSeek account has no balance.': 'Add money on DeepSeek, then check again.',
  'Could not reach DeepSeek. Check your internet.': 'Your key is saved, but not checked yet.',
  'DeepSeek is busy right now. Try again in a minute.': 'Your key is saved, but not checked yet. Check again in a minute.',
};

export interface KeyCheckFormProps {
  /** `go` also checks OpenCode's own sign-in when nothing is pasted. */
  provider: 'deepseek' | 'go';
  transport: PotatoTransport;
  /** A key is already saved: an empty field checks it again. */
  saved: boolean;
  /** The saved key was refused: the main button saves a new one, and checking again is the side door. */
  bad?: boolean;
  secrets?: SecretsApi;
  /** A key was saved or checked: the app's state is read again. */
  onChanged: () => void;
  onWorks: () => void;
}

type Result = { kind: 'checking' } | { kind: 'bad'; head: string; next?: string } | null;

export function KeyCheckForm({ provider, transport, saved: wasSaved, bad = false, secrets = secretsApi, onChanged, onWorks }: KeyCheckFormProps) {
  const go = provider === 'go';
  const [draft, setDraft] = useState('');
  const [saved, setSaved] = useState(wasSaved);
  const [result, setResult] = useState<Result>(null);
  const busy = useRef(false);
  const field = useRef<HTMLInputElement>(null);
  const checking = result?.kind === 'checking';
  useEffect(() => {
    field.current?.focus();
  }, []);

  const check = async (again = false) => {
    if (busy.current) return;
    const key = draft.trim();
    const problem = key && go ? goKeyShapeProblem(key) : key || again ? null : bad ? t('Paste your new key first.') : !saved && !go ? t('Add your DeepSeek key first.') : null;
    if (problem) {
      setResult({ kind: 'bad', head: problem });
      field.current?.focus();
      return;
    }
    busy.current = true;
    setResult({ kind: 'checking' });
    try {
      if (key) {
        try {
          if (!(await withTimeout(secrets.storageInfo())).secure) {
            setResult({ kind: 'bad', head: t('Potato Bot keeps its key only in the system keychain, and this computer has none.') });
            return;
          }
          await withTimeout(secrets.set(go ? 'potato_go_key' : 'deepseek_api_key', key));
          setSaved(true);
          onChanged();
        } catch (error) {
          setResult({ kind: 'bad', head: plainError(error, t('Could not save the key.')), next: t('Press Save and check to try again.') });
          return;
        }
      }
      // Only the answer "Works." resolves; everything else rejects with one sentence.
      await withTimeout(go ? transport.checkGoKey() : transport.checkKey());
      setDraft('');
      setResult(null);
      onChanged();
      onWorks();
    } catch (error) {
      const raw = (error instanceof Error ? error.message : String(error)).replace(/^[A-Z][A-Z0-9_]{2,}:\s*/, '').trim();
      setResult({ kind: 'bad', head: plainError(error, t('Could not check the key.')), next: t(NEXT_STEP[raw] ?? 'Check again, or paste another key.') });
    } finally {
      busy.current = false;
    }
  };

  return (
    <>
      <form
        className="ck-potato-welcome-field"
        onSubmit={(event) => {
          event.preventDefault();
          void check();
        }}
      >
        <label htmlFor="ck-potato-welcome-key">{go ? t('Your OpenCode Go key') : t('Your DeepSeek key')}</label>
        <input
          ref={field}
          id="ck-potato-welcome-key"
          type="password"
          autoComplete="off"
          placeholder={saved ? t('A key is already saved.') : t('Paste the key here')}
          value={draft}
          readOnly={checking}
          onChange={(event) => {
            setDraft(event.target.value);
            setResult(null);
          }}
        />
        <button type="submit" className="ck-btn ck-btn--primary ck-btn--sm" aria-disabled={checking}>
          {!bad && !draft.trim() && (saved || go) ? t('Check again') : t('Save and check')}
        </button>
        {bad && (
          <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" aria-disabled={checking} onClick={() => void check(true)}>
            {t('Check again')}
          </button>
        )}
      </form>
      {checking && (
        <p className="ck-sub" role="status">
          <span className="ck-potato-welcome-spin" aria-hidden="true" />
          {go ? t('Checking with OpenCode Go…') : t('Checking with DeepSeek…')}
        </p>
      )}
      {result?.kind === 'bad' && (
        <div className="ck-potato-welcome-result" role="alert">
          <b>{result.head}</b>
          {result.next && <span className="ck-sub">{result.next}</span>}
        </div>
      )}
    </>
  );
}
