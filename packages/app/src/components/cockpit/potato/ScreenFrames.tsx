// The iframes of one screen link. A renewed link loads in a second, invisible frame behind the shown one; when it is
// connected it takes over (same element, so nothing reloads or flashes). See useScreenLink.
import type { ScreenLinkView } from './useScreenLink';

const BEHIND = { position: 'absolute', inset: 0, opacity: 0, pointerEvents: 'none' } as const;

export function ScreenFrames({ view, title, className, tabIndex, onLoad }: { view: ScreenLinkView; title: string; className: string; tabIndex?: number; onLoad?: () => void }) {
  return (
    <>
      {view.frames.map((f) => (
        <iframe
          key={f.key}
          ref={f.staged ? view.stagedFrame : view.frame}
          className={className}
          style={f.staged ? BEHIND : undefined}
          title={title}
          src={f.src}
          sandbox="allow-scripts allow-same-origin"
          allow="clipboard-read; clipboard-write"
          tabIndex={f.staged ? -1 : tabIndex}
          aria-hidden={f.staged || undefined}
          onLoad={f.staged ? undefined : onLoad}
        />
      ))}
    </>
  );
}
