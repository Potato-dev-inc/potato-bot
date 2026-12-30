// Is a plan really ready to think? One answer per plan for the welcome and the "plan used up" card: a tick needs a real
// "ready" (Claude) or "Works." (OpenCode Go). Every question has a time limit, so no screen spins for ever.
import { useCallback, useEffect, useRef, useState } from 'react';
import { plainError, type BrainKind, type PotatoTransport } from './potato';
import type { ClaudePlanApi, PlanState } from './potato-claude';
import { t } from './i18n';

export const CHECK_TIMEOUT_MS = 35_000;
const SIGN_IN_EVERY_MS = 3_000;
const SIGN_IN_TRIES = 40;

export function withTimeout<T>(promise: Promise<T>, ms = CHECK_TIMEOUT_MS): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(t('The check took too long. Try again.'))), ms);
    promise.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

export type BrainWords = Partial<Record<BrainKind, string>>;

/** The same states as the welcome, one word per brain, for the model menu and Settings. Asks this PC only: nothing is sent. */
export async function brainWords(transport: Pick<PotatoTransport, 'state' | 'goPlanState'>, claudeApi: ClaudePlanApi): Promise<BrainWords> {
  const words: BrainWords = {};
  await Promise.all([
    claudeApi.state().then((s) => {
      words.anthropic_plan = s === 'ready' ? t('Ready') : s === 'signed_out' ? t('Not signed in') : t('Not on this PC');
    }),
    transport.goPlanState().then((p) => {
      words.go = p.checkedOk ? t('Ready') : p.source ? t('Found on this PC') : p.installed ? t('Not signed in') : t('Not on this PC');
    }),
    transport.state().then((s) => {
      words.deepseek = !s.key.set ? t('Needs a key') : s.key.checkedOk ? t('Ready') : t('Key not checked');
    }),
  ].map((p) => p.catch(() => {})));
  return words;
}

export type ClaudeReady = 'checking' | 'failed' | PlanState;

export type GoReady =
  /** `found`: a key or OpenCode's sign-in is there and nobody has asked for it to be checked. */
  | { kind: 'checking' | 'ready' | 'found' | 'none' | 'missing' }
  | { kind: 'failed'; error: string };

export interface BrainReadiness {
  claude: ClaudeReady;
  go: GoReady;
  /** The browser sign-in is open and we are looking for its end. */
  waiting: boolean;
  /** Why the sign-in did not finish. */
  signInProblem: string | null;
  signIn(): void;
  recheckClaude(): void;
  recheckGo(): void;
  /** The check itself, which sends the key or sign-in: only for a press. True only for "Works.". */
  checkGo(): Promise<boolean>;
}

export function useBrainReadiness(transport: PotatoTransport, claudeApi: ClaudePlanApi): BrainReadiness {
  const [claude, setClaude] = useState<ClaudeReady>('checking');
  const [go, setGoState] = useState<GoReady>({ kind: 'checking' });
  const goNow = useRef(go);
  const setGo = useCallback((next: GoReady) => {
    goNow.current = next;
    setGoState(next);
  }, []);
  const [waiting, setWaiting] = useState(false);
  const [signInProblem, setSignInProblem] = useState<string | null>(null);
  const alive = useRef(true);
  // A late answer to an older question must not replace a newer one.
  const claudeSeq = useRef(0);
  const goSeq = useRef(0);
  const signing = useRef(false);

  const readClaude = useCallback(async (): Promise<ClaudeReady> => {
    const seq = ++claudeSeq.current;
    let next: ClaudeReady;
    try {
      next = await withTimeout(claudeApi.state());
    } catch {
      next = 'failed';
    }
    if (alive.current && seq === claudeSeq.current) setClaude(next);
    return next;
  }, [claudeApi]);

  const checkGo = useCallback(async (): Promise<boolean> => {
    const seq = ++goSeq.current;
    let next: GoReady;
    try {
      await withTimeout(transport.checkGoKey());
      next = { kind: 'ready' };
    } catch (error) {
      next = { kind: 'failed', error: plainError(error, t('Could not check OpenCode Go. Try again.')) };
    }
    if (alive.current && seq === goSeq.current) setGo(next);
    return next.kind === 'ready';
  }, [transport, setGo]);

  /** `again`: the person pressed. Without a press nothing is sent over the network. */
  const readGo = useCallback(async (again: boolean) => {
    const seq = ++goSeq.current;
    try {
      const plan = await withTimeout(transport.goPlanState());
      if (!alive.current || seq !== goSeq.current) return;
      if (plan.checkedOk) setGo({ kind: 'ready' });
      else if (plan.source === null) setGo({ kind: plan.installed ? 'none' : 'missing' });
      else if (again) await checkGo();
      else if (goNow.current.kind !== 'ready' && goNow.current.kind !== 'failed') setGo({ kind: 'found' });
    } catch {
      if (alive.current && seq === goSeq.current) setGo({ kind: 'failed', error: t('Could not check OpenCode Go. Try again.') });
    }
  }, [transport, checkGo, setGo]);

  useEffect(() => {
    alive.current = true;
    void readClaude();
    void readGo(false);
    // The person signs in somewhere else and comes back.
    const back = () => {
      void readClaude();
      void readGo(false);
    };
    window.addEventListener('focus', back);
    return () => {
      alive.current = false;
      window.removeEventListener('focus', back);
    };
  }, [readClaude, readGo]);

  const signIn = useCallback(() => {
    if (signing.current) return;
    signing.current = true;
    setWaiting(true);
    setSignInProblem(null);
    void (async () => {
      try {
        await withTimeout(claudeApi.signIn());
        let state: ClaudeReady = 'signed_out';
        for (let i = 0; i < SIGN_IN_TRIES && alive.current && state !== 'ready'; i++) {
          await new Promise((resolve) => setTimeout(resolve, SIGN_IN_EVERY_MS));
          state = await readClaude();
        }
        if (alive.current && state !== 'ready') setSignInProblem(t('Still not signed in. Press Sign in to try again.'));
      } catch {
        if (alive.current) setSignInProblem(t('Could not open the sign-in. Try again.'));
      } finally {
        signing.current = false;
        if (alive.current) setWaiting(false);
      }
    })();
  }, [claudeApi, readClaude]);

  return {
    claude,
    go,
    waiting: waiting && claude !== 'ready',
    signInProblem: claude === 'ready' ? null : signInProblem,
    signIn,
    recheckClaude: useCallback(() => void readClaude(), [readClaude]),
    recheckGo: useCallback(() => {
      // Only a check the person already asked for is asked again; a sign-in found now waits for "Use".
      const failed = goNow.current.kind === 'failed';
      setGo({ kind: 'checking' });
      void readGo(failed);
    }, [readGo, setGo]),
    checkGo,
  };
}
