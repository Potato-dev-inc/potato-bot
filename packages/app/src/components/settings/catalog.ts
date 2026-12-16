// The sections of Settings. Potato Bot is the product now; Labs switches stay to turn it and its
// computer off.
import type { LaterItem, SectionDef } from './model';
import { potatoRows } from './sections/PotatoSection';
import { phoneRows } from './sections/PhoneSection';
import { spacesRows } from './sections/SpacesRows';
import { vaultRows } from './sections/VaultSection';

export const BASE_SECTIONS: SectionDef[] = [
  { id: 'potato', title: 'Potato Bot', blurb: 'Helpers, their brains, agents and their computer.', rows: [...potatoRows, ...spacesRows] },
  { id: 'phone', title: 'Phone', blurb: 'Use your bots from your phone.', rows: phoneRows },
  { id: 'vault', title: 'Vault', blurb: 'Logins, cards and details your bots can use without seeing them.', rows: vaultRows, icon: 'vault' },
];

export const SECTIONS: SectionDef[] = BASE_SECTIONS;

/** Features that are planned but not built. Shown as plain text on the "Coming later" page. */
export const LATER_ITEMS: LaterItem[] = [];
