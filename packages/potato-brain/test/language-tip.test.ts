// The notes glued to the end of a user message follow the person's language, and the last line is the language rule.
import { test } from "node:test";
import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { Agent, LANG_RULE } from "../src/core/loop.ts";
import { loadPersona } from "../src/persona/persona.ts";
import { initialMood } from "../src/persona/mood.ts";
import type { ChatRequest, ChatResult, Provider } from "../src/types.ts";

const PERSONA_DIR = fileURLToPath(new URL("../persona", import.meta.url));
const at = () => new Date(2026, 10, 6, 10, 0, 0);
const HAN = /[㐀-鿿]/;

class Spy implements Provider {
  readonly name = "spy";
  requests: ChatRequest[] = [];
  async chat(req: ChatRequest): Promise<ChatResult> {
    this.requests.push(structuredClone(req));
    return { text: "ok", usage: { promptTokens: 1, completionTokens: 1, cacheHitTokens: 0, cacheMissTokens: 1 }, model: "spy" };
  }
}

async function lastUser(pack: string, text: string): Promise<string> {
  const spy = new Spy();
  const agent = new Agent({
    provider: spy,
    persona: loadPersona(PERSONA_DIR, pack),
    personaLoader: () => loadPersona(PERSONA_DIR, pack),
    pack: () => pack,
    mood: initialMood(at()),
    now: at,
  });
  await agent.turn(text, { owner: true, where: "app:dm:t" });
  const users = spy.requests[0]!.messages.filter((m) => m.role === "user");
  return users[users.length - 1]!.content;
}

test("pro + English: no mood, no Han characters, the language rule is the last line", async () => {
  const content = await lastUser("pro", "Explain in three sentences why the sky is blue.");
  const tip = content.slice(content.indexOf("Explain in three sentences why the sky is blue.") + 40);
  assert.ok(!HAN.test(tip), tip);
  assert.ok(content.trimEnd().endsWith(LANG_RULE));
});

test("fish + English: an English mood line, then the language rule", async () => {
  const content = await lastUser("fish", "Explain in three sentences why the sky is blue.");
  assert.ok(content.includes("(You right now:"), content);
  assert.ok(!content.includes("現在的你"));
  assert.ok(content.trimEnd().endsWith(LANG_RULE));
});

test("fish + Chinese: a Chinese mood line", async () => {
  const content = await lastUser("fish", "請用三句話說明天空為什麼是藍的。");
  assert.ok(content.includes("現在的你"), content);
  assert.ok(content.trimEnd().endsWith(LANG_RULE));
});

test("pro + Chinese: still no mood line", async () => {
  const content = await lastUser("pro", "請用三句話說明天空為什麼是藍的。");
  assert.ok(!content.includes("現在的你"));
  assert.ok(content.includes("現在："), "the clock stays, in Chinese");
});

test("a plain chat turn may write up to 4000 tokens", async () => {
  const spy = new Spy();
  const agent = new Agent({ provider: spy, persona: loadPersona(PERSONA_DIR, "pro"), pack: () => "pro", mood: initialMood(at()), now: at });
  await agent.turn("hello", { owner: true, where: "app:dm:t" });
  assert.equal(spy.requests[0]!.maxTokens, 4000);
});

test("after a tool round the language rule is said again, for that request only", async () => {
  const usage = { promptTokens: 1, completionTokens: 1, cacheHitTokens: 0, cacheMissTokens: 1 };
  const seen: ChatRequest[] = [];
  let n = 0;
  const provider: Provider = {
    name: "scripted",
    async chat(req: ChatRequest): Promise<ChatResult> {
      seen.push(structuredClone(req));
      return ++n === 1
        ? { text: "", toolCalls: [{ id: "c1", name: "probe", arguments: "{}" }], usage, model: "m" }
        : { text: "done", usage, model: "m" };
    },
  };
  const agent = new Agent({
    provider,
    persona: loadPersona(PERSONA_DIR, "pro"),
    pack: () => "pro",
    mood: initialMood(at()),
    now: at,
    extraTools: [{ spec: { name: "probe", description: "probe", parameters: { type: "object", properties: {} } }, run: () => "找到了：一個結果" }],
  });
  await agent.turn("Save a small workflow for my shop.", { owner: true, where: "app:dm:t" });
  assert.equal(seen.length, 2);
  const last = seen[1]!.messages[seen[1]!.messages.length - 1]!;
  assert.ok(last.content.includes(LANG_RULE), JSON.stringify(last));
  assert.ok(!JSON.stringify(seen[0]!.messages.slice(-1)).includes("again"), "the first round has only the tip's rule");
});

test("every pack says an ordinary code word is not a secret", async () => {
  const { readFileSync } = await import("node:fs");
  for (const pack of ["fish", "potato", "pro"]) {
    const rules = readFileSync(new URL(`../persona/packs/${pack}/rules.md`, import.meta.url), "utf8");
    assert.ok(rules.includes("blue-kettle-42") && rules.includes("never quote it"), pack);
  }
});

test("a Chinese seed followed by an English message gives the English rule, after the seeded history", async () => {
  const spy = new Spy();
  const agent = new Agent({ provider: spy, persona: loadPersona(PERSONA_DIR, "pro"), personaLoader: () => loadPersona(PERSONA_DIR, "pro"), pack: () => "pro", mood: initialMood(at()), now: at });
  agent.seedHistory([
    { role: "user", text: "請幫我查一下明天的天氣。" },
    { role: "assistant", text: "明天會下雨。" },
  ]);
  await agent.turn("What time is it in Tokyo?", { owner: true, where: "app:dm:t" });
  const msgs = spy.requests[0]!.messages;
  const users = msgs.filter((m) => m.role === "user");
  const last = users[users.length - 1]!.content;
  assert.ok(msgs.findIndex((m) => m.content.includes("請幫我查一下明天的天氣")) < msgs.length - 1, "history comes first");
  assert.ok(last.includes("reply in English"), last);
  assert.ok(!last.includes("reply in Chinese"));
  assert.ok(last.trimEnd().endsWith(LANG_RULE));
});
