import { test } from "node:test";
import assert from "node:assert/strict";
import { requestPaymentFillTool, requestIdentityTool, REQUEST_PAYMENT_NAME, REQUEST_IDENTITY_NAME, REQUEST_PAYMENT_SPEC } from "../src/core/vault-tools.ts";
import { ROOM_OFF_TOOLS } from "../src/core/loop.ts";

const FAKE_CARD = "4242 4242 4242 4242";
const ctx = { turn: 1, where: undefined, model: "m" };
type Out = string | { text: string; endTurn?: boolean; isError?: boolean };
const run = async (tool: { run: (a: Record<string, unknown>, c: typeof ctx) => Out | Promise<Out> }, args: Record<string, unknown>) => {
  const out = await tool.run(args, ctx);
  return typeof out === "string" ? { text: out } : out;
};

test("request_payment_fill: owner-person only, off in a room, sends only the site and the amount, ends the turn on a card", async () => {
  const sent: Array<[string, Record<string, unknown>]> = [];
  const tool = requestPaymentFillTool({ call: async (name, args) => (sent.push([name, args]), { ok: true, result: { card: true, cardId: "c1" } }) });
  assert.equal(tool.gate, "owner_person");
  assert.ok(ROOM_OFF_TOOLS.has(REQUEST_PAYMENT_NAME) && ROOM_OFF_TOOLS.has(REQUEST_IDENTITY_NAME));
  const out = await run(tool, { site: " shop.example.com ", amount: "$12.50" });
  assert.equal(out.endTurn, true);
  assert.deepEqual(sent, [[REQUEST_PAYMENT_NAME, { site: "shop.example.com", amount: "$12.50" }]]);
  assert.match(REQUEST_PAYMENT_SPEC.description, /never see the card number/i);
});

test("request_payment_fill: a card number, code or name in any argument is refused whole and never reaches the app", async () => {
  const sent: unknown[] = [];
  const tool = requestPaymentFillTool({ call: async (_n, a) => (sent.push(a), { ok: true, result: { card: true } }) });
  for (const args of [
    { site: "shop.example.com", amount: "$5", card: FAKE_CARD },
    { site: "shop.example.com", amount: "$5", cvc: "123" },
    { site: "shop.example.com", amount: "$5", name: "Pat Example" },
  ]) {
    const out = await run(tool, args);
    assert.equal(out.isError, true);
    assert.equal(out.text.includes(FAKE_CARD), false);
  }
  for (const bad of [{ site: `https://me:${FAKE_CARD}@shop.example.com`, amount: "$5" }, { site: "", amount: "$5" }, { site: "shop.example.com", amount: "lots" }, { site: "shop.example.com", amount: "" }]) {
    assert.equal((await run(tool, bad)).isError, true);
  }
  assert.equal(sent.length, 0);
});

test("request_identity: sends the name and reason; a card ends the turn; the details come back as text", async () => {
  const sent: Array<Record<string, unknown>> = [];
  let card = true;
  const tool = requestIdentityTool({ call: async (_n, a) => (sent.push(a), card ? { ok: true, result: { card: true } } : { ok: true, result: { identity: "Home", details: "Name: Pat Example" } }) });
  assert.equal(tool.gate, "owner_person");
  assert.equal((await run(tool, { identity: "Home", why: "to fill the form" })).endTurn, true);
  card = false;
  const got = await run(tool, { identity: "Home" });
  assert.match(got.text, /Pat Example/);
  assert.deepEqual(sent[1], { identity: "Home" });
  assert.equal((await run(tool, { identity: "Home", password: "x" })).isError, true);
});

test("a failed or silent app is an error line, not a thrown error", async () => {
  const down = requestPaymentFillTool({ call: async () => { throw new Error("gone"); } });
  assert.equal((await run(down, { site: "shop.example.com", amount: "$5" })).isError, true);
  const refused = requestIdentityTool({ call: async () => ({ ok: false, error: { code: "VAULT_NO_IDENTITY", message: "None saved." } }) });
  assert.match((await run(refused, {})).text, /VAULT_NO_IDENTITY/);
});
