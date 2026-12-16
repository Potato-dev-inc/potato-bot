import { test } from "node:test";
import assert from "node:assert/strict";
import { LIFE_TOOL_NAMES, lifeTools } from "../src/core/life-tools.ts";
import { wakeTools } from "../src/core/wake-tools.ts";

const call = async () => ({ ok: true as const, result: {} });

test("life-core: the Life tool list", () => {
  assert.deepEqual(lifeTools({ call }).map((t) => t.spec.name), [...LIFE_TOOL_NAMES]);
});

test("wake-core: wake_card only in a wake conversation, watch_propose only in the private chat", () => {
  const names = (where?: "wake" | "dm" | "other") => wakeTools({ call, ...(where ? { where } : {}) }).map((t) => t.spec.name);
  assert.deepEqual(names(), []);
  assert.deepEqual(names("other"), []);
  assert.deepEqual(names("wake"), ["wake_dismiss", "wake_card", "wake_order"]);
  assert.deepEqual(names("dm"), ["watch_propose"]);
  assert.equal(wakeTools({ call, where: "dm" })[0]!.gate, "watch");
  assert.equal(wakeTools({ call, where: "wake" })[0]!.gate, undefined);
});
