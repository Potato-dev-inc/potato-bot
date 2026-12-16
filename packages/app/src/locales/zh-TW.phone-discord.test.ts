// @vitest-environment jsdom
// Every sentence of the Discord sign-in card has a zh-TW entry, and there are no dead entries.
import { afterEach, describe, expect, it } from 'vitest';
import { DISCORD_COPY } from '../components/settings/DiscordLoginCard';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { ZH_TW } from './zh-TW';
import { ZH_TW_PHONE_DISCORD } from './zh-TW.phone-discord';

afterEach(() => resetLocaleForTests(['en-US']));

const all: string[] = Object.values(DISCORD_COPY);

describe('zh-TW Discord sign-in card', () => {
  it('has an entry for every sentence', () => {
    expect(all.filter((s) => !(s in ZH_TW))).toEqual([]);
  });
  it('has no dead keys', () => {
    expect(Object.keys(ZH_TW_PHONE_DISCORD).filter((k) => !all.includes(k))).toEqual([]);
  });
  it('translates when the language is zh-TW', () => {
    setLocalePref('zh-TW');
    expect(ZH_TW['Sign in with Discord']).toBe('使用 Discord 登入');
  });
});
