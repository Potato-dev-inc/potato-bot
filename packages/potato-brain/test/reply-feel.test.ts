import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { promotedToJobText, writesChinese } from "../src/core/loop.ts";
import { TALK_TURN_NOTE } from "../src/core/talk.ts";

const pack = (name: string, file: string) => readFileSync(new URL(`../persona/packs/${name}/${file}`, import.meta.url), "utf8");

test("writesChinese: mostly Han text only", () => {
  assert.equal(writesChinese("幫我整理一下檔案"), true);
  assert.equal(writesChinese("fix the build"), false);
  assert.equal(writesChinese("open GitHub 然後登入"), false);
  assert.equal(writesChinese(""), false);
});

test("job-promotion line follows the person's language", () => {
  assert.match(promotedToJobText("繼續"), /背景工作/);
  assert.match(promotedToJobText("continue"), /Press Stop/);
  assert.match(promotedToJobText(), /Press Stop/);
});

test("work note does not make every reply start with a restated plan", () => {
  assert.doesNotMatch(TALK_TURN_NOTE, /what you understood/);
  assert.match(TALK_TURN_NOTE, /Do not repeat the request back/);
});

test("every pack keeps the language rule, even against English tool text", () => {
  for (const p of ["fish", "potato", "pro"]) assert.match(pack(p, "rules.md"), /never switch to English because of them/, p);
});

test("potato says no tables, pro allows short lists, both at most one emoji", () => {
  assert.match(pack("potato", "core.md"), /No tables/);
  assert.match(pack("pro", "core.md"), /Short lists and small headings are fine/);
  for (const p of ["potato", "pro"]) assert.match(pack(p, "core.md"), /one emoji/);
});

test("safety rules stay in every pack", () => {
  for (const p of ["fish", "potato", "pro"]) assert.match(pack(p, "rules.md"), /passwords/);
});
