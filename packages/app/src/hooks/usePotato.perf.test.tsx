// @vitest-environment jsdom
// Run 35 (speed): a streaming reply only moves the bots' `partial` text, so the thread is not read again for it, and a
// bot or message that did not change keeps its object (so rows and memos downstream can be skipped).
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { bot, msg } from '../components/cockpit/potato/test-helpers';
import { fakePotatoTransport } from '../lib/potato';
import { usePotatoState, usePotatoThread } from './usePotato';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

type Out = { state?: ReturnType<typeof usePotatoState>; thread?: ReturnType<typeof usePotatoThread> };
function Probe({ transport, out }: { transport: ReturnType<typeof fakePotatoTransport>; out: Out }) {
  const state = usePotatoState(transport);
  out.state = state;
  out.thread = usePotatoThread(transport, 'fish', state.version, 0);
  return null;
}
const reads = (t: ReturnType<typeof fakePotatoTransport>) => t.calls.filter((c) => c.method === 'messages').length;
async function mount(transport: ReturnType<typeof fakePotatoTransport>) {
  // The app answers with all-new objects on every read (the fake shares its settings object): do the same.
  const read = transport.state;
  transport.state = async () => structuredClone(await read());
  const out: Out = {};
  await act(async () => root.render(<Probe transport={transport} out={out} />));
  await act(async () => {});
  return out;
}

describe('a streaming reply', () => {
  it('moves the state but does not read the thread again for each new piece of text', async () => {
    const transport = fakePotatoTransport({ bots: [bot(), bot({ id: 'other', name: 'Other' })], messages: { fish: [msg({ text: 'hi' })] } });
    const out = await mount(transport);
    await act(async () => transport.patchBot('fish', { typing: true }));
    await act(async () => {});
    await act(async () => transport.patchBot('fish', { partial: 'Hel' }));
    await act(async () => {});
    const version = out.state!.version;
    const before = reads(transport);

    await act(async () => transport.patchBot('fish', { partial: 'Hello th' }));
    await act(async () => {});
    await act(async () => transport.patchBot('fish', { partial: 'Hello there, and more' }));
    await act(async () => {});
    expect(out.state!.state!.bots[0].partial).toBe('Hello there, and more');
    expect(out.state!.version).toBe(version);
    expect(reads(transport)).toBe(before);

    // The reply is saved and the typing stops: that is a real change, the thread is read.
    await act(async () => transport.patchBot('fish', { typing: false, partial: null, lastLine: 'Hello there, and more' }));
    await act(async () => {});
    expect(out.state!.version).toBeGreaterThan(version);
    expect(reads(transport)).toBeGreaterThan(before);
  });

  it('still reads the thread at once when a card opens or is answered mid-stream', async () => {
    const transport = fakePotatoTransport({ bots: [bot()], messages: { fish: [msg({ text: 'hi' })] } });
    const out = await mount(transport);
    await act(async () => transport.patchBot('fish', { typing: true, partial: 'a' }));
    await act(async () => {});
    let before = reads(transport);
    await act(async () => transport.patchBot('fish', { partial: 'ab', openCards: 1 }));
    await act(async () => {});
    expect(reads(transport)).toBeGreaterThan(before);
    before = reads(transport);
    await act(async () => transport.patchBot('fish', { partial: 'abc', openCards: 0 }));
    await act(async () => {});
    expect(reads(transport)).toBeGreaterThan(before);
  });

  it('still reads the thread when the page asks for a refresh and nothing in the state moved', async () => {
    const transport = fakePotatoTransport({ bots: [bot()], messages: { fish: [msg({ text: 'hi' })] } });
    const out = await mount(transport);
    await act(async () => transport.patchBot('fish', { typing: true, partial: 'a' }));
    await act(async () => {});
    const before = reads(transport);
    await act(async () => transport.patchBot('fish', { partial: 'ab' }));
    await act(async () => {});
    expect(reads(transport)).toBe(before);
    await act(async () => out.state!.refresh());
    await act(async () => {});
    expect(reads(transport)).toBeGreaterThan(before);
  });
});

describe('a read that changed nothing for a bot', () => {
  it('keeps the bot object, so its row can be skipped', async () => {
    const transport = fakePotatoTransport({ bots: [bot(), bot({ id: 'other', name: 'Other' })] });
    const out = await mount(transport);
    const [fish, other] = out.state!.state!.bots;
    const settings = out.state!.state!.settings;
    await act(async () => transport.patchBot('fish', { lastLine: 'new' }));
    await act(async () => {});
    const [fish2, other2] = out.state!.state!.bots;
    expect(out.state!.state!.settings).toBe(settings);
    expect(fish2).not.toBe(fish);
    expect(fish2.lastLine).toBe('new');
    expect(other2).toBe(other);
  });

  it('keeps the message objects and the list when the thread did not change', async () => {
    const transport = fakePotatoTransport({ bots: [bot()], messages: { fish: [msg({ text: 'one' }), msg({ text: 'two' })] } });
    const out = await mount(transport);
    const list = out.thread!.messages;
    await act(async () => transport.patchBot('fish', { lastLine: 'x' }));
    await act(async () => {});
    expect(out.thread!.messages).toBe(list);

    await act(async () => transport.addMessage('fish', msg({ text: 'three' })));
    await act(async () => {});
    expect(out.thread!.messages.map((m) => m.text)).toEqual(['one', 'two', 'three']);
    expect(out.thread!.messages[0]).toBe(list[0]);
    expect(out.thread!.messages[1]).toBe(list[1]);
  });
});
