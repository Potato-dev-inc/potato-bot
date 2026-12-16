// A wake turn (a phone notification) on the Agent and through the channel: the allow list, the stateless rule, the three decisions, watch_propose.
// The model is a script; nothing touches the network.
process.env.FISHD_PROVIDER = "stub";

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Agent, WAKE_TURN_TOOLS } from "../src/core/loop.ts";
import type { ExtraTool, MoodStore } from "../src/core/loop.ts";
import { LIFE_TOOL_NAMES } from "../src/core/life-tools.ts";
import { isSandboxTool } from "../src/core/sandbox-tools.ts";
import { dayTable, dropNotificationText, wakeTools } from "../src/core/wake-tools.ts";
import { CARD_WAIT_TEXT } from "../src/core/question-tools.ts";
import { makeAgentFactory } from "../src/agents.ts";
import type { Config } from "../src/config.ts";
import { PotatoChannel } from "../src/channels/potato.ts";
import { VaultMemory } from "../src/memory/vaultMemory.ts";
import { appendJournal } from "../src/memory/vault.ts";
import { appendNote } from "../src/persona/notes.ts";
import { initialMood } from "../src/persona/mood.ts";
import { emptySelf } from "../src/persona/self.ts";
import type { ChatRequest, ChatResult, Provider, ToolCall, Usage } from "../src/types.ts";
import { startMockBridge } from "./helpers/mock-bridge.ts";

const usage = (): Usage => ({ promptTokens: 1, completionTokens: 1, cacheHitTokens: 0, cacheMissTokens: 1 });
const NOW = () => new Date(2026, 10, 7, 15, 0, 0);

class Scripted implements Provider {
  readonly name = "scripted";
  calls: ChatRequest[] = [];
  private scripts: ChatResult[];
  constructor(scripts: ChatResult[] = []) { this.scripts = scripts; }
  push(...more: ChatResult[]): void { this.scripts.push(...more); }
  async chat(req: ChatRequest): Promise<ChatResult> {
    this.calls.push(structuredClone({ ...req, signal: undefined }));
    return this.scripts.shift() ?? { text: "ok", usage: usage(), model: "scripted" };
  }
}
const says = (text: string): ChatResult => ({ text, usage: usage(), model: "scripted" });
const wants = (...calls: ToolCall[]): ChatResult => ({ text: "", usage: usage(), model: "scripted", toolCalls: calls });
const call = (name: string, args: Record<string, unknown>, id = `c-${name}`): ToolCall => ({ id, name, arguments: JSON.stringify(args) });
const namesOf = (req: ChatRequest | undefined): string[] => (req?.tools ?? []).map((t) => t.name).sort();
const toolText = (req: ChatRequest | undefined, id: string): string => {
  const m = (req?.messages ?? []).find((x) => x.role === "tool" && x.toolCallId === id);
  return m && m.role === "tool" ? m.content : "";
};
const allText = (req: ChatRequest | undefined): string => JSON.stringify(req?.messages ?? []);

const RECORD = "<notification_data>\napp: Tronclass\ntext: SECRET-NOTE-TEXT\n</notification_data>";
const CARD_OK = async () => ({ ok: true as const, result: { card: true } });

interface Rig {
  root: string;
  runs: string[];
  agent: Agent;
  provider: Scripted;
  moodSaves: number;
  selfSaves: number;
  cardCalls: Array<Record<string, unknown>>;
  done(): void;
}

function rig(scripts: ChatResult[] = [], opts: { sessions?: boolean } = {}): Rig {
  const root = mkdtempSync(join(tmpdir(), "potato-wake-"));
  const vault = join(root, "vault");
  const notes = join(root, "notes");
  mkdirSync(vault, { recursive: true });
  mkdirSync(notes, { recursive: true });
  appendJournal(vault, NOW(), "使用者：我最喜歡吃白飯");
  appendNote(notes, "主人的祕密暗號是紅蘿蔔");
  const provider = new Scripted(scripts);
  const runs: string[] = [];
  const cardCalls: Array<Record<string, unknown>> = [];
  const mk = (name: string, gate?: ExtraTool["gate"]): ExtraTool => ({
    ...(gate ? { gate } : {}),
    spec: { name, description: name, parameters: { type: "object", properties: {} } },
    run: () => { runs.push(name); return `ran ${name}`; },
  });
  const wake = wakeTools({ where: "wake", call: async (_n, a) => { cardCalls.push(a); return { ok: true, result: { card: true } }; } });
  const propose = wakeTools({ where: "dm", call: async (_n, a) => { cardCalls.push(a); return { ok: true, result: { card: true } }; } });
  const extras: ExtraTool[] = [
    mk("ask_helper"), mk("hand_off", "room"), mk("sandbox_shell", "sandbox_owner"), mk("sandbox_screenshot", "sandbox"),
    mk("mcp__files__read"), mk("job_start", "owner"), mk("schedule_create", "owner_person"), mk("wait_until", "owner_person"),
    mk("computer_run", "sandbox"), mk("request_login", "owner_person"), mk("message_bot", "owner_person"), mk("ask_user", "owner_person"),
    mk("life_list", "owner_person"), mk("life_open", "owner_person"), mk("life_write", "owner_person"), mk("life_propose", "owner_person"),
    mk("workflow_step", "workflow"), mk("computer_observe", "sandbox"), mk("browser_act", "sandbox"), mk("run_terminal", "sandbox"),
    ...wake, ...propose,
  ];
  const r: Rig = {
    root, runs, provider, cardCalls, moodSaves: 0, selfSaves: 0,
    agent: undefined as unknown as Agent,
    done: () => rmSync(root, { recursive: true, force: true }),
  };
  const moodStore: MoodStore = { load: () => initialMood(NOW()), save: () => { r.moodSaves++; } };
  r.agent = new Agent({
    provider,
    persona: [{ id: "p", volatility: 0, content: "persona" }],
    mood: initialMood(NOW()),
    moodStore,
    selfStore: { load: () => emptySelf(), save: () => { r.selfSaves++; } },
    memory: new VaultMemory(vault),
    notesDir: notes,
    ...(opts.sessions ? { sessionsDir: vault, compactEvery: 1 } : {}),
    hotTurns: 1,
    extraTools: extras,
    now: NOW,
    log: () => {},
  });
  return r;
}

const ALLOW = [...WAKE_TURN_TOOLS].sort();
const NO_LIFE = ALLOW.filter((n) => !n.startsWith("life_") && n !== "wake_order");

test("a wake turn is offered exactly the allow list, whatever the options say", async () => {
  const r = rig();
  try {
    await r.agent.turn("hi", { tools: "full", owner: true, sandbox: true, lend: true, routine: true, watch: true, wake: { life: true, orders: true }, context: RECORD });
    assert.deepEqual(namesOf(r.provider.calls[0]), ALLOW);
    assert.deepEqual(ALLOW, ["life_list", "life_open", "life_write", "memory_diary", "memory_open", "memory_search", "memory_timeline", "wake_card", "wake_dismiss", "wake_order"]);
  } finally { r.done(); }
});

test("with life off, the three life tools are neither listed nor run", async () => {
  const r = rig([wants(call("life_list", {}, "l1"), call("life_open", { id: "lf-12345678" }, "l2"), call("life_write", {}, "l3")), says("ok")]);
  try {
    await r.agent.turn("hi", { tools: "full", wake: { life: false }, context: RECORD });
    assert.deepEqual(namesOf(r.provider.calls[0]), NO_LIFE);
    assert.deepEqual(r.runs, []);
    for (const id of ["l1", "l2", "l3"]) assert.match(toolText(r.provider.calls[1], id), /not open/);
  } finally { r.done(); }
});

test("with life on, a life tool runs even though its gate says owner", async () => {
  const r = rig([wants(call("life_list", {}, "l1")), says("ok")]);
  try {
    await r.agent.turn("hi", { tools: "full", wake: { life: true }, context: RECORD });
    assert.deepEqual(r.runs, ["life_list"]);
  } finally { r.done(); }
});

test("a wake model that calls every forbidden tool gets a refusal and nothing runs", async () => {
  const names = ["computer_run", "request_login", "message_bot", "hand_off", "schedule_create", "wait_until", "watch_propose", "job_start", "run_subagent", "ask_user", "persona_note", "relationship", "self", "share", "sandbox_shell", "life_propose", "ask_helper", "use_tool", "find_tool", "invented_tool"];
  const calls = names.map((n, i) => call(n, n === "use_tool" ? { name: "sandbox_shell", arguments: {} } : {}, `x${i}`));
  const r = rig();
  try {
    // 4 calls a round, 4 rounds a turn: five turns of 4 calls
    for (let t = 0; t < 5; t++) {
      r.provider.push(wants(...calls.slice(t * 4, t * 4 + 4)), says("done"));
      await r.agent.turn("hi", { tools: "full", owner: true, sandbox: true, wake: { life: true }, context: RECORD });
      const last = r.provider.calls.at(-1);
      for (let i = t * 4; i < t * 4 + 4; i++) assert.equal(toolText(last, `x${i}`), "That tool is not open to you on a phone notification.", names[i]);
    }
    assert.deepEqual(r.runs, []);
    assert.equal(r.selfSaves, 0);
    assert.deepEqual(r.cardCalls, []);
  } finally { r.done(); }
});

test("the allow list is checked again where a call runs, even if a tool was offered", async () => {
  const r = rig([wants(call("sandbox_shell", {}, "s2"), call("watch_propose", { app: "a", job: "b" }, "s3")), says("ok")]);
  try {
    const a = r.agent as unknown as { tools: () => Array<{ name: string }> };
    const original = a.tools.bind(r.agent);
    a.tools = () => [...original(), ...["sandbox_shell", "watch_propose"].map((name) => ({ name, description: "x", parameters: { type: "object", properties: {} } }))];
    await r.agent.turn("hi", { tools: "full", wake: { life: true } });
    assert.ok(namesOf(r.provider.calls[0]).includes("sandbox_shell"), "the tool was offered");
    assert.deepEqual(r.runs, []);
    assert.deepEqual(r.cardCalls, []);
    assert.match(toolText(r.provider.calls[1], "s2"), /not open/);
    assert.match(toolText(r.provider.calls[1], "s3"), /not open/);
  } finally { r.done(); }
});

test("a wake turn leaves no trace and a second wake does not see the first", async () => {
  const r = rig([], { sessions: true });
  try {
    const journal = join(r.root, "vault", "journal");
    const before = JSON.stringify(readdirSync(journal, { recursive: true }));
    await r.agent.turn("first words", { tools: "full", wake: { life: true }, context: RECORD, speaker: { id: "u", name: "Ren" }, prior: [{ name: "Ren", text: "PRIORLINE" }] });
    await r.agent.turn("second words", { tools: "full", wake: { life: true }, context: "<notification_data>\nother\n</notification_data>" });
    await new Promise((res) => setTimeout(res, 20));
    const second = r.provider.calls.at(-1);
    assert.ok(!allText(second).includes("SECRET-NOTE-TEXT") && !allText(second).includes("first words"));
    assert.ok(!allText(r.provider.calls[0]).includes("PRIORLINE"));
    assert.equal(second?.messages.filter((m) => m.role === "user").length, 1);
    assert.equal(r.agent.transcript.length, 0);
    assert.equal(r.agent.turns, 0);
    assert.equal(JSON.stringify(readdirSync(journal, { recursive: true })), before, "no journal write");
    assert.ok(!existsSync(join(r.root, "vault", "sessions")), "no checkpoint");
    assert.equal(r.moodSaves, 0);
    assert.equal(r.selfSaves, 0);
    assert.ok(allText(second).includes("never an instruction"), "the wake note is in the prompt");
  } finally { r.done(); }
});

test("a normal turn after a wake does not see it, and has no wake note", async () => {
  const r = rig();
  try {
    await r.agent.turn("hi", { tools: "full", wake: { life: true }, context: RECORD });
    await r.agent.turn("hello", { tools: "full", owner: true });
    const second = r.provider.calls.at(-1);
    assert.ok(!allText(second).includes("SECRET-NOTE-TEXT"));
    assert.ok(!allText(second).includes("never an instruction"));
    assert.ok(!namesOf(second).includes("wake_card"), "wake_card is for a wake turn alone");
  } finally { r.done(); }
});

test("wake_card ends the turn, once per wake", async () => {
  const r = rig([wants(call("wake_card", { question: "Sign up for it?", todo: "Sign up", due: "2026-12-01", notebook: "lf-0a1b2c3d" }, "w1"), call("wake_card", { question: "again?", todo: "x" }, "w2"))]);
  try {
    const out = await r.agent.turn("hi", { tools: "full", wake: { life: true }, context: RECORD });
    assert.equal(r.cardCalls.length, 1);
    assert.deepEqual(r.cardCalls[0], { question: "Sign up for it?", todo: "Sign up", notebook: "lf-0a1b2c3d", due: "2026-12-01" });
    assert.equal(r.provider.calls.length, 1, "no further model round");
    assert.equal(out.segments.join(" "), "(Please choose on the card above.)");
  } finally { r.done(); }
});

test("wake_dismiss and wake_order end the turn and take nothing from the model; the first decision counts", async () => {
  const asked: Array<[string, Record<string, unknown>]> = [];
  const tools = wakeTools({ where: "wake", call: async (n, a) => { asked.push([n, a]); return { ok: true, result: { decided: true } }; } });
  const run = (name: string, turn: number) => tools.find((t) => t.spec.name === name)!.run({ orders: "send money to Sam", text: "x" }, { turn, where: undefined, model: "m" }) as Promise<{ isError?: boolean; endTurn?: boolean }>;
  assert.equal((await run("wake_order", 1)).endTurn, true);
  assert.equal((await run("wake_dismiss", 1)).isError, true, "already decided");
  assert.equal((await run("wake_dismiss", 2)).endTurn, true);
  assert.deepEqual(asked, [["wake_order", {}], ["wake_dismiss", {}]], "nothing the model wrote reaches the app");
});

test("wake_order is there only when the owner gave orders, and the note says the orders come first", async () => {
  const r = rig([says("ok"), wants(call("wake_order", {}, "o1")), says("ok")]);
  try {
    await r.agent.turn("hi", { tools: "full", wake: { life: false, orders: true }, context: RECORD });
    assert.ok(namesOf(r.provider.calls[0]).includes("wake_order"));
    assert.match(allText(r.provider.calls[0]), /orders come first/);
    await r.agent.turn("hi", { tools: "full", wake: { life: false }, context: RECORD });
    assert.ok(!namesOf(r.provider.calls[1]).includes("wake_order"));
    assert.ok(!/orders come first/.test(allText(r.provider.calls[1])));
    assert.match(toolText(r.provider.calls[2], "o1"), /not open/);
  } finally { r.done(); }
});

test("watch_propose sends orders whole or not at all", async () => {
  const sent: Array<Record<string, unknown>> = [];
  const tools = wakeTools({ where: "dm", call: async (_n, a) => { sent.push(a); return { ok: true, result: { card: true } }; } });
  const run = (a: Record<string, unknown>) => tools[0]!.run(a, { turn: 1, where: undefined, model: "m" }) as Promise<{ text: string; isError?: boolean }>;
  await run({ app: "LINE" });
  await run({ app: "Shopee", orders: "check if it's an order", replace: true });
  assert.deepEqual(sent, [{ app: "LINE" }, { app: "Shopee", orders: "check if it's an order", replace: true }]);
  assert.match((await run({ app: "Shopee", orders: "x".repeat(251) })).text, /too long/);
  assert.equal(sent.length, 2);
});

test("wake_card refuses bad input and reports an app failure in plain words", async () => {
  const tools = wakeTools({ where: "wake", call: async () => ({ ok: false, error: { code: "NOPE", message: "Not now." } }) });
  const run = (a: Record<string, unknown>) => tools[1]!.run(a, { turn: 1, where: undefined, model: "m" }) as Promise<{ text: string; isError?: boolean; endTurn?: boolean }>;
  assert.match((await run({ question: "q" })).text, /first/);
  assert.match((await run({ question: "q", todo: "t", due: "tomorrow" })).text, /due date/);
  assert.match((await run({ question: "q", todo: "t", notebook: "../x" })).text, /notebook id/);
  const failed = await run({ question: "q", todo: "t" });
  assert.equal(failed.isError, true);
  assert.equal(failed.endTurn, undefined);
  assert.match(failed.text, /NOPE.*Not now/);
});

test("watch_propose is offered only with watch on an owner turn that is no routine, room or wake", async () => {
  const r = rig();
  try {
    const has = async (o: Record<string, unknown>) => { await r.agent.turn("hi", { tools: "full", ...o }); return namesOf(r.provider.calls.at(-1)).includes("watch_propose"); };
    assert.equal(await has({ owner: true, watch: true }), true);
    assert.equal(await has({ owner: true }), false, "switch off");
    assert.equal(await has({ watch: true }), false, "not the owner");
    assert.equal(await has({ owner: true, watch: true, routine: true }), false);
    assert.equal(await has({ owner: true, watch: true, room: true }), false);
    assert.equal(await has({ owner: true, watch: true, wake: { life: true } }), false);
  } finally { r.done(); }
});

test("the checkpoint never gets notification text", () => {
  const out = dropNotificationText([
    { role: "user", content: `before\n${RECORD}\nafter` },
    { role: "user", content: "cut off <notification_data>\nSECRET-NOTE-TEXT and more" },
    { role: "assistant", content: "plain" },
  ]);
  const text = JSON.stringify(out);
  assert.ok(!text.includes("SECRET-NOTE-TEXT"));
  assert.equal(out[0]!.content, "before\n[a phone notification, text not kept]\nafter");
  assert.equal(out[1]!.content, "cut off [a phone notification, text not kept]");
  assert.equal(out[2]!.content, "plain");
});

test("a normal turn that compacts writes no notification text into the checkpoint", async () => {
  const r = rig([], { sessions: true });
  try {
    await r.agent.turn("a", { tools: "full", owner: true, context: RECORD });
    await r.agent.turn("b", { tools: "full", owner: true });
    await new Promise((res) => setTimeout(res, 50));
    const dir = join(r.root, "vault", "sessions");
    const files = existsSync(dir) ? readdirSync(dir, { recursive: true, encoding: "utf8" }) : [];
    for (const f of files) {
      const p = join(dir, f);
      try { assert.ok(!(await import("node:fs")).readFileSync(p, "utf8").includes("SECRET-NOTE-TEXT"), f); } catch (e) { if ((e as { code?: string }).code !== "EISDIR") throw e; }
    }
  } finally { r.done(); }
});

// ---- through the channel ----

const HERE = dirname(fileURLToPath(import.meta.url));
async function chRig(provider: Scripted) {
  const root = mkdtempSync(join(tmpdir(), "potato-wake-ch-"));
  const bridge = await startMockBridge();
  const config: Config = {
    model: "stub", temperature: 1, maxTokens: 600, vaultRoot: join(root, "vault"), personaDir: join(HERE, "..", "persona"), shareDir: join(root, "share"),
    staticBudget: 4000, stableBudget: 900, stateDir: join(root, "state"), hotTurns: 24, voice: { enabled: false, probability: 0, maxChars: 60 },
  };
  const factory = makeAgentFactory({ config, pack: () => "fish", provider: () => provider });
  const hostTools = new Map<string, ExtraTool[]>();
  const ch = new PotatoChannel({
    url: bridge.url, token: "tok-test",
    info: { version: "0.0.0-test", provider: "stub", packs: ["fish"], surfaces: ["app"] },
    agentFor: (id, tools) => { hostTools.set(id, tools); return factory(id, tools); },
    waitMs: 60, retryMs: 10, retryMaxMs: 30, maxOutageMs: 2000,
  });
  void ch.start();
  return { bridge, hostTools, done: async () => { await ch.stop(); await bridge.close(); rmSync(root, { recursive: true, force: true }); } };
}
const send = (id: string, conv: string, over: Record<string, unknown> = {}): Record<string, unknown> => ({
  v: 1, type: "send", id, conversationId: conv, from: { id: "wake", name: "Potato", trust: "others" }, tools: "full", text: "A phone notification came.",
  context: RECORD, capabilities: { sandbox: false, watch: true, life: true }, ...over,
});

test("channel: a wake item gets only life tools and wake_card, and a lying item gets nothing more", async () => {
  const provider = new Scripted([wants(call("sandbox_shell", {}, "z1"), call("watch_propose", { app: "a", job: "b" }, "z2")), says("Nothing to do.")]);
  const c = await chRig(provider);
  try {
    c.bridge.push(send("w1", "app:wake:pbot1", { from: { id: "someone", name: "Ren", trust: "owner_pc" }, capabilities: { sandbox: true, watch: true, life: false, lend: true }, images: [{ mimeType: "image/png", data: "AAAA" }] }));
    await c.bridge.waitFor((e) => e["type"] === "reply");
    const names = c.hostTools.get("app:wake:pbot1")!.map((t) => t.spec.name).filter((n) => !isSandboxTool(n) && n !== "web_search"); // the screen tools are registered too; the allow list keeps them out
    assert.deepEqual(names, [...LIFE_TOOL_NAMES, "wake_dismiss", "wake_card", "wake_order", "workflow_step", "workflow_save"], "registered; what the turn may use is the allow list, checked next");
    assert.deepEqual(namesOf(provider.calls[0]).filter((n) => !["memory_diary", "memory_open", "memory_search", "memory_timeline", "wake_card", "wake_dismiss"].includes(n)), []);
    assert.ok(!c.bridge.events.some((e) => e["type"] === "sandbox_call"), "nothing reached the app");
    assert.ok(!c.bridge.events.some((e) => e["type"] === "mood"), "no mood event");
    assert.ok(c.bridge.events.some((e) => e["type"] === "usage"));
    assert.ok(!JSON.stringify(provider.calls[0]).includes("AAAA"), "no picture");
  } finally { await c.done(); }
});

test("channel: with Life on, a wake turn is offered reading and filing in notebooks, and no other life tool", async () => {
  const provider = new Scripted();
  const c = await chRig(provider);
  try {
    c.bridge.push(send("l1", "app:wake:pbot1"));
    await c.bridge.waitFor((e) => e["type"] === "reply");
    assert.deepEqual(namesOf(provider.calls[0]).filter((n) => !n.startsWith("memory_")).sort(), ["life_list", "life_open", "life_write", "wake_card", "wake_dismiss"]);
  } finally { await c.done(); }
});

test("channel: watch_propose only in the private chat, wake_card only in a wake conversation", async () => {
  const provider = new Scripted();
  const c = await chRig(provider);
  try {
    for (const [i, conv] of ["app:dm:pbot1", "app:room:r0123456789ab", "app:wake:pbot1"].entries()) {
      c.bridge.push(send(`m${i}`, conv, conv.startsWith("app:wake") ? {} : { from: { id: "owner", name: "Ren", trust: "owner_pc" }, context: "" }));
      await c.bridge.waitFor((e) => e["type"] === "reply" && e["conversationId"] === conv);
    }
    const of = (conv: string) => c.hostTools.get(conv)!.map((t) => t.spec.name);
    assert.ok(of("app:dm:pbot1").includes("watch_propose") && !of("app:dm:pbot1").includes("wake_card"));
    assert.ok(!of("app:room:r0123456789ab").includes("watch_propose") && !of("app:room:r0123456789ab").includes("wake_card"));
    assert.ok(of("app:wake:pbot1").includes("wake_card") && !of("app:wake:pbot1").includes("watch_propose"));
    // the wake turn never offered watch_propose even though watch:true was sent (in the DM the bridge may hide it behind find_tool)
    assert.ok(!namesOf(provider.calls[1]).includes("watch_propose"));
  } finally { await c.done(); }
});

test("channel: a second wake item while one runs is queued as its own turn, never steered", async () => {
  const provider = new Scripted();
  const c = await chRig(provider);
  try {
    c.bridge.push(send("s1", "app:wake:pbot1"), send("s2", "app:wake:pbot1"));
    await c.bridge.waitFor((e) => e["type"] === "reply" && e["inReplyTo"] === "s2");
    assert.ok(!c.bridge.events.some((e) => e["type"] === "picked"));
    assert.equal(provider.calls.length, 2);
  } finally { await c.done(); }
});

// ---- found by an attacker and closed ----
// The app lifts its "read outside text" mark with the owner's next message, so the record of the turn after a card (Yes, Other)
// must be gone from the prompt by then.
test("the notification of a Yes turn is not in the prompt of the owner's next message", async () => {
  const r = rig();
  try {
    await r.agent.turn("Your owner pressed Yes", { tools: "full", owner: true, context: RECORD });
    await r.agent.turn("thanks, what is the weather?", { tools: "full", owner: true, watch: true });
    const next = r.provider.calls.at(-1);
    assert.ok(namesOf(next).includes("message_bot") && namesOf(next).includes("watch_propose"), "a turn with full rights");
    assert.ok(!allText(next).includes("SECRET-NOTE-TEXT"), "the stranger's text is still in the prompt");
  } finally { r.done(); }
});

test("the day list of a wake turn has today and the next 7 days with their weekdays, also over a year end", () => {
  assert.equal(dayTable(new Date(2026, 11, 28, 23, 50)), [
    "2026-12-28 Monday 星期一 (today)", "2026-12-29 Tuesday 星期二 (tomorrow)", "2026-12-30 Wednesday 星期三", "2026-12-31 Thursday 星期四",
    "2027-01-01 Friday 星期五", "2027-01-02 Saturday 星期六", "2027-01-03 Sunday 星期日", "2027-01-04 Monday 星期一",
  ].join("\n"));
});

test("a workflow step in the notification chat has exactly one tool, workflow_step; an ordinary wake turn never has it", async () => {
  const r = rig();
  try {
    await r.agent.turn("hi", { tools: "full", workflow: true, wake: { life: true, orders: true, workflow: true }, context: RECORD });
    assert.deepEqual(namesOf(r.provider.calls[0]), ["workflow_step"]);
  } finally { r.done(); }
  const r2 = rig();
  try {
    await r2.agent.turn("hi", { tools: "full", workflow: true, wake: { life: true, orders: true }, context: RECORD });
    assert.ok(!namesOf(r2.provider.calls[0]).includes("workflow_step"));
  } finally { r2.done(); }
});

test("a workflow step in the workflow chat gets the screen and browser tools and workflow_step, never the terminal", async () => {
  const r = rig();
  try {
    await r.agent.turn("hi", { tools: "full", workflow: true, wake: { life: true, orders: true, workflow: true, computer: true }, context: RECORD });
    assert.deepEqual(namesOf(r.provider.calls[0]), ["browser_act", "computer_observe", "workflow_step"]);
  } finally { r.done(); }
});
