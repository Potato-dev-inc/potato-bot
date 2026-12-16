// The handoff jobs, read when the page opens and again on every `potato://handoff-changed`. `enabled` false: nothing is read.
import { useCallback, useEffect, useState } from 'react';
import type { HandoffJob, HandoffTransport } from '../../../lib/potato-handoff';

export function useHandoffJobs(transport: HandoffTransport, enabled = true): { jobs: HandoffJob[]; loaded: boolean; refresh: () => void } {
  const [jobs, setJobs] = useState<HandoffJob[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [tick, setTick] = useState(0);
  const refresh = useCallback(() => setTick((n) => n + 1), []);
  useEffect(() => {
    if (!enabled) {
      setJobs([]);
      setLoaded(false);
      return;
    }
    let live = true;
    transport.jobs().then(
      (next) => {
        if (live) {
          setJobs(next);
          setLoaded(true);
        }
      },
      () => {
        if (live) setLoaded(true);
      },
    );
    return () => {
      live = false;
    };
  }, [transport, enabled, tick]);
  useEffect(() => {
    if (!enabled) return;
    let off: (() => void) | undefined;
    let live = true;
    transport.onChanged(refresh).then(
      (un) => (live ? (off = un) : un()),
      () => {},
    );
    return () => {
      live = false;
      off?.();
    };
  }, [transport, enabled, refresh]);
  return { jobs, loaded, refresh };
}
