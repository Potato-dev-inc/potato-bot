// The menu of one bot: opened by the row's "..." button or a right-click. Arrow keys move between the items, Escape or a
// click outside closes it, and it stays on the screen. It shows what lib/potato-list.ts (botMenuItems) gives it.
import { useEffect, useRef, type KeyboardEvent } from 'react';
import { LIST_COPY } from '../../../lib/potato-list';
import '../../../styles/cockpit-potato-list.css';

/** One line of the menu. The bot rows and the group rows both use it. */
export interface MenuLine<A extends string> {
  action: A;
  label: string;
  disabled?: boolean;
  /** Drawn in the danger colour. */
  danger?: boolean;
}

export interface BotContextMenuProps<A extends string = string> {
  x: number;
  y: number;
  items: MenuLine<A>[];
  onPick: (action: A) => void;
  onClose: () => void;
}

const WIDTH = 168;
const ITEM_HEIGHT = 30;
const EDGE = 8;

export function BotContextMenu<A extends string = string>({ x, y, items, onPick, onClose }: BotContextMenuProps<A>) {
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const opener = document.activeElement as HTMLElement | null;
    ref.current?.querySelector<HTMLButtonElement>('[role="menuitem"]:not([disabled])')?.focus();
    // Closing with the keyboard puts focus back where it was, so the next Tab does not start from the top of the page.
    return () => {
      if (document.activeElement === document.body) opener?.focus?.();
    };
  }, []);

  useEffect(() => {
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) onClose();
    };
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    document.addEventListener('mousedown', onDown, true);
    window.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('mousedown', onDown, true);
      window.removeEventListener('keydown', onKey, true);
    };
  }, [onClose]);

  const left = Math.max(EDGE, Math.min(x, window.innerWidth - WIDTH - EDGE));
  const top = Math.max(EDGE, Math.min(y, window.innerHeight - items.length * ITEM_HEIGHT - EDGE * 2));

  const onMenuKey = (e: KeyboardEvent<HTMLDivElement>) => {
    // Tab leaves a menu: it closes and focus goes back to the button that opened it.
    if (e.key === 'Tab') {
      e.preventDefault();
      onClose();
      return;
    }
    if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp' && e.key !== 'Home' && e.key !== 'End') return;
    const buttons = [...(ref.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not([disabled])') ?? [])];
    if (buttons.length === 0) return;
    e.preventDefault();
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === 'Home' ? 0 : e.key === 'End' ? buttons.length - 1 : e.key === 'ArrowDown' ? (at + 1) % buttons.length : (at - 1 + buttons.length) % buttons.length;
    buttons[next].focus();
  };

  return (
    <div ref={ref} className="ck-potato-menu" role="menu" aria-label={LIST_COPY.menu} style={{ left, top }} onKeyDown={onMenuKey}>
      {items.map((item) => (
        <button key={item.action} type="button" role="menuitem" className={`ck-potato-menu-item${item.danger ? ' is-danger' : ''}`} disabled={item.disabled} onClick={() => onPick(item.action)}>
          {item.label}
        </button>
      ))}
    </div>
  );
}
