// Phone wake-ups ("watches") on the desktop. Names mirror src-tauri/src/potato/watch/mod.rs (camelCase).
// Every call refuses while the Labs switch `potato_watch_enabled` is off, and answers `NOT_READY` until built.
// life-base: types and thin wrappers only; session `wake-core` owns this file.
import { invoke } from '@tauri-apps/api/core';
import type { PhoneEvent, Watch } from '@puppet-master/shared';

export type { PhoneEvent, Watch };

export const watchList = (bot?: string) => invoke<Watch[]>('potato_watch_list', { bot: bot ?? null });
/** The watch's id and the fields that change; `null` clears one. */
export type WatchChange = { id: string } & { [K in keyof Watch]?: Watch[K] | null };
export const watchSave = (watch: WatchChange) => invoke<Watch>('potato_watch_save', { watch });
export const watchRemove = (id: string) => invoke<void>('potato_watch_remove', { id });
