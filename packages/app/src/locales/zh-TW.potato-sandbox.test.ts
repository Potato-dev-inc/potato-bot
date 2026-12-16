// @vitest-environment jsdom
// Settings > Potato Bot > Sandbox (rows, setup wizard, limits) reads in Traditional Chinese: every sentence the three files can show
// has an entry in the global dictionary, and a row and a wizard step really render in zh-TW.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { resetLocaleForTests, setLocalePref } from '../lib/i18n';
import { FAKE_MENU, fakeSandboxTransport } from '../lib/potato-sandbox';
import { SandboxWizard } from '../components/settings/sandbox/SandboxWizard';
import { makeSandboxRows } from '../components/settings/sandbox/SandboxRows';
import { mountRows, settle } from '../components/settings/test-utils';
import { ZH_TW } from './zh-TW';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
afterEach(() => resetLocaleForTests(['en-US']));

const DIR = resolve(__dirname, '../components/settings/sandbox');
const FILES = ['SandboxRows.tsx', 'SandboxWizard.tsx', 'LimitsRow.tsx'];

/** Quoted words that are not sentences for a person: key names and a type name the scan picks up. */
const EXCEPTIONS = new Set(['Escape', 'Enter', 'Promise']);

/** Every sentence a file can show: t('..') literals, any capitalised string literal, and the words between JSX tags. */
function sentences(source: string): string[] {
  const found = new Set<string>();
  for (const m of source.matchAll(/(?<![\w$])(["'`])((?:\\.|(?!\1)[^\\\n])*)\1/g)) {
    const text = m[2];
    if (/^[A-Z{][^]*[a-z]/.test(text) || /^[A-Z][a-zA-Z ]*$/.test(text)) found.add(text);
  }
  for (const m of source.matchAll(/\bt\((["'`])((?:\\.|(?!\1)[^\\\n])*)\1/g)) found.add(m[2]);
  for (const m of source.matchAll(/>\s*([A-Za-z][^<>{}\n]*?)\s*</g)) found.add(m[1]);
  for (const m of source.matchAll(/^\s+([A-Z][^<>{}=;\n]*[a-z.…?])\s*$/gm)) found.add(m[1]);
  return [...found].filter((s) => !EXCEPTIONS.has(s) && !/^(Promise|LINE)\b/.test(s));
}

describe('the sandbox settings words', () => {
  it('every sentence of the three files is in the zh-TW dictionary, with its {slots} kept', () => {
    const missing: string[] = [];
    const badSlots: string[] = [];
    for (const file of FILES) {
      for (const text of sentences(readFileSync(resolve(DIR, file), 'utf8'))) {
        const zh = ZH_TW[text];
        if (!zh) missing.push(`${file}: ${text}`);
        else if ((text.match(/\{\w+\}/g) ?? []).sort().join() !== (zh.match(/\{\w+\}/g) ?? []).sort().join()) badSlots.push(text);
      }
    }
    expect(missing).toEqual([]);
    expect(badSlots).toEqual([]);
  });

  it('the recipe menu and the install step names are translated', () => {
    const words = FAKE_MENU.flatMap((r) => [r.title, r.description, ...r.options.flatMap((o) => [o.title, o.description, ...o.choices.flatMap((c) => [c.title, c.description])])]);
    // Names of tools stay as they are; every other word of the menu has an entry.
    const names = new Set(['npm', 'pnpm', 'Yarn', 'Bun', 'Python', 'Go', 'Rust', 'Java', '.NET', 'tmux', 'SQLite', 'FFmpeg', 'VLC', 'mpv', 'gThumb', 'Image Viewer', 'OpenJDK 21.', '.NET SDK 8.', 'Cargo and rustc.', 'The Go toolchain.']);
    expect(words.filter((w) => w && !names.has(w) && !ZH_TW[w])).toEqual([]);
    for (const step of ["Checking Windows' Linux feature", 'Checking the name is free', 'Downloading Ubuntu', 'Copying the sandbox files', 'Installing the desktop and tools', 'Restarting the sandbox', 'Checking it starts safely', 'Finishing up', 'Saving a reset point', 'Downloading the sandbox image', 'Importing the sandbox image']) {
      expect(ZH_TW[step], step).toBeTruthy();
    }
    for (const text of ["Turn on Windows' Linux feature?", "The sandbox is a small Linux computer that runs inside Windows. Windows needs its Linux feature (WSL) for that. Windows will ask for an administrator's OK, and you will most likely have to restart the computer afterwards. Nothing else on your computer changes."]) {
      expect(ZH_TW[text], text).toBeTruthy();
    }
  });

  it('the Sandbox row reads in Chinese while the language is zh-TW, and in English otherwise', async () => {
    const row = makeSandboxRows(fakeSandboxTransport({ status: { linuxFeature: true } })).find((r) => r.id === 'potato-sandbox')!;
    setLocalePref('zh-TW');
    const zh = await mountRows([row]);
    await settle(6);
    expect(zh.host.textContent).toContain('沙盒');
    expect(zh.host.textContent).toContain('設定…');
    expect(zh.host.textContent).not.toContain('Set up…');
    await zh.unmount();
    resetLocaleForTests(['en-US']);
    const en = await mountRows([row]);
    await settle(6);
    expect(en.host.textContent).toContain('Set up…');
    await en.unmount();
  });

  it('a wizard step reads in Chinese', async () => {
    setLocalePref('zh-TW');
    const host = document.createElement('div');
    document.body.appendChild(host);
    const root = createRoot(host);
    await act(async () => {
      root.render(createElement(SandboxWizard, { transport: fakeSandboxTransport({}), onClose: () => undefined }));
    });
    await settle(6);
    const text = document.body.textContent ?? '';
    expect(text).toContain('哪個作業系統');
    expect(text).toContain('下一步');
    expect(text).not.toContain('Which OS should');
    await act(async () => root.unmount());
    host.remove();
  });
});
