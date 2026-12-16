// A tool that made a card ends the turn; the canned English wait line is not shown as a bubble after a Chinese ask or a turn that talked.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Agent } from "../src/core/loop.ts";
import { initialMood } from "../src/persona/mood.ts";
import { CARD_WAIT_TEXT } from "../src/core/question-tools.ts";
import { ScriptedModel, callOf, usage } from "./helpers/loop-agent.ts";
import type { ExtraTool } from "../src/core/loop.ts";

const at = (): Date => new Date(2026, 10, 13, 10, 0, 0);
const cardTool: ExtraTool = {
  spec: { name: "make_card", description: "make a card", parameters: { type: "object", properties: {} } },
  run: () => ({ text: CARD_WAIT_TEXT, endTurn: true }),
};

async function turn(ask: string, roundText: string): Promise<{ segments: string[]; notes: string[] }> {
  const model = new ScriptedModel([{ text: roundText, usage, model: "m", toolCalls: [callOf("c1", "make_card", {})] }]);
  const agent = new Agent({ provider: model, persona: [{ id: "p", volatility: 0, content: "persona" }], mood: initialMood(at()), now: at, extraTools: [cardTool] });
  const notes: string[] = [];
  const r = await agent.turn(ask, { owner: true, onNote: (t: string) => (notes.push(t), true) });
  return { segments: r.segments, notes };
}

test("an English ask gets a short English line, not the canned one", async () => {
  assert.deepEqual((await turn("sign in to instagram.com", "")).segments, ["(Please choose on the card above.)"]);
});

test("a Chinese ask gets the wait line in Chinese", async () => {
  assert.deepEqual((await turn("請登入 instagram.com", "")).segments, ["（請在上面的卡片選擇。）"]);
});

test("a turn that already talked ends with no extra wait bubble", async () => {
  const r = await turn("sign in to instagram.com", "Opening the sign-in card for you.");
  assert.deepEqual(r.notes, ["Opening the sign-in card for you."]);
  assert.ok(r.segments.every((s) => s.trim() === ""), JSON.stringify(r.segments));
});
