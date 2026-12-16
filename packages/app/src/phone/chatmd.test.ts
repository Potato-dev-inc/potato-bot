// @vitest-environment jsdom
import { describe, it, expect } from 'vitest';
import { FakeServer, bot, chat, mountList, openChat, waitFor, LAN } from './harness';
// @ts-ignore plain JS module
import { renderMarkdown, linksIn } from '../../phone/md.js';
// @ts-ignore plain JS module
import { toolLabel, setLang } from '../../phone/i18n.js';

const NOW = 1_700_000_000_000;
const render = (s: string, o = {}) => renderMarkdown(s, document, o) as HTMLElement;

describe('phone markdown', () => {
  it('renders code with a copy button, lists, tables, bold and safe links', () => {
    const copied: string[] = [];
    const el = render('# Hi\n\n**bold** `x` [a](https://a.test/p) [bad](javascript:alert(1))\n\n- one\n- two\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n```js\nlet a = 1;\n```', { onCopy: (c: string) => copied.push(c) });
    expect(el.querySelector('.md-h')!.textContent).toBe('Hi');
    expect(el.querySelector('strong')!.textContent).toBe('bold');
    expect(el.querySelectorAll('li').length).toBe(2);
    expect(el.querySelectorAll('td').length).toBe(2);
    expect(el.querySelector('pre')!.textContent).toBe('let a = 1;');
    (el.querySelector('.code-copy') as HTMLElement).click();
    expect(copied).toEqual(['let a = 1;']);
    const hrefs = Array.from(el.querySelectorAll('a')).map((a) => a.getAttribute('href'));
    expect(hrefs).toEqual(['https://a.test/p']);
    expect(el.querySelector('a')!.getAttribute('rel')).toContain('noopener');
    expect(el.textContent).toContain('[bad](javascript:alert(1))');
  });
  it('never turns reply text into HTML and keeps an unclosed fence as code', () => {
    const el = render('<img src=x onerror=alert(1)>\n\n```\nstill writing');
    expect(el.querySelector('img')).toBeNull();
    expect(el.querySelector('pre')!.textContent).toBe('still writing');
  });
  it('a link label that names another site still shows the real host', () => {
    const hosts = (s: string) => Array.from(render(s).querySelectorAll('.md-host')).map((e) => e.textContent);
    expect(hosts('[https://paypal.com/evil.com](https://evil.com/x)')).toEqual([' (evil.com)']);
    expect(hosts('[paypal.com](https://www.paypal.com/x) [Docs](https://a.test)')).toEqual([' (a.test)']);
  });
  it('a long hostile line of brackets renders fast', () => {
    const t = performance.now();
    render('['.repeat(100000)); // was quadratic: ~17 s before the label stopped at '['
    render('a|b\n|--' + ' '.repeat(100000) + 'x'); // was quadratic in the table-rule check: ~10 s
    expect(render('A | B\n | :--- | ---: | \n1|2').querySelectorAll('td').length).toBe(2);
    expect(performance.now() - t).toBeLessThan(2000);
  });
  it('links: bare urls drop trailing punctuation; chips list unique links', () => {
    expect(linksIn('see https://a.test/x. and [b](https://b.test/y) https://a.test/x')).toEqual(['https://a.test/x', 'https://b.test/y']);
  });
  it('tool names read as plain words in both languages', () => {
    expect(toolLabel('web_search')).toBe('Searched the web');
    expect(toolLabel('something_new')).toBe('Something new'); // no entry: still words, not the raw name
    expect(toolLabel('read_file')).toBe('Read a file');
    setLang('zh');
    expect(toolLabel('web_search')).toBe('搜尋了網路');
    setLang('en');
  });
});

describe('phone chat shows replies as markdown', () => {
  it('renders the bot reply, keeps the raw text for copy, and adds Sources chips for two sites', async () => {
    const s = new FakeServer([LAN]);
    s.bots = [bot({ id: 'b1', name: 'Scout' })];
    const text = 'Found it:\n\n```sh\nnpm i\n```\n\nSee https://a.test/one and https://b.test/two';
    s.chats.b1 = chat({ bot: s.bots[0], messages: [{ id: 'm1', at: NOW - 1000, from: { kind: 'bot', name: 'Scout' }, kind: 'text', text }], work: { endedMs: null, steps: [{ tool: 'web_search', detail: 'npm', status: 'done' }] } });
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!m.root.querySelector('.msg.theirs .md'));
    const txt = m.root.querySelector('.msg.theirs .txt') as HTMLElement;
    expect(txt.dataset.raw).toBe(text);
    expect(m.root.querySelector('.msg.theirs pre')!.textContent).toBe('npm i');
    expect(Array.from(m.root.querySelectorAll('.src')).map((a) => a.textContent)).toEqual(['a.test', 'b.test']);
    expect(m.root.querySelector('.step-tool')!.textContent).toBe('Searched the web');
  });
});
