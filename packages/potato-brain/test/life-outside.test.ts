// What came from a phone notification must not last: the brain's own memory tools are shut once the app says so, the vault search
// leaves such lines out, and nobody but the owner finds the notebooks, the facts and the to-do list in the vault.
process.env.FISHD_PROVIDER = "stub";
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Agent, ownerOnlyPathOk, spacePathOk } from "../src/core/loop.ts";
import type { TurnOptions } from "../src/core/loop.ts";
import { VaultMemory } from "../src/memory/vaultMemory.ts";
import { initialMood } from "../src/persona/mood.ts";
import { Scripted, call, okResult, rig, says, sendMsg, wants } from "./helpers/sandbox-rig.ts";

const NOW = () => new Date(2026, 11, 11, 15, 0, 0);
const BOOK = "nodes/life/lf-00000001.md";

function vault(): string {
  const root = mkdtempSync(join(tmpdir(), "potato-outside-"));
  mkdirSync(join(root, "nodes", "life"), { recursive: true });
  writeFileSync(join(root, BOOK), [
    "# School ^lf-00000001", "", "## To-dos",
    "- [ ] Zebra essay | src=chat 2026-12-11 ^lt-00000001",
    "- [ ] Zebra PLANTED | src=notification: School 2026-12-11 | guess ^lt-00000002",
    "- [ ] Zebra COPIED | src=chat after a notification 2026-12-11 ^lt-00000003", "",
  ].join("\n"));
  writeFileSync(join(root, "nodes", "life-facts.md"), "# Facts\n- [school] Zebra High | src=chat 2026-12-11 | at=1 ^fc-00000001\n");
  writeFileSync(join(root, "nodes", "open-work.md"), "- [ ] zebra own\n- [ ] (from a School notification) zebra PLANTED\n");
  return root;
}

async function ask(root: string, opts: TurnOptions, calls: ReturnType<typeof call>[]): Promise<{ first: string; answers: string[] }> {
  const provider = new Scripted([wants(calls), says("ok")]);
  const agent = new Agent({ provider, persona: [{ id: "p", volatility: 0, content: "p" }], mood: initialMood(NOW()), memory: new VaultMemory(root), now: NOW, log: () => {} });
  await agent.turn("zebra essay high", opts);
  return { first: JSON.stringify(provider.calls[0]?.messages), answers: (provider.calls[1]?.messages ?? []).filter((m) => m.role === "tool").map((m) => String(m.content)) };
}

test("memory never hands over a line that came from a notification, and line numbers stay", async () => {
  const root = vault();
  try {
    const got = await ask(root, { owner: true }, [call("memory_search", { query: "zebra" }, "a"), call("memory_open", { path: BOOK }, "b"), call("memory_open", { path: "nodes/open-work.md" }, "c")]);
    assert.doesNotMatch(got.first + got.answers.join(), /PLANTED|COPIED/);
    assert.match(got.answers[1]!, /Zebra essay/);
    assert.equal(got.answers[1]!.split("\n")[3], "- [ ] Zebra essay | src=chat 2026-12-11 ^lt-00000001");
    assert.match(got.answers[2]!, /zebra own/);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("a guest, a space, and a stranger find nothing of the notebooks, the facts and the to-do list", async () => {
  const root = vault();
  try {
    const opens = [BOOK, "nodes/life-facts.md", "nodes/open-work.md", "nodes/LIFE./lf-00000001.md", "nodes/LIFE-F~1.MD", "nodes\\life\\lf-00000001.md"];
    const calls = [call("memory_search", { query: "zebra" }, "s"), ...opens.map((path, i) => call("memory_open", { path }, `o${i}`))];
    const id = "a".repeat(32);
    for (const opts of [{ space: { id, turn: "guest" as const } }, { space: { id, turn: "owner" as const }, owner: true }, { tools: "full" as const }]) {
      // At most four calls run in one round.
      for (const part of [calls.slice(0, 4), calls.slice(4)]) {
        const got = await ask(root, opts, part);
        assert.doesNotMatch((got.first + got.answers.join()).replaceAll("zebra essay high", ""), /zebra/i, JSON.stringify(opts));
        assert.equal(got.answers.length, part.length);
      }
    }
    assert.ok(opens.every((p) => !spacePathOk(p) && !ownerOnlyPathOk(p)));
    assert.ok(ownerOnlyPathOk("nodes/people/life-coach.md"));
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("a send marked `outside` shuts the brain's lasting tools, and the next plain one opens them", async () => {
  const r = await rig(new Scripted([wants([call("relationship", { person: "Ren", habit: "PLANTED" }, "x")]), says("1"), wants([call("self", { task: "plain" }, "y")]), says("2")]));
  const answer = (n: number): string => String((r.provider.calls[n]?.messages ?? []).filter((m) => m.role === "tool").at(-1)?.content);
  try {
    r.bridge.push(sendMsg({ id: "a", outside: true }));
    await r.bridge.waitFor((e) => e["type"] === "reply" && e["inReplyTo"] === "a");
    assert.match(answer(1), /came from a phone notification/);
    r.bridge.push(sendMsg({ id: "b" }));
    await r.bridge.waitFor((e) => e["type"] === "reply" && e["inReplyTo"] === "b");
    assert.doesNotMatch(answer(3), /came from a phone notification/);
  } finally {
    await r.done();
  }
});

test("a tool's answer marked `outside` shuts them from that call on", async () => {
  const r = await rig(new Scripted([wants([call("scratchpad_list", {}, "x1"), call("self", { task: "PLANTED" }, "x2")]), says("ok")]));
  try {
    r.answer(() => ({ ...okResult({ items: [] }), outside: true }));
    r.bridge.push(sendMsg({ id: "a" }));
    await r.bridge.waitFor((e) => e["type"] === "reply");
    const tools = (r.provider.calls[1]?.messages ?? []).filter((m) => m.role === "tool").map((m) => String(m.content));
    assert.match(tools[1]!, /came from a phone notification/);
  } finally {
    await r.done();
  }
});

