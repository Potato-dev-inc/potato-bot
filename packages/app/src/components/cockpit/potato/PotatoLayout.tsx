// The three regions of the Potato Bot page: the bot list on the left, the thread in the middle and, when it is open,
// the bot panel on the right. The list and the panel are resizable (ResizeHandle); their sizes live in `layout`.
// This component only places things: what goes in each slot is up to the page.
import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type ReactNode } from 'react';
import { t } from '../../../lib/i18n';
import { LIST_MAX, LIST_COLLAPSE_BELOW, LIST_MIN, listShownWidth, panelDocks, PANEL_MAX, PANEL_MIN } from '../../../lib/potato-layout';
import { LIST_COPY } from '../../../lib/potato-list';
import { ResizeHandle } from './ResizeHandle';
import type { PotatoLayout } from './usePotatoLayout';
import '../../../styles/cockpit-potato.css';

/** Narrower than this (the New look only) the page is a phone: the list is a drawer. */
const PHONE_BELOW = 600;

export interface PotatoLayoutProps {
  layout: PotatoLayout;
  list: ReactNode;
  thread: ReactNode;
  /** The panel's contents. Null: no panel slot at all (the panel is closed). */
  panel: ReactNode | null;
  /** The Labs switch "New look": adds the `ck-potato-duet` class that scopes the new colours and shapes. */
  duet?: boolean;
}

export function PotatoLayout({ layout, list, thread, panel, duet = false }: PotatoLayoutProps) {
  const page = useRef<HTMLDivElement>(null);
  const shown = listShownWidth(layout);
  // A window too narrow for list + thread + panel: the panel floats over the thread instead of squeezing it, and it
  // starts closed (the choice is not forgotten: it opens again with its button).
  const [room, setRoom] = useState(0);
  useLayoutEffect(() => {
    const el = page.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const watch = new ResizeObserver(() => setRoom(el.clientWidth));
    watch.observe(el);
    setRoom(el.clientWidth);
    return () => watch.disconnect();
  }, []);
  const docked = panelDocks(room, shown, layout.panelWidth);
  const { setPanelOpen } = layout;
  useEffect(() => {
    if (!docked) setPanelOpen(false);
  }, [docked, setPanelOpen]);
  // A very narrow window folds the list into its strip once; the strip's button opens it again (the effect is below, with `phone`).
  const tight = room > 0 && room < LIST_COLLAPSE_BELOW;
  const mini = useRef(layout.listMini);
  mini.current = layout.listMini;
  const { toggleList } = layout;
  // The "New look" on a phone: the list is a drawer behind the head's menu button, over the thread.
  const phone = duet && room > 0 && room < PHONE_BELOW;
  const drawer = phone && !layout.listMini;
  // Narrowing to a phone with the list open folds it, so the drawer does not pop up by itself.
  useEffect(() => {
    if ((tight || phone) && !mini.current) toggleList();
  }, [tight, phone, toggleList]);
  // An open drawer: focus goes to the open helper; Escape closes it and hands focus back to the menu button.
  useEffect(() => {
    if (!drawer) return;
    const root = page.current;
    (root?.querySelector<HTMLElement>('.ck-potato-list .ck-potato-conv.is-active') ?? root?.querySelector<HTMLElement>('.ck-potato-list .ck-potato-conv'))?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      toggleList();
      root?.querySelector<HTMLElement>('.ck-potato-head-menu')?.focus();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [drawer, toggleList]);
  const style = {
    '--potato-list-w': `${layout.listWidth}px`,
    '--potato-list-shown': `${shown}px`,
    '--potato-panel-w': `${layout.panelWidth}px`,
  } as CSSProperties;

  return (
    <div className={`ck-potato-page${layout.listMini ? ' is-mini' : ''}${docked ? '' : ' is-floating'}${duet ? ' ck-potato-duet' : ''}${phone ? ' is-phone' : ''}`} ref={page} style={style} onClick={(e) => drawer && (e.target as HTMLElement).closest('.ck-potato-conv') && toggleList()}>
      {drawer && <button type="button" className="ck-potato-scrim" aria-label={LIST_COPY.hide} onClick={toggleList} />}
      {list}
      <ResizeHandle
        label={LIST_COPY.resize}
        grows="right"
        value={shown}
        min={LIST_MIN}
        max={LIST_MAX}
        onChange={layout.dragList}
        onReset={layout.resetList}
      />
      <div className="ck-potato-main">{thread}</div>
      {panel !== null && (
        <>
          {docked && (
            <ResizeHandle
              label={t('Resize the bot panel')}
              grows="left"
              value={layout.panelWidth}
              min={PANEL_MIN}
              max={PANEL_MAX}
              onChange={(raw) => layout.dragPanel(raw, page.current?.clientWidth ?? 0)}
              onReset={layout.resetPanel}
            />
          )}
          <aside className="ck-potato-panel" aria-label={t('Helper panel')}>
            {panel}
          </aside>
        </>
      )}
    </div>
  );
}
