// The Memory tab of the bot panel: what the bot remembers (its notes) and what it promised to do (Open work).
// Both used to sit at the bottom of the long Settings tab; here they are one tap from the tabs.
import { MemoryList } from './MemoryList';
import { OpenWork } from './OpenWork';
import '../../../styles/cockpit-potato-advanced.css';

export function MemoryTab({ botId, onOpenPane, active }: { botId: string; onOpenPane?: (paneId: string) => void; active: boolean }) {
  return (
    <div className="ck-potato-adv">
      <MemoryList botId={botId} active={active} />
      <OpenWork botId={botId} onOpenPane={onOpenPane} active={active} />
    </div>
  );
}
