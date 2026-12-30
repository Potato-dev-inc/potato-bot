// The composer's model menu: the same rows and the same calls as the Advanced tab's Model row.
import { describe, expect, it } from 'vitest';
import { agentModelItems, currentModelId, currentModelLabel, fakeBotSettingsTransport, modelMenuItems, pickModel } from './potato-botsettings';
import { GO_MODELS } from './potato-go-models';

const claude = { id: 'claude', label: 'Claude', setupDone: true };
const data = { agent: 'claude', models: [{ value: 'opus', name: 'Opus', size: 'large' as const }, { value: 'sonnet', name: 'Sonnet', size: 'medium' as const }], current: 'sonnet', saved: null };

describe('modelMenuItems', () => {
  it('lists the default, DeepSeek, the provider (off until set), the TUI agent, the agents and every Go model', async () => {
    const t = fakeBotSettingsTransport({ options: { acpAgents: [claude, { id: 'codex', label: 'Codex', setupDone: false }] } });
    const items = modelMenuItems(await t.options('b'), 'deepseek');
    const ids = items.map((i) => i.id);
    // the terminal row is last in its own group, not among the brains
    expect(ids.slice(0, 3)).toEqual(['default', 'deepseek', 'custom']);
    expect(ids).toContain('agents');
    expect(ids).toContain('agent:claude');
    expect(GO_MODELS.every((m) => ids.includes(`go:${m.id}`))).toBe(true);
    expect(items.find((i) => i.id === 'custom')).toMatchObject({ disabled: true, hint: 'Set it up in Advanced' });
    expect(items.find((i) => i.id === 'agent:codex')).toMatchObject({ disabled: true });
    expect(items.find((i) => i.id === 'agent:claude')?.disabled).toBe(false);
  });
});

describe('pickModel', () => {
  it('makes the Model row calls: default, a Go model (brain first), an agent', async () => {
    const t = fakeBotSettingsTransport({ options: { acpAgents: [claude] } });
    await pickModel(t, 'b', 'go:glm-5.3');
    await pickModel(t, 'b', 'agent:claude');
    await pickModel(t, 'b', 'default');
    const calls = t.calls.filter((c) => c.method !== 'options').map((c) => [c.method, ...c.args]);
    expect(calls).toEqual([['setBrain', 'b', 'go'], ['setGoModel', 'b', 'glm-5.3'], ['setAcpBrain', 'b', 'claude'], ['setBrain', 'b', null]]);
  });
  it('stops after the first failure; the Go brain is always set and the exact model saved, even the default one', async () => {
    const bad = fakeBotSettingsTransport({ fail: { setBrain: 'no' } });
    await expect(pickModel(bad, 'b', 'go:glm-5.3')).rejects.toThrow('no');
    expect(bad.calls.some((c) => c.method === 'setGoModel')).toBe(false);
    const t = fakeBotSettingsTransport({ options: { brain: 'go' } });
    await pickModel(t, 'b', 'go:deepseek-v4.1-flash');
    expect(t.calls.slice(-2).map((c) => [c.method, ...c.args])).toEqual([['setBrain', 'b', 'go'], ['setGoModel', 'b', 'deepseek-v4.1-flash']]);
  });
});

describe('the current row and the agent models', () => {
  it('names the Go model or the agent, and shows the agent models only for a set up agent brain', async () => {
    const go = fakeBotSettingsTransport({ options: { brain: 'go', goModel: 'glm-5.3' } });
    expect(currentModelId(await go.options('b'), 'deepseek')).toBe('go:glm-5.3');
    expect(currentModelLabel(await go.options('b'), 'deepseek')).toBe('GLM-5.3');
    const acp = fakeBotSettingsTransport({ options: { brain: 'acp', acpBrain: 'claude', acpAgents: [claude] } });
    const opts = await acp.options('b');
    expect(currentModelLabel(opts, 'deepseek')).toBe('Claude');
    expect(agentModelItems(opts, data)?.items.map((i) => i.label)).toEqual(['Opus', 'Sonnet']);
    expect(agentModelItems(await go.options('b'), data)).toBeNull();
    // a bot that only follows a default agent brain gets no agent models (a pick would not restart it)
    const followed = fakeBotSettingsTransport({ options: { brain: null, acpBrain: 'claude', acpAgents: [claude] } });
    expect(agentModelItems(await followed.options('b'), data)).toBeNull();
  });
});
