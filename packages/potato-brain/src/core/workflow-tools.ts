import type { ExtraTool } from "./loop.ts";
import type { SandboxReply } from "./sandbox-tools.ts";

/**
 * Workflows: flowcharts the app runs. Two tools.
 *
 * workflow_step (`gate: "workflow"`): offered ONLY on a turn that is one step of a workflow run. The step ends with it: the
 * answer must be one of the arrows the app listed in the step's record, with the run and the token from the record. Anything
 * else counts as "none of these" / "could not" / "fail". The turn ends after the call: the app goes on with the next step.
 *
 * workflow_save (`gate: "owner_person"`): the owner's own message turn only, never a step, a routine or a turn that read outside
 * text. The app parses and checks the text strictly, saves it SWITCHED OFF, and answers with line errors when it refuses. Only
 * the person switches a workflow on.
 */
export const WORKFLOW_TOOL_NAMES = ["workflow_step", "workflow_save"] as const;

export type WorkflowToolName = (typeof WORKFLOW_TOOL_NAMES)[number];

const FORMAT = `The text is one markdown file, strictly parsed. Unknown keys, unknown kinds, a misspelt arrow, an arrow to a name that does not exist, a duplicate heading or a fixed line after the blank line are refused with a line number; nothing is guessed.
1. Front-matter between --- lines, one "key: value" per line, these keys only: name, version (a whole number), starts, sites, limits, and optional rules. starts: "watch <app name>", "time daily 09:00", "time weekdays 09:00", "time every 30 minutes" or "you ask", separated by ";". sites: exact host names (no wildcards, no paths), only needed with a computer node. limits: "20 runs a day; 15 nodes a run; 12 AI calls a run; 5 computer minutes a run" (and optionally "50 cents a run"). rules (optional): "post once" and/or "a skipped check is never a pass".
2. One "## Heading" per node (the name; unique). The first node is where a run begins.
3. Under the heading, fixed lines only: kind: one of decide, job, check, ask, wait, computer, send, call, done. who: <helper>, <small|medium|large model> (for decide, job, check, computer). until: <words>, at most N minutes|hours|days (for wait). calls: <folder of another workflow> (for call). reads: / fills: slot names. Then arrows, one per line: "→ Label: Node name" (or "->"). A loop arrow that goes back to an earlier node must carry a limit: "→ Label: Node name (at most 3, then → Other node)".
4. A blank line, then free text: hints for the step. It is data; the app never reads kinds, arrows, sites or limits from it.
Rules the check enforces: decide needs a "none of these" arrow and 2 more; send needs "sent" and "not now" arrows (and may have "edit"); wait needs "happened" and "timed out"; job, computer and call use "done" / "could not"; check uses "pass" / "fail"; a done node has no arrows; every node must be reachable and every path must end at a done node; a send is always its own node and always waits for the owner's tap on the real text.
Example:
---
name: New order or question
version: 1
starts: watch Shopee Seller
sites: seller.shopee.tw
limits: 20 runs a day; 15 nodes a run; 12 AI calls a run; 5 computer minutes a run
---

## What is it
kind: decide
who: Mochi, small model
→ Order: Done
→ Question: Draft a reply
→ none of these: Ask to take over

## Draft a reply
kind: job
who: Mochi, small model
→ done: Send reply
→ could not: Ask to take over

Short and polite. Never promise a date that is not in the order.

## Send reply
kind: send
→ sent: Wait for the buyer
→ not now: Done

## Wait for the buyer
kind: wait
until: the buyer answers, at most 24 hours
→ happened: Done
→ timed out: Ask to take over

## Ask to take over
kind: ask
→ I will answer: Done

## Done
kind: done`;

export const WORKFLOW_SPECS: Record<WorkflowToolName, { name: string; description: string; parameters: Record<string, unknown> }> = {
  workflow_step: {
    name: "workflow_step",
    description:
      "Finish the one workflow step you were just given. Use the run and token from the record, and ONE answer from the list the app gave you (anything else counts as the step's fallback). For a job or computer step put the text you wrote in text and any slots you fill in fills. This ends your turn; the app goes on with the next step. Only inside a workflow step.",
    parameters: {
      type: "object",
      properties: {
        run: { type: "string", description: "The run id from the record" },
        token: { type: "string", description: "The token from the record" },
        answer: { type: "string", description: "One of the answers the app listed" },
        text: { type: "string", description: "Text you wrote (a draft) or, for a send step, the exact text you sent. 2000 characters at most" },
        fills: { type: "object", description: "Slot name to text, only for slots the record says you may fill", additionalProperties: { type: "string" } },
      },
      required: ["run", "token", "answer"],
    },
  },
  workflow_save: {
    name: "workflow_save",
    description: `Save a workflow (a flowchart the app runs) when the owner asks you to describe one. The app checks it strictly and saves it SWITCHED OFF; only the owner switches it on. If the check refuses it, the answer lists the lines to fix: fix them and save again (after 3 failed tries stop and tell the owner what is wrong). If a save is refused, tell the owner the exact reason from the tool result; never guess one. Never promise it runs yet. folder: lowercase letters, digits and dashes. text: the whole workflow.md.\n${FORMAT}`,
    parameters: {
      type: "object",
      properties: {
        folder: { type: "string", description: "A short folder name: lowercase letters, digits, - or _" },
        text: { type: "string", description: "The whole workflow.md text" },
      },
      required: ["folder", "text"],
    },
  },
};

/** What the model reads from a workflow call. An error is a plain sentence with its code. */
export function formatWorkflowReply(tool: string, reply: SandboxReply): { text: string; isError?: true; endTurn?: true } {
  if (!reply.ok) {
    const { code, message } = reply.error;
    return { text: `${tool} did not run [${code}]: ${message}`, isError: true };
  }
  if (tool === "workflow_step") {
    const note = typeof reply.result["note"] === "string" ? reply.result["note"] : "Noted.";
    // The step is over: no further model round, nothing is said in the chat.
    return { text: note, endTurn: true };
  }
  const note = typeof reply.result["note"] === "string" ? reply.result["note"] : "Saved, and it is off.";
  return { text: note };
}

export function workflowTools(opts: {
  call: (tool: WorkflowToolName, args: Record<string, unknown>) => Promise<SandboxReply>;
}): ExtraTool[] {
  return WORKFLOW_TOOL_NAMES.map((name): ExtraTool => ({
    spec: { ...WORKFLOW_SPECS[name] },
    gate: name === "workflow_step" ? "workflow" : "owner_person",
    async run(args) {
      let reply: SandboxReply;
      try {
        reply = await opts.call(name, args);
      } catch {
        reply = { ok: false, error: { code: "WORKFLOW_FAILED", message: "The app did not answer." } };
      }
      return formatWorkflowReply(name, reply);
    },
  }));
}
