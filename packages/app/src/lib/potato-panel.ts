// The right bot panel of the Potato Bot page: its tabs and the words around them. Each tab's own client code goes in
// its own file later (the Routines phase adds lib/potato-routines.ts, and so on); this file only names the tabs.
import { localized, t } from './i18n';

export type PanelTab = 'computer' | 'routines' | 'skills' | 'memory' | 'advanced' | 'life';

export const PANEL_TABS: readonly { id: PanelTab; label: string }[] = [
  { id: 'computer', label: 'Its computer' },
  { id: 'routines', label: 'Routines' },
  { id: 'skills', label: 'Skills' },
  { id: 'memory', label: 'Memory' },
  { id: 'advanced', label: 'Settings' },
];

export const DEFAULT_TAB: PanelTab = 'computer';

/** One line at the top of each tab: what this tab is for. */
export const TAB_INTRO = localized({
  computer: "The helper's own computer. See it work, or take over.",
  routines: 'Things this helper does on a schedule, by itself.',
  skills: 'Extra know-how you can add to this helper.',
  memory: 'What this helper remembers, and what it promised to do.',
  advanced: (name: string) => t('Settings for {name} only. Settings for the whole app are at the bottom left.', { name }),
});

export const PANEL_COPY = localized({
  show: 'Show helper panel',
  hide: 'Hide helper panel',
  close: 'Close helper panel',
  noComputer: (name: string) => t('{name} has no computer here. Turn on Sandbox in Settings > Potato Bot > Labs.', { name }),
  computerOff: 'Its computer is off for this helper.',
  computerOffWhy: (name: string) => t('The computer is where {name} opens apps, browses the web and works on files for you.', { name }),
  computerOffLink: 'Turn it on in Settings › Tools',
  noComputerThrough: 'A helper that talks through your agents has no computer of its own.',
  /** The banner in the thread while the panel is not showing the computer. */
  needsYou: (name: string) => t('{name} needs you on the computer.', { name }),
  openComputer: 'Open its computer',
});
