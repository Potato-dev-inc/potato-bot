// The two Claude brains of Potato Bot: "Claude (API key)" and "Claude (my plan)". Both take one of three tiers; the engine turns a tier
// into the model id (src-tauri/src/potato/service.rs `claude_model_for`). The plan brain runs the person's own Claude program: this file
// only asks whether it is there and signed in, and opens its own sign-in. Nothing here reads a sign-in file or a key.
import { invoke } from '@tauri-apps/api/core';
import { localized, t } from './i18n';

export type ClaudeTier = 'sonnet' | 'haiku' | 'opus';
export const CLAUDE_DEFAULT_TIER: ClaudeTier = 'sonnet';

export const CLAUDE_TIERS: readonly { id: ClaudeTier; label: string }[] = [
  { id: 'sonnet', label: 'Sonnet (balanced, the default)' },
  { id: 'haiku', label: 'Haiku (fastest, cheapest)' },
  { id: 'opus', label: 'Opus (most capable)' },
];

/** The tier a saved model value means (an empty value is the default; a full model id is read by its tier word). */
export function claudeTierOf(model: string | null | undefined): ClaudeTier {
  const m = (model ?? '').toLowerCase();
  return m.includes('haiku') ? 'haiku' : m.includes('opus') ? 'opus' : CLAUDE_DEFAULT_TIER;
}

export function claudeTierLabel(model: string | null | undefined): string {
  return t(CLAUDE_TIERS.find((x) => x.id === claudeTierOf(model))?.label ?? CLAUDE_TIERS[0].label);
}

export type PlanState = 'missing' | 'signed_out' | 'ready';

export interface ClaudePlanApi {
  state(): Promise<PlanState>;
  /** Opens the program's own sign-in in the browser. */
  signIn(): Promise<void>;
}

export const tauriClaudePlanApi: ClaudePlanApi = {
  state: () => invoke<PlanState>('potato_claude_plan_state'),
  signIn: () => invoke<void>('potato_claude_plan_sign_in'),
};

/** One plain line for each state of the plan brain (never a command for the person to type). */
export const PLAN_LINE: Record<PlanState, string> = localized({
  missing: 'The Claude program is not installed on this PC. Install it, then press Check again.',
  signed_out: 'The Claude program is not signed in.',
  ready: 'Signed in. This helper uses your Claude plan.',
});
