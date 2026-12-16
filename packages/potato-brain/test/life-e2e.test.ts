// Life, end to end on the TS side: the REAL bundled brain (built with the app's script), a scripted stand-in model
// (helpers/stub-life-model.mjs) and a stand-in bridge that answers the life `sandbox_call`s like the app does.
// The calls the brain sent are written to fixtures/life-e2e-calls.json; the Rust half (potato/life/e2e_tests.rs)
// replays that same file through the real Service. The brain has no undo tool (undo is an app command), so Rust covers it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { startMockBridge } from "./helpers/mock-bridge.ts";
import { LIFE_TOOL_NAMES } from "../src/core/life-tools.ts";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, "..", "..", "..");
const STUB = pathToFileURL(join(HERE, "helpers", "stub-life-model.mjs")).href;
const INDEX = 'Life notebooks: lf-3f9a1c2e "School" 0 open';

const SCRIPT = [
  { text: "hey" }, // turn 0: life off
  { tool: "life_propose", args: { title: "School", summary: "NTU classes and exams" } },
  { tool: "life_write", args: { id: "lf-3f9a1c2e", op: "add", section: "todos", fields: { text: "Exam prep", due: "2026-12-20" }, guess: true } },
  { text: "Filed it." },
];

const send = (id: string, text: string, life: boolean): Record<string, unknown> => ({
  type: "send",
  id,
  conversationId: "app:dm:mochi",
  surface: "app",
  from: { id: "owner", name: "Pat", trust: "owner_pc" },
  text,
  tools: "full",
  context: life ? `Pat is on the desktop app.\n${INDEX}` : "Pat is on the desktop app.",
  capabilities: life ? { life: true } : {},
});

test("owner offer -> card -> yes -> filed to-do, through the real bundled brain", async () => {
  const dir = mkdtempSync(join(tmpdir(), "potato-life-e2e-"));
  const bundle = join(dir, "bundle");
  const build = spawnSync(process.execPath, [join(ROOT, "scripts", "bundle-potato-brain.mjs")], {
    cwd: ROOT, encoding: "utf8", timeout: 60000, env: { ...process.env, POTATO_BRAIN_OUT: bundle },
  });
  assert.equal(build.status, 0, build.stderr);
  const folders = { vault: join(dir, "vault"), state: join(dir, "vault", "state"), share: join(dir, "share-empty"), persona: join(dir, "persona") };
  for (const f of [folders.vault, folders.state, folders.share]) mkdirSync(f, { recursive: true });
  cpSync(join(bundle, "persona"), folders.persona, { recursive: true });
  const modelLog = join(dir, "model.log");
  const bridge = await startMockBridge("tok-life");
  const env: NodeJS.ProcessEnv = {};
  for (const n of ["PATH", "Path", "SystemRoot", "WINDIR", "TEMP", "TMP"]) if (process.env[n] !== undefined) env[n] = process.env[n];
  const child = spawn(process.execPath, ["--import", STUB, join(bundle, "brain.mjs")], {
    cwd: dir,
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
    env: {
      ...env,
      FISHD_PROVIDER: "deepseek", FISHD_VAULT: folders.vault, FISHD_PERSONA_DIR: folders.persona, FISHD_STATE_DIR: folders.state,
      FISHD_PACK: "fish", FISHD_VOICE: "0", FISHD_GATE: "heuristic", FISHD_SHARE_DIR: folders.share,
      DEEPSEEK_API_KEY: "sk-test-not-a-real-key-0123456789",
      PM_POTATO_URL: bridge.url, PM_POTATO_TOKEN: "tok-life", PM_POTATO_BOT: "mochi",
      STUB_DEEPSEEK_LOG: modelLog, STUB_LIFE_SCRIPT: JSON.stringify(SCRIPT),
    },
  });
  let stderr = "";
  child.stderr?.on("data", (c: Buffer) => (stderr += c.toString("utf8")));
  const exit = new Promise<number | null>((r) => child.once("exit", r));

  // The app's side: answer each life sandbox_call with a canned reply of the app's shape.
  const seen: Array<Record<string, unknown>> = [];
  const answered = new Set<string>();
  const timer = setInterval(() => {
    for (const e of bridge.events) {
      const callId = String(e["callId"]);
      if (e["type"] !== "sandbox_call" || answered.has(callId)) continue;
      answered.add(callId);
      seen.push(e);
      const result = e["tool"] === "life_propose"
        ? { card: true, cardId: "cd-1", message: "I asked your owner about a School notebook." }
        : { id: "lf-3f9a1c2e", title: "School", todos: [{ id: "lt-1a2b3c4d", text: "Exam prep", due: "2026-12-20", done: false, source: "chat 2026-12-11", guess: true }] };
      bridge.push({ type: "sandbox_result", callId, ok: true, result });
    }
  }, 10);
  try {
    await bridge.waitFor((e) => e["type"] === "hello", 10000);
    const turn = async (id: string, text: string, life: boolean): Promise<void> => {
      bridge.push(send(id, text, life));
      const r = await bridge.waitFor((e) => e["inReplyTo"] === id && ["reply", "error"].includes(String(e["type"])), 10000);
      assert.equal(r["type"], "reply", `${JSON.stringify(r)}\n${stderr}`);
      if (id === "m1") assert.deepEqual(r["segments"], ["I asked your owner about a School notebook."], "the card ends the turn");
    };
    await turn("m0", "hey", false);
    await turn("m1", "I study at NTU and have exams soon", true);
    await turn("m2", "Your owner said yes: the notebook \"School\" (lf-3f9a1c2e) is made. File what they told you in it.", true);

    const asked = readFileSync(modelLog, "utf8").trim().split("\n").map((l) => JSON.parse(l) as { tools: string[]; find: string; prompt: string });
    assert.equal(asked.length, 4, "hey, propose (card ends the turn), write, final words");
    // The loop hides rarely used tools behind find_tool/use_tool; the names it can reach are in find_tool's description.
    const reach = (i: number): string[] => [...asked[i]!.tools, ...asked[i]!.find.split("Tools you can find: ")[1]!.split(".")[0]!.split(", ")];
    assert.deepEqual(reach(0).filter((n) => LIFE_TOOL_NAMES.includes(n as never)), [], "no life tools without life:true");
    for (const i of [1, 2, 3]) assert.deepEqual(LIFE_TOOL_NAMES.filter((n) => !reach(i).includes(n)), [], `all seven reachable with life:true (request ${i})`);
    assert.ok(asked[1]!.prompt.includes("lf-3f9a1c2e"), "the index line reaches the model");

    const calls = seen.map((e) => ({ tool: e["tool"], args: e["args"] }));
    assert.deepEqual(calls, [
      { tool: "life_propose", args: SCRIPT[1]!["args"] },
      { tool: "life_write", args: SCRIPT[2]!["args"] },
    ]);
    writeFileSync(join(HERE, "fixtures", "life-e2e-calls.json"), `${JSON.stringify(calls, null, 2)}\n`);

    bridge.push({ type: "shutdown" });
    assert.equal(await exit, 0, stderr);
  } finally {
    clearInterval(timer);
    if (child.exitCode === null) child.kill();
    await exit;
    await bridge.close();
    rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  }
});
