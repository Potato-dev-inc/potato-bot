// The Potato Bot page's keyboard shortcuts. Ctrl+\ is the split view's key everywhere in the cockpit, so the page
// uses Ctrl/Cmd+B for the bot list and Ctrl/Cmd+Shift+B for the right panel. They work while the page is on screen
// (the listener lives and dies with it), also while typing in the message box: they are chords, not letters.
import { useEffect } from 'react';

type KeyLike = Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>;

const chord = (e: KeyLike) => (e.ctrlKey || e.metaKey) && !(e.ctrlKey && e.metaKey) && !e.altKey;

/** Ctrl/Cmd+B: the bot list shrinks to its strip, or opens again. */
export function isListShortcut(e: KeyLike): boolean {
  return chord(e) && !e.shiftKey && e.key.toLowerCase() === 'b';
}

/** Ctrl/Cmd+Shift+B: the bot panel opens or closes. */
export function isPanelShortcut(e: KeyLike): boolean {
  return chord(e) && e.shiftKey && e.key.toLowerCase() === 'b';
}

/** Ctrl/Cmd+N: the New bot picker opens (the same as the + button). */
export function isNewBotShortcut(e: KeyLike): boolean {
  return chord(e) && !e.shiftKey && e.key.toLowerCase() === 'n';
}

/** Ctrl/Cmd+/ , or a bare ?: the shortcuts sheet opens. */
export function isHelpShortcut(e: KeyLike): boolean {
  return (chord(e) && !e.shiftKey && e.key === '/') || (!e.ctrlKey && !e.metaKey && !e.altKey && e.key === '?');
}

/** Ctrl/Cmd+, : Settings opens from anywhere in the app (the same key as most desktop apps). */
export function isSettingsShortcut(e: KeyLike): boolean {
  return chord(e) && !e.shiftKey && e.key === ',';
}

/** The page stays mounted (hidden) while Settings or Spaces is open, so the bot's screen does not reconnect; its keys then sleep. */
export function potatoPageHidden(): boolean {
  return !!document.querySelector('.ck-potato-keep[hidden]');
}

/** The keys that jump somewhere (Ctrl+N, Ctrl+1..9, ?) stand down while a dialog is open or the person types in a field that is not the message box. */
export function jumpKeysBlocked(target: EventTarget | null = document.activeElement): boolean {
  if (potatoPageHidden()) return true;
  if (document.querySelector('[aria-modal="true"]')) return true;
  const el = target instanceof Element ? target : null;
  return !!el?.closest('input, textarea, select, [contenteditable="true"]') && !el.closest('.ck-potato-field');
}

export function usePotatoKeys(actions: { toggleList: () => void; togglePanel: () => void; newBot?: () => void; help?: () => void }): void {
  const { toggleList, togglePanel, newBot, help } = actions;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || potatoPageHidden()) return;
      if (newBot && isNewBotShortcut(e)) {
        if (jumpKeysBlocked(e.target)) return;
        e.preventDefault();
        newBot();
        return;
      }
      if (help && isHelpShortcut(e)) {
        // a bare ? is a letter: only outside every text field (the message box too)
        if (jumpKeysBlocked(e.target) || (!e.ctrlKey && !e.metaKey && (e.target as Element | null)?.closest?.('.ck-potato-field'))) return;
        e.preventDefault();
        help();
        return;
      }
      const list = isListShortcut(e);
      if (!list && !isPanelShortcut(e)) return;
      e.preventDefault();
      if (list) toggleList();
      else togglePanel();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [toggleList, togglePanel, newBot, help]);
}
