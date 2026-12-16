// Spaces: the actions on one person in the people column: Remove from space (owner), Block and Unblock (me only).
import { useCallback, useRef, useState } from 'react';
import type { SpaceMember } from '../../lib/spaces';
import { ConfirmSheet } from './ConfirmSheet';
import { useMenuDismiss } from './menuDismiss';
import { t } from '../../lib/i18n';

export interface MemberMenuProps {
  member: SpaceMember;
  spaceName: string;
  canRemove: boolean;
  onRemove: () => void;
  onBlock: (on: boolean) => void;
}

export function MemberMenu({ member, spaceName, canRemove, onRemove, onBlock }: MemberMenuProps) {
  const [open, setOpen] = useState(false);
  const [sheet, setSheet] = useState<'remove' | 'block' | null>(null);
  const box = useRef<HTMLSpanElement>(null);
  const more = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  useMenuDismiss(open, box, more, close);
  if (member.isMe) return null;
  return (
    <span className="ck-spaces-menu ck-spaces-member-actions" ref={box}>
      <button type="button" ref={more} className="ck-spaces-more" aria-label={t('Actions for {name}', { name: member.name })} aria-haspopup="menu"
        aria-expanded={open} onClick={() => setOpen(!open)}>{t('More')}</button>
      {open && (
        <span role="menu" className="ck-spaces-menu-list">
          {canRemove && (
            <button type="button" role="menuitem" onClick={() => { setOpen(false); setSheet('remove'); }}>{t('Remove from space')}</button>
          )}
          {member.blocked ? (
            <button type="button" role="menuitem" onClick={() => { setOpen(false); onBlock(false); }}>{t('Unblock')}</button>
          ) : (
            <button type="button" role="menuitem" onClick={() => { setOpen(false); setSheet('block'); }}>{t('Block')}</button>
          )}
        </span>
      )}
      {sheet === 'remove' && (
        <ConfirmSheet title={t('Remove {name} from {space}?', { name: member.name, space: spaceName })}
          body={t('They will stop getting new messages. Messages they already have stay on their computer.')}
          confirmLabel={t('Remove')} onClose={() => setSheet(null)} onConfirm={() => { setSheet(null); onRemove(); }} />
      )}
      {sheet === 'block' && (
        <ConfirmSheet title={t('Block {name}?', { name: member.name })}
          body={t("You won't see their messages in {space}. They are not told. Bots won't answer them on your computer.", { space: spaceName })}
          confirmLabel={t('Block')} onClose={() => setSheet(null)} onConfirm={() => { setSheet(null); onBlock(true); }} />
      )}
    </span>
  );
}
