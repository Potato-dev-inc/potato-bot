// Settings > Vault: one row that holds the whole Vault page (see ../vault/VaultPage.tsx).
import type { RowDef } from '../model';
import { VaultPage } from '../vault/VaultPage';

export const vaultRows: RowDef[] = [
  {
    id: 'vault-panel',
    label: 'Vault',
    hint: 'Logins, cards and details your bots can use without ever seeing the password or card number.',
    keywords: 'vault password login card payment identity address email phone secure note saved credit',
    render: (env) => <VaultPage confirm={env.confirm} />,
  },
];
