// @vitest-environment jsdom
// The Advanced tab reads in Traditional Chinese: every t('...') sentence in its files has an entry, every COPY word is
// translated, and a few real screens come out in Chinese.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { Fragment, act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref, t } from '../lib/i18n';
import { ADVANCED_COPY, SITES_COPY, brainChoices, toolRows, versionWhen } from '../lib/potato-botsettings';
import { AGENTS_COPY } from '../lib/potato-agents';
import { SKILLS_COPY } from '../lib/potato-skills';
import { restoreLastBot, fakeTrashTransport } from '../lib/potato-trash';
import { ALWAYS_ALLOW_COPY, AdvancedAlwaysAllow } from '../components/cockpit/potato/AdvancedAlwaysAllow';
import { ASK_LEVELS, ASK_LEVEL_COPY, AdvancedAskLevel } from '../components/cockpit/potato/AdvancedAskLevel';
import { CHANGE_COPY } from '../components/cockpit/potato/SettingChangeNote';
import { MEMORY_COPY } from '../components/cockpit/potato/MemoryList';
import { READ_ALOUD_COPY } from '../components/cockpit/potato/ReadAloudSection';
import { AdvancedTools } from '../components/cockpit/potato/AdvancedTools';
import { ZH_TW } from './zh-TW';
import { ZH_TW_POTATO_ADVANCED } from './zh-TW.potato-advanced';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
afterEach(() => resetLocaleForTests(['en-US']));

const SRC = resolve(__dirname, '..');
const FILES = [
  'components/cockpit/potato/AdvancedTab.tsx',
  'components/cockpit/potato/AdvancedBot.tsx',
  'components/cockpit/potato/AdvancedAgents.tsx',
  'components/cockpit/potato/AdvancedAlwaysAllow.tsx',
  'components/cockpit/potato/AdvancedAskLevel.tsx',
  'components/cockpit/potato/AdvancedInstructions.tsx',
  'components/cockpit/potato/AdvancedModel.tsx',
  'components/cockpit/potato/AdvancedName.tsx',
  'components/cockpit/potato/AdvancedSection.tsx',
  'components/cockpit/potato/AdvancedSites.tsx',
  'components/cockpit/potato/AdvancedTools.tsx',
  'components/cockpit/potato/InstructionHistory.tsx',
  'components/cockpit/potato/SettingChangeNote.tsx',
  'components/cockpit/potato/SkillsTab.tsx',
  'components/cockpit/potato/ReadAloudSection.tsx',
  'components/cockpit/potato/ConnectAgent.tsx',
  'components/cockpit/potato/MemoryList.tsx',
  'components/cockpit/potato/BotContextMenu.tsx',
  'components/cockpit/potato/BotExportButtons.tsx',
  'lib/potato-botsettings.ts',
  'lib/potato-agents.ts',
  'lib/potato-agent-choice.ts',
  'lib/potato-skills.ts',
  'lib/potato-memory.ts',
  'lib/potato-mcp.ts',
  'lib/potato-portable.ts',
  'lib/potato-trash.ts',
];
/** Left in English on purpose: nothing for t() sentences; the example site list is not a sentence. */
const EXCEPTIONS: string[] = [];
const COPY_EXCEPTIONS = ['SITES_COPY.placeholder'];

const unescape = (s: string) => s.replace(/\\(['"`\\])/g, '$1');

describe('Advanced tab dictionary', () => {
  it('has an entry for every t() sentence in its files', () => {
    const missing: string[] = [];
    for (const file of FILES) {
      const source = readFileSync(resolve(SRC, file), 'utf8');
      for (const m of source.matchAll(/\bt\(\s*(['"`])((?:\\.|(?!\1)[^\\])*)\1/g)) {
        const key = unescape(m[2]);
        if (EXCEPTIONS.includes(key)) continue;
        if (!(key in ZH_TW_POTATO_ADVANCED) && !(key in ZH_TW)) missing.push(`${file}: ${key}`);
      }
    }
    expect(missing).toEqual([]);
  });

  it('translates every word of the COPY objects, nested and function ones too', () => {
    const copies: Record<string, Record<string, unknown>> = {
      ADVANCED_COPY, SITES_COPY, AGENTS_COPY, SKILLS_COPY, MEMORY_COPY, ALWAYS_ALLOW_COPY, ASK_LEVEL_COPY, READ_ALOUD_COPY, CHANGE_COPY,
    };
    const english: Record<string, string> = {};
    const read = (into: Record<string, string>) => {
      for (const [name, copy] of Object.entries(copies)) {
        for (const key of Object.keys(copy)) {
          const v = copy[key];
          if (typeof v === 'string') into[`${name}.${key}`] = v;
          else if (typeof v === 'function') into[`${name}.${key}()`] = (v as (x: never) => string)(typeof key === 'string' && key.includes('too') ? ('x' as never) : (3 as never));
        }
      }
    };
    read(english);
    setLocalePref('zh-TW');
    const chinese: Record<string, string> = {};
    read(chinese);
    const same = Object.keys(english).filter((k) => english[k] === chinese[k] && !COPY_EXCEPTIONS.includes(k));
    expect(same).toEqual([]);
    for (const level of ASK_LEVELS) {
      expect(t(level.label)).not.toBe(level.label);
      expect(t(level.line)).not.toBe(level.line);
    }
    for (const row of toolRows(true)) expect(row.label === '電腦' || /[一-鿿]/.test(row.label)).toBe(true);
  });
});

describe('Advanced tab in zh-TW', () => {
  it('stays English by default', () => {
    expect(ADVANCED_COPY.exportChat).toBe('Export chat');
    expect(ADVANCED_COPY.removeTitle('Nimbus')).toBe('Delete Nimbus?');
    expect(brainChoices('deepseek')[0].label).toBe('Use the default (DeepSeek)');
  });

  it('shows the copy, the slots and the dates in Chinese', () => {
    setLocalePref('zh-TW');
    expect(ADVANCED_COPY.exportChat).toBe('匯出聊天');
    expect(ADVANCED_COPY.removeTitle('Nimbus')).toBe('要刪除 Nimbus 嗎？');
    expect(ADVANCED_COPY.typeToConfirm('Nimbus')).toBe('輸入 Nimbus 以確認');
    expect(brainChoices('agents')[0].label).toBe('使用預設（這台電腦上的代理程式）');
    expect(/[一-鿿]/.test(versionWhen(1_700_000_000_000))).toBe(true);
    expect(SKILLS_COPY.saved('Weekly')).toBe('已儲存「Weekly」。');
  });

  it('renders the tools, the ask levels and the always-allowed rows in Chinese', () => {
    setLocalePref('zh-TW');
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    act(() =>
      root.render(
        createElement(Fragment, null,
          createElement(AdvancedTools, { tools: { helpers: true, computer: false, web: true }, sandboxOn: true, onChange: () => {} }),
          createElement(AdvancedAskLevel, { value: 'full', onChange: () => {} }),
          createElement(AdvancedAlwaysAllow, { botName: 'Nimbus', rules: [{ class: 'git push', description: '推送到遠端', at: 1 }], onRemove: () => {} }),
        ),
      ),
    );
    const text = host.textContent ?? '';
    expect(text).toContain('工具');
    expect(text).toContain('先問再做');
    expect(text).toContain('一律允許');
    expect(text).toContain('Nimbus 可以不經詢問，直接執行會推送到遠端的指令。');
    expect(text).toContain('開');
    expect(text).toContain('關');
    act(() => root.unmount());
    host.remove();
  });

  it('says a bot is gone from Recently deleted in Chinese', async () => {
    setLocalePref('zh-TW');
    await expect(restoreLastBot(fakeTrashTransport([]), 'b1')).rejects.toThrow('這個機器人已經不在「最近刪除」裡了。');
  });
});
