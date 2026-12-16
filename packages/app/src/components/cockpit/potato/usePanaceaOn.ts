// Whether the Labs switch `potato_panacea_enabled` is on (it adds Panacea to the sandbox set up wizard). Read from the settings file
// once, then again whenever the settings change. Off until the first read says otherwise.
import { useEffect, useState } from 'react';
import { loadSettings } from '../../../lib/settings';
import { subscribeSettingsRefresh } from '../../../lib/settings-sync';

export function usePanaceaOn(): boolean {
  const [on, setOn] = useState(false);
  useEffect(() => {
    let live = true;
    const read = () => {
      loadSettings().then(
        (settings) => {
          if (live) setOn((settings as { potato_panacea_enabled?: boolean }).potato_panacea_enabled === true);
        },
        () => {
          if (live) setOn(false);
        },
      );
    };
    read();
    const unsubscribe = subscribeSettingsRefresh(read);
    return () => {
      live = false;
      unsubscribe();
    };
  }, []);
  return on;
}
