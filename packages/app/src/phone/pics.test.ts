// @vitest-environment jsdom
import { describe, it, expect, beforeEach, afterEach } from 'vitest';
import { FakeServer, bot, chat, mountList, openChat, waitFor, TOKEN, LAN } from './harness';
// @ts-ignore plain JS module
import { setLang } from '../../phone/i18n.js';

const NOW = 1_700_000_000_000;
const SENT = 'What is this?\n\n[Attached image: look.png (3 KB), saved at attachments/111-1-look.png on the PC (your computer is off)]';
const q = (m: any, sel: string) => m.root.querySelector(sel) as HTMLElement;
const qa = (m: any, sel: string) => Array.from(m.root.querySelectorAll(sel)) as HTMLElement[];

function server(messages: any[], over: any = {}) {
  const s = new FakeServer([LAN]);
  s.bots = [bot({ id: 'b1', name: 'Scout' })];
  s.chats.b1 = chat({ bot: s.bots[0], messages, ...over });
  return s;
}
const you = (id: string, text: string, over: any = {}) => ({ id, at: NOW - 5000, from: { kind: 'you' }, kind: 'text', text, ...over });
const them = (id: string, text: string, over: any = {}) => ({ id, at: NOW - 4000, from: { kind: 'bot', name: 'Scout' }, kind: 'text', text, ...over });

let made = 0;
beforeEach(() => {
  made = 0;
  (URL as any).createObjectURL = () => 'blob:pic-' + ++made;
  (URL as any).revokeObjectURL = () => {};
});
afterEach(() => { setLang('en'); });

describe('phone chat shows pictures', () => {
  it('a sent photo is a thumbnail fetched with the sign-in header (no token in the URL) and its line is dropped', async () => {
    const s = server([you('m1', SENT)]);
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '.pic.loaded'));
    expect(q(m, '.msg.mine .txt').textContent).toBe('What is this?');
    expect(m.root.textContent).not.toContain('[Attached image');
    expect(q(m, '.pic img').getAttribute('src')).toBe('blob:pic-1');
    const call = s.calls.find((c) => c.path.includes('/attachment/'))!;
    expect(call.path).toBe('/api/bots/b1/attachment/111-1-look.png');
    expect(call.headers.authorization).toBe('Bearer ' + TOKEN);
    expect(call.path).not.toContain(TOKEN);
    expect(q(m, '.pics').className).toContain('one');
  });
  it('a name with a space is encoded in the URL; a bot picture uses the artifact route; a pdf stays a file line', async () => {
    const sent = 'hi\n\n[Attached image: my photo.png (1 KB), saved on your computer at /home/pm/attachments/9-1-my photo.png]';
    const s = server([
      you('m1', sent),
      them('m2', 'Here', { file: { id: 'a-123456789abc', name: 'chart.png', kind: 'image', size: 10 } }),
      them('m3', 'And', { file: { id: 'a-aaaaaaaaaaaa', name: 'report.pdf', kind: 'pdf', size: 10 } })
    ]);
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => qa(m, '.pic.loaded').length === 2);
    expect(s.calls.map((c) => c.path).filter((p) => /attachment|artifact/.test(p))).toEqual([
      '/api/bots/b1/attachment/9-1-my%20photo.png', '/api/bots/b1/artifact/a-123456789abc'
    ]);
    expect(qa(m, '.filecard .fc-name').map((e) => e.textContent)).toEqual(['report.pdf']);
  });
  it('a picture that is gone falls back to its file name', async () => {
    const s = server([you('m1', SENT)]);
    s.missingPics = ['111-1-look.png'];
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '.attach'));
    expect(q(m, '.attach').textContent).toBe('File: look.png');
    expect(q(m, '.pic')).toBeNull();
  });
  it('tapping a thumbnail opens it full size with Save and Close; the Android Back button closes it first', async () => {
    const m = await mountList({ server: server([you('m1', SENT)]) });
    await openChat(m);
    await waitFor(() => !!q(m, '.pic.loaded'));
    q(m, '.pic').click();
    const lb = document.querySelector('.lightbox') as HTMLElement;
    expect(lb.getAttribute('role')).toBe('dialog');
    expect(lb.querySelector('img')!.getAttribute('src')).toBe('blob:pic-1');
    const save = lb.querySelector('.lb-save') as HTMLAnchorElement;
    expect([save.textContent, save.getAttribute('href'), save.getAttribute('download')]).toEqual(['Save', 'blob:pic-1', 'look.png']);
    expect((window as any).potatoBack()).toBe(true);
    expect(document.querySelector('.lightbox')).toBeNull();
    expect(q(m, '[data-act=back]')).toBeTruthy(); // still in the chat
    q(m, '.pic').click();
    (document.querySelector('.lb-x') as HTMLElement).click();
    expect(document.querySelector('.lightbox')).toBeNull();
  });
  it('a photo being sent shows at once from this phone', async () => {
    const s = server([]);
    const m = await mountList({ server: s });
    await openChat(m);
    const input = q(m, '.composer input[type=file]') as HTMLInputElement;
    const file = new File([new Uint8Array([1, 2, 3])], 'cat.png', { type: 'image/png' });
    Object.defineProperty(input, 'files', { value: [file], configurable: true });
    input.dispatchEvent(new Event('change'));
    (q(m, '.composer button[type=submit]') as HTMLButtonElement).click();
    await waitFor(() => !!q(m, '.msg.mine .pic.loaded'));
    expect(q(m, '.msg.mine .pic img').getAttribute('src')).toMatch(/^blob:pic-/);
  });
  it('the chat gives its picture URLs back when it is left', async () => {
    const m = await mountList({ server: server([you('m1', SENT)]) });
    await openChat(m);
    await waitFor(() => !!q(m, '.pic.loaded'));
    const revoked: string[] = [];
    (URL as any).revokeObjectURL = (u: string) => revoked.push(u);
    (q(m, '[data-act=back]') as HTMLElement).click();
    await waitFor(() => !!q(m, '[data-bot="b1"]'));
    expect(revoked).toEqual(['blob:pic-1']);
  });
});

describe('phone chat: Edit, the jump button, a link still being written', () => {
  it('Edit is on your last plain message only while the bot is idle; it fills an empty box and will not overwrite words', async () => {
    const m = await mountList({ server: server([you('m1', 'first'), them('m2', 'ok'), you('m3', 'Please check the invoices'), them('m4', 'Sure')]) });
    await openChat(m);
    await waitFor(() => !!q(m, '[data-act=edit]'));
    expect(qa(m, '[data-act=edit]').length).toBe(1);
    expect(q(m, '[data-act=edit]').closest('.msg')!.getAttribute('data-id')).toBe('m3');
    q(m, '[data-act=edit]').click();
    const ta = q(m, '.composer textarea') as HTMLTextAreaElement;
    expect(ta.value).toBe('Please check the invoices');
    q(m, '[data-act=edit]').click();
    expect(ta.value).toBe('Please check the invoices');
    expect(q(m, '.toast').textContent).toBe('Clear the message box first, then press Edit.');
  });
  it('a kept row loses and gets back Edit when the bot starts and stops writing (row cache keyed by edit state)', async () => {
    const msgs = [you('m1', 'first'), them('m2', 'ok')];
    const s = server(msgs);
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '[data-act=edit]'));
    s.chats.b1 = chat({ bot: s.bots[0], messages: msgs, typing: true });
    s.bump();
    await waitFor(() => !q(m, '[data-act=edit]'));
    s.chats.b1 = chat({ bot: s.bots[0], messages: [...msgs, you('m3', 'second')] });
    s.bump();
    await waitFor(() => !!q(m, '[data-act=edit]'));
    expect(qa(m, '[data-act=edit]').map((e) => e.closest('.msg')!.getAttribute('data-id'))).toEqual(['m3']);
  });
  it('no Edit while the bot writes, for a message with a photo or a file, or without the type ability', async () => {
    const busy = await mountList({ server: server([you('m1', 'hello')], { typing: true }) });
    await openChat(busy);
    await waitFor(() => !!q(busy, '.msg.mine'));
    expect(q(busy, '[data-act=edit]')).toBeNull();
    const photo = await mountList({ server: server([you('m1', SENT)]) });
    await openChat(photo);
    await waitFor(() => !!q(photo, '.msg.mine'));
    expect(q(photo, '[data-act=edit]')).toBeNull();
    const s = server([you('m1', 'hello')]);
    s.me.caps = ['watch'];
    const watch = await mountList({ server: s });
    await openChat(watch);
    await waitFor(() => !!q(watch, '.msg.mine'));
    expect(q(watch, '[data-act=edit]')).toBeNull();
  });
  it('Edit reads in Traditional Chinese', async () => {
    const m = await mountList({ server: server([you('m1', 'hello')]), lang: 'zh-TW' });
    await openChat(m);
    await waitFor(() => !!q(m, '[data-act=edit]'));
    expect([q(m, '[data-act=edit]').textContent, q(m, '[data-act=edit]').getAttribute('aria-label')]).toEqual(['編輯', '編輯這則訊息並重新送出']);
  });
  it('the jump button is a round arrow, and a pill with words when a card waits', async () => {
    const m = await mountList({ server: server([you('m1', 'hello')]) });
    await openChat(m);
    const pill = q(m, '.needs-pill') as HTMLButtonElement;
    const sc = q(m, '.chat-scroll');
    Object.defineProperty(sc, 'scrollHeight', { value: 2000, configurable: true });
    Object.defineProperty(sc, 'clientHeight', { value: 600, configurable: true });
    sc.scrollTop = 100;
    sc.dispatchEvent(new Event('scroll'));
    expect(pill.getAttribute('data-kind')).toBe('jump');
  });
  it('a link still being written is held back, so no raw brackets show in the live reply', async () => {
    const m = await mountList({ server: server([you('m1', 'hi')], { typing: true, partial: 'See [the docs](https://exa' }) });
    await openChat(m);
    await waitFor(() => !!q(m, '.chat-scroll > .msg.theirs .txt:not(:empty)'));
    expect(q(m, '.chat-scroll > .msg.theirs .txt').textContent!.trim()).toBe('See');
  });
});

describe('phone room shows bot lines as markdown', () => {
  it('renders markdown for a bot, never for a person, and keeps unsafe links as text', async () => {
    const s = server([]);
    s.me.groups = true;
    s.rooms = [{ id: 'r1', name: 'Team', bots: ['Scout'], lastMs: NOW, unread: 0, typing: [] }];
    s.roomData.r1 = {
      room: { id: 'r1', name: 'Team', bots: ['Scout'] },
      lines: [
        { id: 'l1', from: { kind: 'person', name: 'Ren' }, text: 'Make **a** list', at: NOW - 60000 },
        { id: 'l2', from: { kind: 'bot', id: 'b1', name: 'Scout' }, text: '1. **Book** it\n2. [site](https://a.test/x) [bad](javascript:alert(1))\n\n```sh\necho hi\n```\n\n<img src=x onerror=alert(1)>', at: NOW - 30000 },
        { id: 'l3', from: { kind: 'bot', id: 'b1', name: 'Scout' }, text: 'pic', at: NOW - 20000, file: { id: 'a-123456789abc', name: 'c.png', kind: 'image', size: 5 } }
      ],
      work: [], typing: []
    };
    const m = await mountList({ server: s });
    q(m, '[data-room="r1"]').click();
    await waitFor(() => !!q(m, '.msg[data-from=bot] .md'));
    expect(q(m, '.msg[data-from=person] .txt').textContent).toBe('Make **a** list');
    expect(q(m, '.msg[data-from=person] strong')).toBeNull();
    const bubble = qa(m, '.msg[data-from=bot]')[0];
    expect(bubble.querySelector('strong')!.textContent).toBe('Book');
    expect(Array.from(bubble.querySelectorAll('a')).map((a) => a.getAttribute('href'))).toEqual(['https://a.test/x']);
    expect(bubble.querySelector('pre')!.textContent).toBe('echo hi');
    expect(bubble.querySelector('img')).toBeNull();
    expect(bubble.textContent).toContain('[bad](javascript:alert(1))');
    await waitFor(() => !!q(m, '.pic.loaded'));
    expect(s.calls.some((c) => c.path === '/api/bots/b1/artifact/a-123456789abc')).toBe(true);
  });
});

describe('phone pictures with names in Chinese', () => {
  it('a Chinese file name is sent percent-encoded and shown as a thumbnail', async () => {
    const s = server([you('m1', 'x\n\n[Attached image: 螢幕截圖.png (1 KB), saved at attachments/3-1-螢幕截圖.png on the PC (your computer is off)]')]);
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, '.pic.loaded'));
    expect(s.calls.some((c) => c.path === '/api/bots/b1/attachment/3-1-%E8%9E%A2%E5%B9%95%E6%88%AA%E5%9C%96.png')).toBe(true);
  });
  it('a picture on screen is closed when the reader leaves the chat', async () => {
    const m = await mountList({ server: server([you('m1', SENT)]) });
    await openChat(m);
    await waitFor(() => !!q(m, '.pic.loaded'));
    q(m, '.pic').click();
    expect(document.querySelector('.lightbox')).not.toBeNull();
    (q(m, '[data-act=back]') as HTMLElement).click();
    await waitFor(() => !!q(m, '[data-bot="b1"]'));
    expect(document.querySelector('.lightbox')).toBeNull();
  });
});

// @ts-ignore plain JS module
import { renderMarkdown, holdBack } from '../../phone/md.js';

describe('holdBack: a live reply never shows raw marks and stays linear', () => {
  const FULL = 'Here is the plan:\n\n## Steps\n\n1. Gather the **invoices** from `march.pdf`\n2. See [the docs](https://example.com/docs) now\n\nA **bold** end and [x] done ok';
  it('no prefix of a reply shows ** or an open link', () => {
    for (let i = 0; i <= FULL.length; i++) {
      const el = renderMarkdown(holdBack(FULL.slice(0, i)), document) as HTMLElement;
      expect(el.textContent, FULL.slice(0, i)).not.toMatch(/\*\*|\]\(|\[the docs\]/);
    }
    expect(holdBack(FULL)).toBe(FULL);
  });
  it('hostile input is handled in linear time', () => {
    const t0 = Date.now();
    for (const bad of ['['.repeat(100000), '[a]('.repeat(30000), '**'.repeat(50000), '*'.repeat(100000), '[' + 'a'.repeat(100000)]) holdBack(bad);
    expect(Date.now() - t0).toBeLessThan(1000);
  });
});

describe('phone chat file cards', () => {
  const video = { id: 'a-111111111111', name: 'farex_back_v11_share.mp4', kind: 'other', size: 3_400_000 };
  const textOf = (m: any) => q(m, '.filecard').textContent;
  beforeEach(() => { (URL as any).createObjectURL = () => 'blob:f'; });
  it('a small video is a player at once (no Play tap, no autoplay) and Download saves the blob', async () => {
    const s = server([them('m1', 'Sent a file: farex_back_v11_share.mp4', { file: video })]);
    const m = await mountList({ server: s });
    await openChat(m);
    expect(textOf(m)).toContain('farex_back_v11_share.mp4');
    expect(textOf(m)).toContain('MP4 · 3.2 MB');
    expect(qa(m, '.fc-btn').map((b) => b.textContent)).toEqual(['Download']);
    await waitFor(() => !!q(m, 'video.fc-media')?.getAttribute('src'));
    const v = q(m, 'video.fc-media') as HTMLVideoElement;
    expect(v.getAttribute('src')).toBe('blob:f');
    expect(v.controls && v.hasAttribute('playsinline') && !v.autoplay && v.getAttribute('preload') === 'metadata').toBe(true);
    expect(q(m, '[data-act=file-play]')).toBeNull();
    let saved: any = null;
    const click = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function () { saved = [this.getAttribute('download'), this.getAttribute('href')]; };
    q(m, '[data-act=file-save]').click();
    await waitFor(() => !!saved);
    HTMLAnchorElement.prototype.click = click;
    expect(saved).toEqual(['farex_back_v11_share.mp4', 'blob:f']);
    const call = s.calls.filter((c) => c.path.includes('/file/')).pop()!;
    expect(call.path).toBe('/api/bots/b1/file/a-111111111111?dl=1');
    expect(call.headers.authorization).toBe('Bearer ' + TOKEN);
  });
  it('a sound is an inline audio player; a video over 8 MB is a dark play box that loads on tap', async () => {
    const s = server([
      them('m1', 'Sent a file: a.mp3', { file: { id: 'a-555555555555', name: 'a.mp3', kind: 'other', size: 1000 } }),
      them('m2', 'Sent a file: big.mp4', { file: { ...video, id: 'a-333333333333', name: 'big.mp4', size: 9_000_000 } })
    ]);
    const m = await mountList({ server: s });
    await openChat(m);
    await waitFor(() => !!q(m, 'audio.fc-media')?.getAttribute('src'));
    expect(s.calls.filter((c) => c.path.includes('/file/a-333333333333')).length).toBe(0);
    const ph = q(m, 'button.fc-media-ph');
    expect(ph).not.toBeNull();
    ph.click();
    await waitFor(() => !!q(m, 'video.fc-media')?.getAttribute('src'));
    expect(q(m, 'button.fc-media-ph')).toBeNull();
  });
  it('a pdf has Open and Download; a big video has no Play button in the row', async () => {
    const s = server([
      them('m1', 'Sent a file: a.pdf', { file: { id: 'a-222222222222', name: 'a.pdf', kind: 'pdf', size: 10 } }),
      them('m2', 'Sent a file: big.mp4', { file: { ...video, id: 'a-333333333333', name: 'big.mp4', size: 9_000_000 } })
    ]);
    const m = await mountList({ server: s });
    await openChat(m);
    expect(qa(m, '.filecard').map((c) => Array.from(c.querySelectorAll('.fc-btn')).map((b) => b.textContent))).toEqual([['Open', 'Download'], ['Download']]);
  });
  it('a file row shows no "Sent a file" line above its card, and the list preview is plain text', async () => {
    const s = server([them('m1', 'Sent a file: clip.mp4', { file: video })]);
    s.bots[0] = { ...s.bots[0], lastLine: 'Here is a **list**:\n\n- one\n- `two`' };
    const m = await mountList({ server: s });
    expect(q(m, '.row-last').textContent).toBe('Here is a list: one two');
    await openChat(m);
    expect(q(m, '.filecard')).not.toBeNull();
    expect(m.root.querySelector('.msgs .txt')).toBeNull();
  });
  it('a file the PC no longer has says so, with no button (new format and old format the PC could not match)', async () => {
    const s = server([
      them('m1', 'Sent a file: lost.zip', { file: { name: 'lost.zip', gone: true } }),
      them('m2', 'Sent a file: x.bin', { file: { id: 'a-444444444444', name: 'x.bin', kind: 'other', size: 5 } })
    ]);
    const m = await mountList({ server: s });
    await openChat(m);
    const gone = q(m, '.filecard.gone');
    expect(gone.textContent).toContain('This file is no longer on your PC');
    expect(gone.querySelector('button')).toBeNull();
    // an old row the PC matched by name arrives with an id and works like a new one
    expect(qa(m, '.filecard:not(.gone) .fc-btn').map((b) => b.textContent)).toEqual(['Download']);
  });
  it('inside the Android app Download hands the bytes to the app, Open is not offered, and an old app says to update', async () => {
    const got: any[] = [];
    (window as any).PotatoAndroid = { saveFile: (n: string, t: string, d: string) => { got.push([n, t, atob(d)]); return true; } };
    try {
      const s = server([them('m1', 'Sent a file: a.pdf', { file: { id: 'a-222222222222', name: 'a.pdf', kind: 'pdf', size: 10 } })]);
      const m = await mountList({ server: s });
      await openChat(m);
      expect(qa(m, '.fc-btn').map((b) => b.textContent)).toEqual(['Download']);
      q(m, '[data-act=file-save]').click();
      await waitFor(() => got.length > 0);
      expect(got).toEqual([['a.pdf', 'video/mp4', 'x']]);
      (window as any).PotatoAndroid = {};
      q(m, '[data-act=file-save]').click();
      await waitFor(() => /Update the Potato app/.test(document.body.textContent || ''));
    } finally { delete (window as any).PotatoAndroid; }
  });
  it('a download the PC refuses shows a message and keeps the button', async () => {
    const s = server([them('m1', 'Sent a file: x.bin', { file: { id: 'a-555555555555', name: 'x.bin', kind: 'other', size: 5 } })]);
    s.missingPics = ['a-555555555555'];
    const m = await mountList({ server: s });
    await openChat(m);
    q(m, '[data-act=file-save]').click();
    await waitFor(() => /Could not get the file/.test(document.body.textContent || ''));
    expect((q(m, '[data-act=file-save]') as HTMLButtonElement).disabled).toBe(false);
  });
  it('the wake-up note of a finished wait shows only its title', async () => {
    const wake = { id: 'n1', at: NOW - 3000, from: { kind: 'note', name: 'routine' }, kind: 'text', text: 'Routine: Wait finished\n\nA wait you set has finished: the check passed. Read the record below, then tell the owner.' };
    const m = await mountList({ server: server([wake]) });
    await openChat(m);
    expect(q(m, '.msg.note .txt').textContent).toBe('Routine: Wait finished');
    expect(m.root.textContent).not.toContain('Read the record');
  });
});
