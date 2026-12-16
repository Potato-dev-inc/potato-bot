// Computer mode switch (the app window becomes the bot's computer). The app saves the switch and says so with the
// `potato://computer-mode` event, so every reader (the Potato list toggle, the Settings switch, the window) stays in step.
import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { isTauri } from '../lib/cockpit-api';

export const COMPUTER_MODE_EVENT = 'potato://computer-mode';

export interface ComputerModeView {
  /** The saved switch. */
  on: boolean;
  /** The saved switch has been read (until then, `on` is only a guess). */
  ready: boolean;
  /** A turn on or off is running (the computer may be starting). */
  busy: boolean;
  /** Turns it on or off. Resolves with the new value; rejects with the app's plain sentence. */
  set: (on: boolean) => Promise<boolean>;
}

export function useComputerMode(): ComputerModeView {
  const [on, setOn] = useState(false);
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let gone = false;
    let off: (() => void) | undefined;
    if (!isTauri()) {
      setReady(true);
      return;
    }
    void invoke<{ on: boolean }>('potato_computer_mode_get').then(
      (saved) => {
        if (!gone) setOn(saved.on);
      },
      () => undefined,
    ).finally(() => {
      if (!gone) setReady(true);
    });
    void listen<{ on: boolean }>(COMPUTER_MODE_EVENT, (event) => setOn(event.payload.on)).then((unlisten) => {
      if (gone) unlisten();
      else off = unlisten;
    });
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const set = useCallback(async (next: boolean) => {
    setBusy(true);
    try {
      const saved = await invoke<{ on: boolean }>('potato_computer_mode_set', { on: next });
      setOn(saved.on);
      return saved.on;
    } finally {
      setBusy(false);
    }
  }, []);

  return { on, ready, busy, set };
}
