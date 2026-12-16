// No sleep: keeps this PC and the bot's computer awake. The app saves the prefs and says so with `potato://no-sleep`,
// so the Settings switch and the computer mode bar stay in step.
import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { isTauri } from '../lib/cockpit-api';

export const NO_SLEEP_EVENT = 'potato://no-sleep';

export interface NoSleepState {
  /** The switch in Settings. */
  on: boolean;
  /** Also stay awake while computer mode is on (default on). */
  inComputerMode: boolean;
  /** The PC is being kept awake right now. */
  awake: boolean;
}

export interface NoSleepView extends NoSleepState {
  ready: boolean;
  set: (change: Partial<Pick<NoSleepState, 'on' | 'inComputerMode'>>) => Promise<NoSleepState>;
}

const DEFAULTS: NoSleepState = { on: false, inComputerMode: true, awake: false };

export function useNoSleep(): NoSleepView {
  const [state, setState] = useState<NoSleepState>(DEFAULTS);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let gone = false;
    let off: (() => void) | undefined;
    if (!isTauri()) {
      setReady(true);
      return;
    }
    void invoke<NoSleepState>('potato_no_sleep_get')
      .then(
        (saved) => {
          if (!gone) setState(saved);
        },
        () => undefined,
      )
      .finally(() => {
        if (!gone) setReady(true);
      });
    void listen<NoSleepState>(NO_SLEEP_EVENT, (event) => setState(event.payload)).then((unlisten) => {
      if (gone) unlisten();
      else off = unlisten;
    });
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const set = useCallback(async (change: Partial<Pick<NoSleepState, 'on' | 'inComputerMode'>>) => {
    const saved = await invoke<NoSleepState>('potato_no_sleep_set', change);
    setState(saved);
    return saved;
  }, []);

  return { ...state, ready, set };
}
