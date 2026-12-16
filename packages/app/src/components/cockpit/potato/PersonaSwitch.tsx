// "Fish | Potato": the voice of a bot. The name, the threads, the memory and the mood stay; only the voice changes.
import { PERSONA_LABEL, type TalkPersona } from '../../../lib/potato';
import { SegTabs } from '../SegTabs';
import { t } from '../../../lib/i18n';

const IDS = Object.keys(PERSONA_LABEL) as TalkPersona[];

export function PersonaSwitch({ value, onChange }: { value: TalkPersona; onChange: (next: TalkPersona) => void }) {
  return <SegTabs small label={t('Voice')} options={IDS.map((id) => ({ id, label: PERSONA_LABEL[id] }))} value={value} onChange={onChange} />;
}
