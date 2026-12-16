// Plain chat keeps the chat temperature; a work turn and every round after a tool call run steadier (0.4).
import { test } from "node:test";
import assert from "node:assert/strict";
import { Agent } from "../src/core/loop.ts";
import { initialMood } from "../src/persona/mood.ts";
import { ScriptedModel, answerOf, callOf, wantsCall } from "./helpers/loop-agent.ts";
import type { ExtraTool } from "../src/core/loop.ts";

const at = (): Date => new Date(2026, 10, 13, 10, 0, 0);
const plainTool: ExtraTool = {
  spec: { name: "peek", description: "peek", parameters: { type: "object", properties: {} } },
  run: () => "seen",
};
const sandboxTool: ExtraTool = { ...plainTool, spec: { ...plainTool.spec, name: "probe" }, gate: "sandbox" };
const agentOf = (model: ScriptedModel): Agent =>
  new Agent({ provider: model, persona: [{ id: "p", volatility: 0, content: "persona" }], mood: initialMood(at()), now: at, temperature: 1.0, extraTools: [plainTool, sandboxTool] });

test("plain chat, first round: the chat temperature", async () => {
  const model = new ScriptedModel([answerOf("hi")]);
  await agentOf(model).turn("hello", { owner: true });
  assert.deepEqual(model.requests.map((r) => r.temperature), [1.0]);
});

test("the round after a tool call is 0.4", async () => {
  const model = new ScriptedModel([wantsCall(callOf("c1", "peek", {})), answerOf("done")]);
  await agentOf(model).turn("look", { owner: true });
  assert.deepEqual(model.requests.map((r) => r.temperature), [1.0, 0.4]);
});

test("a computer turn is 0.4 from the first round", async () => {
  const model = new ScriptedModel([answerOf("ok")]);
  await agentOf(model).turn("open the page", { owner: true, sandbox: true });
  assert.equal(model.requests[0]!.temperature, 0.4);
});
