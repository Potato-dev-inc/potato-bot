// Cockpit window (`index.html?cockpit=1`): the Potato Bot app.
import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { useCockpit } from './hooks/useCockpit';
import { useCompanions } from './hooks/useCompanions';
import { usePotatoState, readOpenBot, writeOpenBot } from './hooks/usePotato';
import { useGroupsOn } from './components/cockpit/potato/useGroupsOn';
import { useLendOn } from './components/cockpit/potato/useLendOn';
import { ComputerMode } from './components/cockpit/potato/ComputerMode';
import { useComputerMode } from './hooks/useComputerMode';
import { cockpitApi } from './lib/cockpit-api';
import { t, useLocale } from './lib/i18n';
import { tauriCompanionTransport } from './lib/companion';
import { tauriPotatoTransport } from './lib/potato';
import { tauriScreenTransport } from './lib/potatoScreen';
import { tauriSandboxTransport } from './lib/potato-sandbox';
import { registerSettingsOpener } from './lib/openSettingsAt';
import { resolveSettingsTab } from './lib/settings-entry';
import type { SettingsPageId } from './components/settings/model';
import { PotatoPage } from './components/cockpit/potato/PotatoPage';
import { pickOpenBot, totalUnread } from './components/cockpit/potato/model';
import { PotatoPaneView } from './components/cockpit/PotatoPaneView';
import { AppUpdateHost } from './components/updates/AppUpdateHost';
import { isSettingsShortcut } from './components/cockpit/potato/potato-keys';
import { Glyph } from './components/cockpit/potato/ui/Glyph';
import { PeopleIcon, SpacesRow } from './components/cockpit/SpacesRow';
import { useSpacesEnabled } from './lib/spaces';
import './styles/cockpit.css';

// Settings is opened rarely: its own chunk keeps the first load small.
const SettingsView = lazy(() => import('./components/cockpit/SettingsView').then((m) => ({ default: m.SettingsView })));
// Spaces is behind a Labs flag and opened on demand: its own chunk keeps the main bundle under the size warning.
const SpacesPage = lazy(() => import('./components/spaces/SpacesPage').then((m) => ({ default: m.SpacesPage })));

type View = 'potato' | 'settings' | 'pane' | 'spaces';

function initialView(): View {
  return new URLSearchParams(window.location.search).get('view') === 'settings' ? 'settings' : 'potato';
}

function initialTab(): SettingsPageId {
  return resolveSettingsTab(new URLSearchParams(window.location.search).get('tab')) ?? 'potato';
}

export default function CockpitApp() {
  const c = useCockpit();
  const companions = useCompanions();
  useLocale(); // re-render the sidebar words when the language changes
  const potato = usePotatoState();
  const [view, setView] = useState<View>(initialView);
  const [settingsTab, setSettingsTab] = useState<SettingsPageId>(initialTab);
  const [paneId, setPaneId] = useState<string | null>(null);
  const [potatoBotId, setPotatoBotId] = useState<string | null>(readOpenBot);
  const computer = useComputerMode();
  // Computer mode shows the screen of the bot that is open (or the first bot).
  const computerBot = pickOpenBot(potato.state?.bots ?? [], potatoBotId) ?? undefined;
  const groupsOn = useGroupsOn();
  const lendOn = useLendOn();
  const spacesOn = useSpacesEnabled();

  // Back on Chats from Settings or Spaces: read the state again (a key saved in Settings sends the page no event, so
  // "Add your AI key" stayed on the first-run card).
  const lastView = useRef(view);
  useEffect(() => {
    if (view === 'potato' && lastView.current !== 'potato') potato.refresh();
    lastView.current = view;
  }, [view, potato.refresh]);

  const potatoOn = potato.state?.enabled === true;
  // Computer mode owns the whole window: no app sidebar, the screen fills the rest (Settings and Spaces show as before).
  const computerActive = computer.on && potatoOn && !!computerBot && !(view === 'spaces' && spacesOn);
  // Settings opened from computer mode shows like normal Settings; the screen stays mounted (hidden) so it never reconnects.
  const computerShown = computerActive && view !== 'settings';
  // The Potato page is drawn once it has been on screen, and then stays mounted (hidden) under Settings and Spaces.
  const potatoVisible = view === 'potato' && !computerShown && !!potato.state && potatoOn;
  const [potatoSeen, setPotatoSeen] = useState(potatoVisible);
  useEffect(() => {
    if (potatoVisible) setPotatoSeen(true);
  }, [potatoVisible]);
  const keepPotato = (potatoVisible || potatoSeen) && potatoOn && !computerActive && (view === 'potato' || view === 'settings' || view === 'spaces');
  const openPotatoBot = (id: string) => {
    setPotatoBotId(id);
    writeOpenBot(id);
  };

  const openSettings = async (tab?: string) => {
    setSettingsTab(resolveSettingsTab(tab) ?? 'potato');
    setView('settings');
  };
  const nav = { ...c, openSettings };

  useEffect(() => {
    registerSettingsOpener((tab) => {
      setSettingsTab(resolveSettingsTab(tab) ?? 'potato');
      setView('settings');
    });
    return () => registerSettingsOpener(null);
  }, []);

  // Ctrl+, opens Settings from any page; pressed again inside Settings it goes back (like Esc).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || !isSettingsShortcut(e)) return;
      e.preventDefault();
      if (view === 'settings') setView('potato');
      else void openSettings('potato');
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  useEffect(() => {
    let disposed = false;
    let off: (() => void) | undefined;
    void cockpitApi
      .onView((e) => {
        if (e.view === 'potato') {
          if (e.bot) openPotatoBot(e.bot);
          setView('potato');
        }
      })
      .then((u) => (disposed ? u() : (off = u)));
    return () => {
      disposed = true;
      off?.();
    };
  }, []);

  const pane = paneId ? c.registry.panes.get(paneId) : undefined;
  if (view === 'pane' && paneId && pane) {
    return (
      <div className="cockpit" data-theme={c.theme}>
        <main className="ck-main">
          <PotatoPaneView
            c={nav}
            paneId={paneId}
            onBack={() => {
              setPaneId(null);
              setView('potato');
            }}
          />
        </main>
        <Toasts toasts={c.toasts} />
      </div>
    );
  }

  // On the Potato Bot page the bot list is the sidebar: Settings and Spaces sit in its bottom row.
  const potatoShown = view === 'potato' && !computerShown && !!potato.state && potatoOn;
  return (
    <div className={`cockpit${computerShown ? ' ck-cockpit--computer' : ''}${potatoShown ? ' ck-cockpit--potato' : ''}`} data-theme={c.theme}>
      {!computerShown && !potatoShown && (
        <aside className="ck-sidebar">
          <button
            type="button"
            className={`ck-row ck-row--flat${view === 'potato' ? ' is-active' : ''}`}
            aria-current={view === 'potato' ? 'true' : undefined}
            onClick={() => setView('potato')}
          >
            <span className="ck-row-glyph ck-row-glyph--icon ck-row-glyph--potato" aria-hidden="true">
              <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                <path d="M3 3.5h10a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H8l-3 2.25V11.5H3a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1Z" />
              </svg>
            </span>
            <span className="ck-row-main">
              <span className="ck-row-title">{t('Chats')}</span>
            </span>
            {potato.state && totalUnread(potato.state.bots) > 0 && <span className="ck-count">{totalUnread(potato.state.bots)}</span>}
          </button>
          <SpacesRow enabled={spacesOn} open={view === 'spaces' && spacesOn} onOpen={() => setView('spaces')} />
          <button
            type="button"
            className={`ck-row ck-row--flat${view === 'settings' ? ' is-active' : ''}`}
            aria-current={view === 'settings' ? 'true' : undefined}
            onClick={() => void openSettings('potato')}
          >
            <span className="ck-row-glyph ck-row-glyph--icon" aria-hidden="true"><Glyph name="gear" /></span>
            <span className="ck-row-main">
              <span className="ck-row-title">{t('Settings')}</span>
            </span>
          </button>
        </aside>
      )}
      <main className="ck-main">
        {computerActive && computerBot && (
          <div className="ck-computer-host" hidden={view === 'settings'}>
            <ComputerMode bot={{ id: computerBot.id, name: computerBot.name }} onOpenSettings={() => void openSettings('potato')} />
          </div>
        )}
        {keepPotato && potato.state && (
          // Settings and Spaces open over the page without unmounting it: the bot's screen stays connected and the chat keeps its place.
          <div className="ck-potato-keep" hidden={view !== 'potato'}>
            <PotatoPage
              hidden={view !== 'potato'}
              state={potato.state}
              version={potato.version}
              transport={tauriPotatoTransport}
              companionTransport={tauriCompanionTransport}
              companions={companions.companions}
              openBotId={potatoBotId}
              groupsOn={groupsOn}
              lendOn={lendOn}
              onOpenBot={openPotatoBot}
              onChanged={() => {
                potato.refresh();
                companions.refresh();
              }}
              onCompanionsChanged={companions.refresh}
              panes={c.registry.paneList.map((p) => ({
                id: p.info.id,
                agentType: p.info.agent_type,
                title: p.info.title ?? null,
                lane: p.info.lane ?? null,
              }))}
              onOpenPane={(id) => {
                setPaneId(id);
                setView('pane');
              }}
              paneExists={(id) => c.registry.panes.has(id)}
              onNotify={c.notify}
              onOpenSettings={() => void openSettings('potato')}
              screenTransport={tauriScreenTransport}
              sandboxTransport={tauriSandboxTransport}
              cockpit={nav}
              listExtra={
                spacesOn ? (
                  <button type="button" className="ck-icon-btn" aria-label={t('Spaces')} title={t('Spaces')} onClick={() => setView('spaces')}>
                    <PeopleIcon />
                  </button>
                ) : undefined
              }
            />
          </div>
        )}
        {view === 'settings' ? (
          <Suspense fallback={null}>
            <SettingsView
              initialTab={settingsTab}
              onBack={() => setView('potato')}
              onPageChange={setSettingsTab}
            />
          </Suspense>
        ) : view === 'spaces' && spacesOn ? (
          <Suspense fallback={null}>
            <SpacesPage />
          </Suspense>
        ) : computerShown || (potato.state && potatoOn) ? null : potato.state ? (
          <div className="ck-spawn ck-spawn--plain">
            <h1 className="ck-title">{t('Potato Bot is off')}</h1>
            <p className="ck-sub">{t('Turn it on in Settings, then come back here.')}</p>
            <button type="button" className="ck-btn ck-btn--secondary" onClick={() => void openSettings('potato')}>
              {t('Open Settings')}
            </button>
          </div>
        ) : (
          <div className="ck-spawn ck-spawn--plain">
            <h1 className="ck-title">{t('Potato Bot')}</h1>
            <p className="ck-sub">{t('Starting up…')}</p>
          </div>
        )}
      </main>
      <Toasts toasts={c.toasts} />
      <AppUpdateHost />
    </div>
  );
}

function Toasts({ toasts }: { toasts: { id: number; text: string; action?: { label: string; run: () => void } }[] }) {
  return (
    <div className="ck-toasts" aria-live="polite">
      {toasts.map((t) => (
        <div className="ck-toast" key={t.id}>
          <span>{t.text}</span>
          {t.action && (
            <button type="button" className="ck-toast-action" onClick={t.action.run}>
              {t.action.label}
            </button>
          )}
        </div>
      ))}
    </div>
  );
}
