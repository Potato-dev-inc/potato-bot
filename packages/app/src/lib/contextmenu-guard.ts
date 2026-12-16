// The browser's own right-click menu (Back, Refresh, Save as, Print) has no place in the app. It stays where it is useful:
// in a text box (Cut, Copy, Paste), over selected text (Copy), and in a terminal. Elsewhere a click that no part of the app
// answered does nothing. The parts that have their own menu call preventDefault themselves.
export function allowsNativeContextMenu(target: EventTarget | null, selection: string): boolean {
  if (selection.trim() !== '') return true;
  if (!(target instanceof Element)) return false;
  return target.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"], .xterm, [data-native-contextmenu]') !== null;
}

/** Called once at start-up. Returns the way to take it off again. */
export function installContextMenuGuard(doc: Document = document): () => void {
  const onMenu = (e: MouseEvent) => {
    if (e.defaultPrevented) return;
    if (!allowsNativeContextMenu(e.target, doc.defaultView?.getSelection()?.toString() ?? '')) e.preventDefault();
  };
  doc.addEventListener('contextmenu', onMenu);
  return () => doc.removeEventListener('contextmenu', onMenu);
}
