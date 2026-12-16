// "Start the bot computer when the app opens" (default on). The app saves it and says so with `potato://computer-autostart`.
import { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { isTauri } from '../lib/cockpit-api';

export const COMPUTER_AUTOSTART_EVENT = 'potato://computer-autostart';

export interface ComputerAutostartView {
  on: boolean;
  ready: boolean;
  set: (on: boolean) => Promise<void>;
}

export function useComputerAutostart(): ComputerAutostartView {
  const [on, setOn] = useState(true);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    let gone = false;
    let off: (() => void) | undefined;
    if (!isTauri()) {
      setReady(true);
      return;
    }
    void invoke<{ on: boolean }>('potato_computer_autostart_get')
      .then(
        (saved) => {
          if (!gone) setOn(saved.on);
        },
        () => undefined,
      )
      .finally(() => {
        if (!gone) setReady(true);
      });
    void listen<{ on: boolean }>(COMPUTER_AUTOSTART_EVENT, (event) => setOn(event.payload.on)).then((unlisten) => {
      if (gone) unlisten();
      else off = unlisten;
    });
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  const set = useCallback(async (next: boolean) => {
    const saved = await invoke<{ on: boolean }>('potato_computer_autostart_set', { on: next });
    setOn(saved.on);
  }, []);

  return { on, ready, set };
}
