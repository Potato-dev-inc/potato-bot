import { test } from "node:test";
import assert from "node:assert/strict";
import { formatWorkflowReply, workflowTools, WORKFLOW_TOOL_NAMES } from "../src/core/workflow-tools.ts";
import { ROOM_OFF_TOOLS } from "../src/core/loop.ts";

const ctx = { turn: 1, where: undefined, model: "m" };

test("workflow_step is offered only on a workflow step; workflow_save only on the owner's own turn", () => {
  const tools = workflowTools({ call: async () => ({ ok: true, result: {} }) });
  assert.deepEqual(tools.map((t) => t.spec.name), [...WORKFLOW_TOOL_NAMES]);
  assert.equal(tools.find((t) => t.spec.name === "workflow_step")!.gate, "workflow");
  assert.equal(tools.find((t) => t.spec.name === "workflow_save")!.gate, "owner_person");
});

test("a group never gets them", () => {
  for (const name of WORKFLOW_TOOL_NAMES) assert.ok(ROOM_OFF_TOOLS.has(name), `${name} is off in a room`);
});

test("workflow_step needs run, token and answer; the arguments go to the app unchanged and the step ends the turn", async () => {
  let seen: { tool: string; args: Record<string, unknown> } | undefined;
  const step = workflowTools({
    call: async (tool, args) => {
      seen = { tool, args };
      return { ok: true, result: { noted: true, note: "Noted. Your turn ends now." } };
    },
  })[0]!;
  assert.deepEqual(step.spec.parameters["required"], ["run", "token", "answer"]);
  const args = { run: "r-1", token: "abc", answer: "Question", fills: { order: "x" } };
  const out = await step.run(args, ctx);
  assert.ok(typeof out !== "string");
  assert.equal(out.endTurn, true);
  assert.equal(out.text, "Noted. Your turn ends now.");
  assert.deepEqual(seen, { tool: "workflow_step", args });
});

test("workflow_save describes the file format, and a refusal lists the lines to fix", async () => {
  const save = workflowTools({ call: async () => ({ ok: false, error: { code: "POTATO_WORKFLOW_INVALID", message: "line 3: 'kind: sends' is not a node kind." } }) })[1]!;
  assert.match(save.spec.description, /SWITCHED OFF/);
  assert.match(save.spec.description, /kind: one of decide, job, check, ask, wait, computer, send, call, done/);
  assert.match(save.spec.description, /at most 3, then/);
  const out = await save.run({ folder: "x", text: "y" }, ctx);
  assert.ok(typeof out !== "string");
  assert.equal(out.isError, true);
  assert.match(out.text, /line 3/);
  assert.equal(out.endTurn, undefined);
});

test("an app that does not answer is a plain failure", async () => {
  const step = workflowTools({ call: async () => { throw new Error("boom"); } })[0]!;
  const out = await step.run({ run: "r", token: "t", answer: "a" }, ctx);
  assert.ok(typeof out !== "string");
  assert.equal(out.isError, true);
  assert.equal(formatWorkflowReply("workflow_save", { ok: true, result: {} }).text, "Saved, and it is off.");
});
