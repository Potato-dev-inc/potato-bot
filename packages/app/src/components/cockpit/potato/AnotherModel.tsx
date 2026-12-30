// "Use another model" on the card of a model that is not answering: drawn only when another one is really ready.
import { useEffect, useState } from 'react';
import { t } from '../../../lib/i18n';
import type { BrainKind, PotatoTransport } from '../../../lib/potato';
import { useBrainReadiness } from '../../../lib/potato-brains';
import { tauriClaudePlanApi, type ClaudePlanApi } from '../../../lib/potato-claude';

export function AnotherModel({ brain, transport, claudeApi = tauriClaudePlanApi, onOpen }: { brain: BrainKind; transport: PotatoTransport; claudeApi?: ClaudePlanApi; onOpen: () => void }) {
  const { claude, go } = useBrainReadiness(transport, claudeApi);
  const [keyReady, setKeyReady] = useState(false);
  useEffect(() => {
    let live = true;
    void transport.state().then((s) => live && setKeyReady(s.key.set && !!s.key.checkedOk), () => {});
    return () => {
      live = false;
    };
  }, [transport]);
  const other = (brain !== 'anthropic_plan' && claude === 'ready') || (brain !== 'go' && go.kind === 'ready') || (brain !== 'deepseek' && keyReady);
  return other ? (
    <button type="button" className="ck-btn ck-btn--plain ck-btn--sm" onClick={onOpen}>
      {t('Use another model')}
    </button>
  ) : null;
}
