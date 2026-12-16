// Streaming replies, the stall timer and the backup model of the OpenAI-compatible provider.
import { test, afterEach } from "node:test";
import assert from "node:assert/strict";
import { OpenAICompatProvider } from "../src/core/openai.ts";
import { CodedError } from "../src/core/errors.ts";

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
});

const enc = new TextEncoder();
const json = (body: unknown): Response =>
  new Response(JSON.stringify(body), { status: 200, headers: { "Content-Type": "application/json" } });

/** An SSE reply whose bytes are cut at `cuts` (so a line or a multi-byte character can be split anywhere). */
function sse(events: unknown[], cuts: number[] = []): Response {
  const bytes = enc.encode(events.map((e) => `data: ${typeof e === "string" ? e : JSON.stringify(e)}\n\n`).join(""));
  const parts: Uint8Array[] = [];
  let at = 0;
  for (const cut of [...cuts, bytes.length]) {
    if (cut > at) parts.push(bytes.slice(at, cut));
    at = Math.max(at, cut);
  }
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      for (const p of parts) controller.enqueue(p);
      controller.close();
    },
  });
  return new Response(body, { status: 200, headers: { "Content-Type": "text/event-stream" } });
}

function fakeFetch(handler: (body: Record<string, unknown>, signal?: AbortSignal | null) => Response | Promise<Response>): { bodies: Array<Record<string, unknown>> } {
  const bodies: Array<Record<string, unknown>> = [];
  globalThis.fetch = (async (_url: unknown, init?: RequestInit) => {
    const body = JSON.parse(String(init?.body)) as Record<string, unknown>;
    bodies.push(body);
    return handler(body, init?.signal);
  }) as typeof fetch;
  return { bodies };
}

/** A fetch that never answers until its signal fires. */
const hang = (signal?: AbortSignal | null): Promise<Response> =>
  new Promise((_resolve, reject) => signal?.addEventListener("abort", () => reject(new Error("aborted")), { once: true }));

const req = { messages: [{ role: "user" as const, content: "hi" }], maxTokens: 600 };
const usage = { prompt_tokens: 10, completion_tokens: 5, prompt_cache_hit_tokens: 4, prompt_cache_miss_tokens: 6 };

function make(extra: Partial<ConstructorParameters<typeof OpenAICompatProvider>[0]> = {}): OpenAICompatProvider {
  const p = new OpenAICompatProvider({ apiKey: "k", baseUrl: "https://x.test/v1", model: "main", name: "deepseek", stallMs: 80, ...extra });
  p.retryDelayMs = 1;
  return p;
}

const text = "你好，世界！今天天氣很好。";
const chunks = (): unknown[] => [
  { choices: [{ delta: { reasoning_content: "hmm " } }] },
  { choices: [{ delta: { reasoning_content: "ok" } }] },
  ...[...text].map((ch) => ({ choices: [{ delta: { content: ch } }] })),
  { choices: [{ delta: { tool_calls: [{ index: 0, id: "c1", function: { name: "run_terminal", arguments: '{"comm' } }] } }] },
  { choices: [{ delta: { tool_calls: [{ index: 0, function: { arguments: 'and":"ls"}' } }] } }] },
  { choices: [{ delta: { tool_calls: [{ index: 1, id: "c2", function: { name: "other", arguments: "{}" } }] } }] },
  { choices: [{ delta: {}, finish_reason: "tool_calls" }] },
  { choices: [], usage },
  "[DONE]",
];

test("a streamed reply gives the same result as the same reply in one JSON body, however the bytes are cut", async () => {
  fakeFetch(() =>
    json({
      choices: [
        {
          message: {
            content: text,
            reasoning_content: "hmm ok",
            tool_calls: [
              { id: "c1", function: { name: "run_terminal", arguments: '{"command":"ls"}' } },
              { id: "c2", function: { name: "other", arguments: "{}" } },
            ],
          },
          finish_reason: "tool_calls",
        },
      ],
      usage,
    }),
  );
  const plain = await make().chat(req);
  for (const cuts of [[], [7, 40, 41, 95, 300], Array.from({ length: 200 }, (_, i) => i * 5 + 1)]) {
    fakeFetch(() => sse(chunks(), cuts));
    const got = await make().chat(req);
    assert.deepEqual(got, plain);
  }
});

test("the text so far is passed on as it arrives, and cleared when a try starts", async () => {
  fakeFetch(() => sse([{ choices: [{ delta: { content: "He" } }] }, { choices: [{ delta: { content: "llo" } }] }, { choices: [{ delta: {}, finish_reason: "stop" }] }, "[DONE]"]));
  const seen: string[] = [];
  const res = await make().chat({ ...req, onDelta: (t) => seen.push(t) });
  assert.equal(res.text, "Hello");
  assert.deepEqual(seen, ["", "He", "Hello"]);
});

test("a tool call printed as text is never passed on", async () => {
  fakeFetch(() => sse([{ choices: [{ delta: { content: "ok <｜DSML｜function_calls>" } }] }, { choices: [{ delta: {}, finish_reason: "stop" }] }, "[DONE]"]));
  const seen: string[] = [];
  await make().chat({ ...req, onDelta: (t) => seen.push(t) });
  assert.deepEqual(seen, [""]);
});

test("the request asks for a stream with usage, and a plain chat turn switches thinking off on DeepSeek only", async () => {
  const f = fakeFetch(() => sse([{ choices: [{ delta: { content: "a" } }] }, { choices: [{ delta: {}, finish_reason: "stop" }] }, "[DONE]"]));
  await make().chat({ ...req, noThinking: true });
  await make().chat(req);
  await make({ name: "opencode-go" }).chat({ ...req, noThinking: true });
  await make({ thinking: "enabled" }).chat({ ...req, noThinking: true });
  assert.equal(f.bodies[0]!["stream"], true);
  assert.deepEqual(f.bodies[0]!["stream_options"], { include_usage: true });
  assert.deepEqual(f.bodies[0]!["thinking"], { type: "disabled" });
  assert.equal("thinking" in f.bodies[1]!, false);
  assert.equal("thinking" in f.bodies[2]!, false);
  assert.deepEqual(f.bodies[3]!["thinking"], { type: "enabled" });
});

test("a stream that ends with no finish is an unreadable reply", async () => {
  fakeFetch(() => sse([{ choices: [{ delta: { content: "a" } }] }]));
  await assert.rejects(make().chat(req), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_DOWN" && e.reason === "unreadable reply");
});

test("the stall timer restarts at every chunk: a long answer that keeps coming is not cut", async () => {
  fakeFetch(() => {
    const body = new ReadableStream<Uint8Array>({
      async start(controller) {
        for (let i = 0; i < 5; i++) {
          await new Promise((r) => setTimeout(r, 40));
          controller.enqueue(enc.encode(`data: ${JSON.stringify({ choices: [{ delta: { content: "x" } }] })}\n\n`));
        }
        controller.enqueue(enc.encode(`data: ${JSON.stringify({ choices: [{ delta: {}, finish_reason: "stop" }] })}\n\ndata: [DONE]\n\n`));
        controller.close();
      },
    });
    return new Response(body, { status: 200, headers: { "Content-Type": "text/event-stream" } });
  });
  const res = await make().chat(req);
  assert.equal(res.text, "xxxxx");
});

test("a stall is retried once, then the backup model answers, and the result names it", async () => {
  const f = fakeFetch((body, signal) => (body["model"] === "main" ? hang(signal) : sse([{ choices: [{ delta: { content: "from backup" } }] }, { choices: [{ delta: {}, finish_reason: "stop" }] }, "[DONE]"])));
  const res = await make({ fallbackModel: "backup" }).chat(req);
  assert.equal(res.text, "from backup");
  assert.equal(res.model, "backup");
  assert.deepEqual(f.bodies.map((b) => b["model"]), ["main", "main", "backup"]);
});

test("after a switch the backup keeps the next calls (no second stall to wait out)", async () => {
  const f = fakeFetch((body, signal) => (body["model"] === "main" ? hang(signal) : sse([{ choices: [{ delta: { content: "b" } }] }, { choices: [{ delta: {}, finish_reason: "stop" }] }, "[DONE]"])));
  const p = make({ fallbackModel: "backup" });
  await p.chat(req);
  await p.chat(req);
  assert.deepEqual(f.bodies.map((b) => b["model"]), ["main", "main", "backup", "backup"]);
});

test("a switch is logged with its reason, and the next turn tries the main model first", async () => {
  const f = fakeFetch((body, signal) => (body["model"] === "main" ? hang(signal) : sse([{ choices: [{ delta: { content: "b" } }] }, { choices: [{ delta: {}, finish_reason: "stop" }] }, "[DONE]"])));
  const logged: string[] = [];
  const real = console.error;
  console.error = (...a: unknown[]) => void logged.push(a.join(" "));
  try {
    const p = make({ fallbackModel: "backup" });
    await p.chat(req);
    p.startTurn();
    await p.chat(req);
  } finally {
    console.error = real;
  }
  assert.deepEqual(f.bodies.map((b) => b["model"]), ["main", "main", "backup", "main", "main", "backup"]);
  assert.equal(logged.length, 2);
  assert.match(logged[0]!, /\[provider\] fell back from main to backup: model stalled/);
});

test("with no answer from either model the first error stands (PROVIDER_DOWN)", async () => {
  fakeFetch((_b, signal) => hang(signal));
  await assert.rejects(make({ fallbackModel: "backup" }).chat(req), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_DOWN" && e.reason === "model stalled");
});

test("when the backup is down too, the main model is asked again before giving up", async () => {
  let mainDown = true;
  const f = fakeFetch((body, signal) => {
    if (body["model"] === "main") return mainDown ? hang(signal) : sse([{ choices: [{ delta: { content: "m" } }] }, { choices: [{ delta: {}, finish_reason: "stop" }] }, "[DONE]"]);
    return new Response("{}", { status: 503 });
  });
  const p = make({ fallbackModel: "backup" });
  p.backupUntilForTest(Date.now() + 60_000);
  mainDown = false;
  const res = await p.chat(req);
  assert.equal(res.model, "main");
  assert.deepEqual(f.bodies.map((b) => b["model"]), ["backup", "backup", "main"]);
});

test("a bad key or a limit never switches to the backup model", async () => {
  for (const status of [401, 429]) {
    const f = fakeFetch(() => new Response("{}", { status }));
    await assert.rejects(make({ fallbackModel: "backup" }).chat(req), (e: unknown) => e instanceof CodedError && e.status === status);
    assert.deepEqual(f.bodies.map((b) => b["model"]), ["main"]);
  }
});

test("a 503 is retried once, then the backup answers", async () => {
  const f = fakeFetch((body) => (body["model"] === "main" ? new Response("{}", { status: 503 }) : json({ choices: [{ message: { content: "ok" }, finish_reason: "stop" }], usage })));
  const res = await make({ fallbackModel: "backup" }).chat(req);
  assert.equal(res.model, "backup");
  assert.equal(f.bodies.length, 3);
});

test("Stop during a stream ends it as a network error, not a stall", async () => {
  fakeFetch((_b, signal) => hang(signal));
  const stop = new AbortController();
  const done = make({ stallMs: 10_000, fallbackModel: "backup" }).chat({ ...req, signal: stop.signal });
  setTimeout(() => stop.abort(), 20);
  await assert.rejects(done, (e: unknown) => e instanceof CodedError && e.code === "NETWORK");
});
