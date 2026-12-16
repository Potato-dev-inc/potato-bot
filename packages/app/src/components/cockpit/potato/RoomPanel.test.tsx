// @vitest-environment jsdom
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { describe, expect, it } from 'vitest';
import { ROOM_COPY, type RoomView } from '../../../lib/potato-rooms';
import { RoomPanel } from './RoomPanel';

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
(globalThis as { ResizeObserver?: unknown }).ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

const room = (patch: Partial<RoomView>): RoomView => ({ id: 'r', name: 'Plans', bots: [], mode: 'listen', ...patch }) as RoomView;

async function show(r: RoomView) {
  const host = document.createElement('div');
  document.body.appendChild(host);
  await act(async () => createRoot(host).render(<RoomPanel room={r} avatars={new Map()} onClose={() => undefined} onOpenBot={() => undefined} />));
  return host;
}

describe('RoomPanel empty states', () => {
  it('says there are no instructions yet and says "1 helper"', async () => {
    const host = await show(room({ bots: [{ id: 'a', name: 'Mochi' }] as never }));
    expect(host.textContent).toContain(ROOM_COPY.noInstructions);
    expect(host.textContent).toContain('1 helper.');
    expect(host.textContent).not.toContain('1 helpers');
  });
  it('shows instructions and folder with labels', async () => {
    const host = await show(room({ instructions: 'Be kind', folderPath: 'D:/x' }));
    expect(host.textContent).toContain('Be kind');
    expect(host.textContent).not.toContain(ROOM_COPY.noInstructions);
    expect(host.textContent).toContain(ROOM_COPY.folder);
  });
});
