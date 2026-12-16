// Life notebooks on the desktop. Names mirror the Rust serde shapes in src-tauri/src/potato/life/mod.rs (camelCase).
// Every call refuses while the Labs switch `potato_life_enabled` is off (Rust answers `POTATO_LIFE_OFF`), and answers
// `NOT_READY` until the feature is built. life-base: types and thin wrappers only; session `life-core` owns this file.
import { invoke } from '@tauri-apps/api/core';

import type { LifeAppSite, LifeFact, LifeNotebook, LifeOp, LifeSummary } from '@puppet-master/shared';

// The wire types live in packages/shared/src/phone-api.ts (the phone page uses them too).
export type { LifeAppSite, LifeDate, LifeFact, LifeNote, LifeNotebook, LifeOp, LifeRule, LifeSection, LifeSource, LifeSummary, LifeTodo, LifePerson } from '@puppet-master/shared';
// life-core: add the screen hooks (useLife, fake transport) below this line.
export const lifeList = (bot: string) => invoke<LifeSummary[]>('potato_life_list', { bot });
export const lifeGet = (bot: string, id: string) => invoke<LifeNotebook>('potato_life_get', { bot, id });
export const lifeCreate = (bot: string, title: string) => invoke<LifeNotebook>('potato_life_create', { bot, title });
export const lifeApply = (bot: string, id: string, op: LifeOp) => invoke<LifeNotebook>('potato_life_apply', { bot, id, op });
export const lifeUndo = (bot: string, id: string) => invoke<LifeNotebook>('potato_life_undo', { bot, id });
export const factsList = (bot: string) => invoke<LifeFact[]>('potato_facts_list', { bot });
export const factsSave = (bot: string, text: string, kind: LifeFact['kind']) => invoke<LifeFact>('potato_facts_save', { bot, text, kind });
export const factsRemove = (bot: string, id: string) => invoke<void>('potato_facts_remove', { bot, id });
export const appSitesList = (bot: string) => invoke<LifeAppSite[]>('potato_app_sites_list', { bot });
export const appSitesRemove = (bot: string, app: string) => invoke<void>('potato_app_sites_remove', { bot, app });
