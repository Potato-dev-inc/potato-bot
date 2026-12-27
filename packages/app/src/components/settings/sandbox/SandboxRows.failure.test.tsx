// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { setLocalePref } from '../../../lib/i18n';
import { emptyInstall, fakeSandboxTransport, type FakeSandboxSeed } from '../../../lib/potato-sandbox';
import { hasText, mountRows, settle, type Mounted } from '../test-utils';
import { makeSandboxRows } from './SandboxRows';

let mounted: Mounted | undefined;
afterEach(async () => {
  await mounted?.unmount();
  mounted = undefined;
  setLocalePref('en');
});

async function open(seed: FakeSandboxSeed) {
  mounted = await mountRows(makeSandboxRows(fakeSandboxTransport(seed)));
  await settle(6);
  return mounted.host;
}

const failed = { ...emptyInstall(), state: 'failed' as const, error: { code: 'SANDBOX_INSTALL_FAILED', message: 'Set up failed at "Installing the desktop and tools": Desktop base failed (exit 100)' } };

describe('the sandbox row after a set up that did not finish', () => {
  it('says what really failed, not that the app was closed', async () => {
    const host = await open({ status: { state: 'incomplete', canContinue: true, install: failed } });
    expect(hasText(host, 'Set up failed at "Installing the desktop and tools": Desktop base failed (exit 100)')).toBe(true);
    expect(hasText(host, 'cut off')).toBe(false);
    expect(hasText(host, 'Continue setup')).toBe(true);
  });

  it('a network failure names the button the row has', async () => {
    const network = { ...failed, error: { code: 'SANDBOX_INSTALL_FAILED', message: 'NETWORK: Temporary failure' } };
    const host = await open({ status: { state: 'incomplete', canContinue: true, install: network } });
    expect(hasText(host, 'then press Continue setup.')).toBe(true);
    expect(hasText(host, 'press Try again')).toBe(false);
  });

  it('says it in Traditional Chinese', async () => {
    setLocalePref('zh-TW');
    const host = await open({ status: { state: 'incomplete', canContinue: true, install: failed } });
    expect(hasText(host, '設定在「正在安裝桌面和工具」這一步失敗：Desktop base failed (exit 100)')).toBe(true);
  });

  it('after a Stop says it was stopped', async () => {
    const host = await open({ status: { state: 'incomplete', canContinue: true, install: { ...emptyInstall(), state: 'cancelled' } } });
    expect(hasText(host, 'Set up was stopped.')).toBe(true);
    expect(hasText(host, 'cut off')).toBe(false);
  });
});
