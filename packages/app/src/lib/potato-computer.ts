// The words of the Computer tab and the full-window computer (P3). Plain English, short sentences.
import { localized, t } from './i18n';
import { STATE_WORD, formatSize, osLabel, type SandboxState, type SandboxView } from './potato-sandbox';

export const COMPUTER_COPY = localized({
  screenOf: (name: string) => t('{name}’s screen', { name }),
  takeControl: 'Take control',
  /** The person hands the computer back. */
  imDone: "I'm done",
  skip: 'Skip',
  /** The hover pill on the preview, and its label. */
  open: 'Open',
  openLabel: 'Open in full window',
  retry: 'Retry',
  asleep: 'Asleep',
  wake: 'Wake',
  waking: 'Waking up…',
  couldNotWake: 'Could not start',
  wakeFirst: 'Wake the computer first.',
  // the full window
  overlayTitle: (name: string) => t('{name}’s computer', { name }),
  close: 'Close',
  closeHint: 'Close (Esc)',
  confirmTitle: (name: string) => t('Hand the computer back to {name}?', { name }),
  confirmBody: (name: string) => t('{name} goes on from where you stopped.', { name }),
  keepControl: 'Keep control',
  // the clipboard buttons (control view only)
  paste: 'Paste',
  pasteHint: 'Paste what you copied on this PC into the computer. Text only.',
  copyOut: 'Copy',
  copyHint: 'Copy what the computer copied onto this PC. Text only.',
  pasted: 'Pasted.',
  copied: 'Copied.',
  clipboardEmpty: 'Your clipboard has no text.',
  clipboardBlocked: 'Windows would not let the app use the clipboard. Click in the screen and press Ctrl+V to paste.',
  clipboardTooBig: 'That is too long to paste here.',
  handBack: 'Hand back',
  // the maintenance section
  sectionTitle: 'The computer',
  start: 'Start',
  stop: 'Stop',
  restart: 'Restart',
  settings: 'Open sandbox settings',
  setUpTitle: 'Set up the computer',
  setUpBody: (name: string) =>
    t('{name} can use a small private computer, with its own browser and files. It cannot see your files or accounts.', { name }),
  setUpButton: 'Set up the computer',
  settingUp: (percent: number) => t('Setting up the computer… {percent}%', { percent: Math.round(percent) }),
  showSetUp: 'Show',
  unfinishedTitle: "Setup didn't finish",
  unfinishedBody:
    'Setting up the computer was cut off, for example because the app was closed. You can pick it up where it stopped, or start over.',
  unfinishedBodyNoResume: 'Setting up the computer was cut off, and it cannot be picked up from here. Start over to set it up again.',
  continueSetUp: 'Continue setup',
  continuing: 'Continuing…',
  startOver: 'Start over',
  startOverTitle: 'Start over?',
  startOverBody: 'The unfinished computer is deleted and set up begins again from the start.',
  labsOff: (name: string) => t('{name} has no computer here. Turn on Sandbox in Settings > Potato Bot > Labs.', { name }),
});

/** `Running`, `Running. Uses 3.7 GB`. Each combination is one sentence key, so the join is the translator's. */
export function sandboxLine(view: SandboxView): string {
  const state = STATE_WORD[view.state];
  const os = view.activeDesktop && view.desktops.length > 0 ? osLabel(view.activeDesktop) : null;
  const size = view.diskBytes !== null && (view.state === 'running' || view.state === 'stopped') ? formatSize(view.diskBytes) : null;
  if (os && size) return t('{state}. {os}. Uses {size}', { state, os, size });
  if (os) return t('{state}. {os}', { state, os });
  if (size) return t('{state}. Uses {size}', { state, size });
  return state;
}

/** Whether the screen can be looked at: the sandbox runs, or nobody can say (no sandbox reading). */
export function screenReady(state: SandboxState | null): boolean {
  return state === null || state === 'running';
}

/** The "Apps from your PC" card and its picker (Labs `potato_lend_app_enabled`, Windows only). */
export const LEND_COPY = localized({
  title: 'Apps from your PC',
  empty: (name: string) =>
    t('{name} can use Windows apps you already have open, like LINE.', {
      name,
    }),
  emptyHint: 'You can take it back at any time. It never moves your mouse.',
  lendButton: 'Lend an open app',
  stateFree: (name: string) => t('Ready. {name} can use it now.', { name }),
  picturePaused: 'Picture paused',
  stateBot: (name: string) => t('{name} is using it', { name }),
  stateYou: (name: string) => t('You have control. {name} is waiting for you.', { name }),
  stateNeedsYou: (name: string, reason: string | null) =>
    reason ? t('{name} needs you: {reason}', { name, reason }) : t('{name} needs you', { name }),
  takeControl: 'Take control',
  handBack: 'Hand back',
  bringBack: 'Bring back',
  /** Shown in place of the row for a few seconds after Bring back. */
  returned: (app: string) => t('{app} is yours again.', { app }),
  modeLabel: 'Show the app',
  visible: 'Show it',
  visibleHint: 'Stays where it is, with a border',
  hidden: 'Keep it out of my way',
  hiddenHint: 'Still running, see-through',
  pickerTitle: 'Lend an app',
  pickerIntro: 'Pick an app you have open on this PC.',
  /** `app` is the picked app's name, or null before a pick. */
  willUse: (name: string, app: string | null) =>
    app
      ? t("{name} will read and type in {app} as you. It won't type passwords. Take control any time.", { name, app })
      : t("{name} will read and type in this app as you. It won't type passwords. Take control any time.", { name }),
  elevated: 'Opened as administrator. Close it and open it normally to lend it.',
  showElevated: (count: number) => t("Show {count} more that can't be lent", { count }),
  otherApps: 'Other apps',
  noWindows: 'No open apps yet. Open the app now and it will show up here.',
  /** `app` is the picked app's name, or null before a pick. */
  lend: (app: string | null) => (app ? t('Lend {app}', { app }) : t('Lend this app')),
  cancel: 'Cancel',
  loading: 'Looking for open apps…',
  // lending a web app (Electron or WebView2): the app restarts with a door the bot reaches through a filter
  webBadge: 'Can be lent as a web app',
  webLabel: 'Web app',
  restartTitle: (app: string) => t('Restart {app} to lend it as a web app?', { app }),
  restartBody: (app: string) =>
    t('{app} has to close and open again. It opens in the same place and does not take over your screen. Save your work in it first.', {
      app,
    }),
  webReach: 'The bot can use anything the page can, including the frames of other sites embedded in it and links that lead out of the app.',
  restartAndLend: 'Restart and lend',
  lendAsPicture: 'Lend as picture only',
  restartNormally: 'Restart normally',
  restarting: (app: string) => t('Restarting {app}…', { app }),
  pagesTitle: 'Pick the pages to lend',
  pagesHint: (name: string) => t('{name} can only use the pages you tick.', { name }),
  mainWindow: 'Main window',
  pageBlocked: 'This page can only be lent as a picture',
  needPage: 'Tick at least one page.',
  notPlaced: 'The window could not be put back exactly where it was.',
  webFailed: (app: string) => t('{app} could not be lent as a web app.', { app }),
  webFailedCloseFailed: 'It would not close.',
  webFailedNode: 'Its page can run programs on your PC, so it can only be lent as a picture.',
  pictureInstead: (app: string) => t('Lend {app} as a picture instead?', { app }),
  didTitle: (name: string) => t('What {name} did', { name }),
  didEmpty: 'Nothing yet.',
  offerTitle: (app: string) => t('Restart {app} normally?', { app }),
  offerBody:
    'It was restarted so the bot could use it. Restarting it again puts it back as it was. Script the bot added can keep running in the app until it is restarted.',
  restartNow: 'Restart now',
  later: 'Later',
});
