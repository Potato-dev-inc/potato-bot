// The Anthropic Messages API provider (streaming, tool use) and the Claude plan provider (the person's own program).
import { test, afterEach } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { AnthropicProvider, toWire } from "../src/core/anthropic.ts";
import { ClaudePlanProvider, planArgs } from "../src/core/claude-plan.ts";
import { CodedError } from "../src/core/errors.ts";

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
});
const enc = new TextEncoder();

function sse(events: unknown[]): Response {
  const text = events.map((e) => `event: x\ndata: ${JSON.stringify(e)}\n\n`).join("");
  const body = new ReadableStream<Uint8Array>({
    start(c) {
      c.enqueue(enc.encode(text));
      c.close();
    },
  });
  return new Response(body, { status: 200, headers: { "Content-Type": "text/event-stream" } });
}

function fake(handler: (body: Record<string, any>, headers: Record<string, string>) => Response): { bodies: Array<Record<string, any>>; headers: Array<Record<string, string>> } {
  const bodies: Array<Record<string, any>> = [];
  const headers: Array<Record<string, string>> = [];
  globalThis.fetch = (async (_url: unknown, init?: RequestInit) => {
    const body = JSON.parse(String(init?.body)) as Record<string, any>;
    bodies.push(body);
    headers.push(init?.headers as Record<string, string>);
    return handler(body, init?.headers as Record<string, string>);
  }) as typeof fetch;
  return { bodies, headers };
}

const textReply = (text: string): Response =>
  sse([
    { type: "message_start", message: { usage: { input_tokens: 10, cache_read_input_tokens: 90, cache_creation_input_tokens: 5, output_tokens: 1 } } },
    { type: "content_block_start", index: 0, content_block: { type: "thinking", thinking: "", signature: "" } },
    { type: "content_block_delta", index: 0, delta: { type: "signature_delta", signature: "SIG" } },
    { type: "content_block_start", index: 1, content_block: { type: "text", text: "" } },
    { type: "content_block_delta", index: 1, delta: { type: "text_delta", text } },
    { type: "message_delta", delta: { stop_reason: "end_turn" }, usage: { output_tokens: 7 } },
    { type: "message_stop" },
  ]);

test("a plain reply is read, priced from its usage, and sends no temperature, no thinking field and no forced tool", async () => {
  const f = fake(() => textReply("hello"));
  const p = new AnthropicProvider({ apiKey: "sk-ant-test-0000000000", model: "claude-sonnet-5-5" });
  const seen: string[] = [];
  const res = await p.chat({ messages: [{ role: "system", content: "be nice" }, { role: "user", content: "hi" }], temperature: 0.3, onDelta: (s) => seen.push(s) });
  assert.equal(res.text, "hello");
  assert.deepEqual(res.usage, { promptTokens: 105, completionTokens: 7, cacheHitTokens: 90, cacheMissTokens: 15 });
  assert.equal(res.model, "claude-sonnet-5-5");
  assert.ok(seen.includes("hello"));
  const body = f.bodies[0]!;
  assert.equal(body["temperature"], undefined);
  assert.equal(body["thinking"], undefined);
  assert.equal(body["tool_choice"], undefined);
  assert.equal(body["stream"], true);
  assert.equal(body["system"][0].text, "be nice");
  assert.equal(f.headers[0]!["x-api-key"], "sk-ant-test-0000000000");
  assert.ok(res.reasoning?.includes("SIG"), "thinking blocks are kept to be sent back");
});

test("a tool call is read, and the next request sends the tool result in one user message with the thinking blocks back", async () => {
  let n = 0;
  const f = fake(() =>
    n++ === 0
      ? sse([
          { type: "message_start", message: { usage: { input_tokens: 5, output_tokens: 1 } } },
          { type: "content_block_start", index: 0, content_block: { type: "tool_use", id: "toolu_1", name: "web_fetch" } },
          { type: "content_block_delta", index: 0, delta: { type: "input_json_delta", partial_json: '{"url":' } },
          { type: "content_block_delta", index: 0, delta: { type: "input_json_delta", partial_json: '"https://a.example"}' } },
          { type: "message_delta", delta: { stop_reason: "tool_use" }, usage: { output_tokens: 9 } },
          { type: "message_stop" },
        ])
      : textReply("done"),
  );
  const p = new AnthropicProvider({ apiKey: "sk-ant-test-0000000000", model: "claude-haiku-5-5" });
  const tools = [{ name: "web_fetch", description: "d", parameters: { properties: { url: { type: "string" } } } }];
  const first = await p.chat({ messages: [{ role: "user", content: "open it" }], tools });
  assert.equal(first.toolCalls?.[0]?.name, "web_fetch");
  assert.equal(first.toolCalls?.[0]?.arguments, '{"url":"https://a.example"}');
  await p.chat({
    messages: [
      { role: "user", content: "open it" },
      { role: "assistant", content: "", toolCalls: first.toolCalls!, ...(first.reasoning ? { reasoning: first.reasoning } : {}) },
      { role: "tool", content: "page text", toolCallId: first.toolCalls![0]!.id },
      { role: "tool", content: "second", toolCallId: first.toolCalls![0]!.id },
    ],
    tools,
  });
  const sent = f.bodies[1]!["messages"] as Array<{ role: string; content: Array<Record<string, any>> }>;
  assert.equal(sent.length, 3);
  assert.equal(sent[1]!.role, "assistant");
  assert.equal(sent[1]!.content.at(-1)!["type"], "tool_use");
  assert.deepEqual(sent[1]!.content.at(-1)!["input"], { url: "https://a.example" });
  assert.equal(sent[2]!.role, "user");
  assert.equal(sent[2]!.content.length, 2, "a run of tool results is one user message");
  assert.equal(f.bodies[1]!["tools"][0].input_schema.type, "object");
});

test("a cut-off tool call is flagged, a refusal and a bad key are coded errors, and a 400 after thinking blocks retries without them", async () => {
  fake(() =>
    sse([
      { type: "message_start", message: { usage: { input_tokens: 5, output_tokens: 1 } } },
      { type: "content_block_start", index: 0, content_block: { type: "tool_use", id: "t", name: "x" } },
      { type: "message_delta", delta: { stop_reason: "max_tokens" }, usage: { output_tokens: 9 } },
      { type: "message_stop" },
    ]),
  );
  const p = new AnthropicProvider({ apiKey: "sk-ant-test-0000000000", model: "claude-sonnet-5-5" });
  const cut = await p.chat({ messages: [{ role: "user", content: "x" }], tools: [{ name: "x", description: "", parameters: {} }] });
  assert.equal(cut.cutOff, true);

  fake(() => new Response("{}", { status: 401 }));
  await assert.rejects(p.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_AUTH");
  fake(() => new Response('{"error":{"message":"Your credit balance is too low"}}', { status: 400 }));
  await assert.rejects(p.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_LIMIT");
  fake(() => new Response("{}", { status: 429 }));
  await assert.rejects(p.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_LIMIT");
  fake(() => sse([{ type: "message_start", message: { usage: {} } }, { type: "message_delta", delta: { stop_reason: "refusal" } }, { type: "message_stop" }]));
  await assert.rejects(p.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.reason === "refusal");

  let calls = 0;
  const f = fake(() => (calls++ === 0 ? new Response("{}", { status: 400 }) : textReply("ok")));
  const res = await p.chat({ messages: [{ role: "user", content: "x" }, { role: "assistant", content: "a", reasoning: 'anthropic-thinking:[{"type":"thinking","thinking":"","signature":"S"}]' }, { role: "user", content: "y" }] });
  assert.equal(res.text, "ok");
  assert.ok(JSON.stringify(f.bodies[0]).includes('"signature":"S"'));
  assert.ok(!JSON.stringify(f.bodies[1]).includes('"signature"'));
});

test("the wire form cleans a tool id and keeps pictures on the message that carries them", () => {
  const wire = toWire(
    [
      { role: "user", content: "see", images: [{ mimeType: "image/png", data: "AAAA" }] },
      { role: "assistant", content: "", toolCalls: [{ id: "dsml 0!", name: "t", arguments: "not json" }] },
      { role: "tool", content: "r", toolCallId: "dsml 0!" },
    ],
    true,
  );
  assert.equal(wire.messages[0]!.content[1]!["type"], "image");
  assert.deepEqual(wire.messages[1]!.content[0]!["input"], {});
  assert.equal((wire.messages[1]!.content[0]!["id"] as string), (wire.messages[2]!.content[0]!["tool_use_id"] as string));
  assert.match(wire.messages[1]!.content[0]!["id"] as string, /^[a-zA-Z0-9_-]+$/);
});

function fakeProgram(reply: unknown): { command: string; commandArgs: string[] } {
  const dir = mkdtempSync(join(tmpdir(), "fake-claude-"));
  const script = join(dir, "claude.mjs");
  writeFileSync(script, `process.stdin.resume();process.stdin.on("end",()=>{process.stdout.write(JSON.stringify(${JSON.stringify(reply)}));});`);
  return { command: process.execPath, commandArgs: [script] };
}

test("the plan provider runs the person's program, reads its structured answer, and only offered tools run", async () => {
  const cmd = fakeProgram({
    is_error: false,
    result: "{}",
    structured_output: { text: "on it", tool_calls: [{ name: "web_fetch", arguments_json: '{"url":"https://a.example"}' }, { name: "made_up", arguments_json: "{}" }] },
    usage: { input_tokens: 3, cache_read_input_tokens: 40, cache_creation_input_tokens: 2, output_tokens: 11 },
    modelUsage: { "claude-sonnet-5-5": {} },
  });
  const p = new ClaudePlanProvider({ model: "sonnet", ...cmd });
  const res = await p.chat({ messages: [{ role: "system", content: "persona" }, { role: "user", content: "hi" }], tools: [{ name: "web_fetch", description: "d", parameters: {} }] });
  assert.equal(res.text, "on it");
  assert.equal(res.toolCalls?.length, 1);
  assert.equal(res.toolCalls?.[0]?.name, "web_fetch");
  assert.equal(res.model, "claude-sonnet-5-5");
  assert.deepEqual(res.usage, { promptTokens: 45, completionTokens: 11, cacheHitTokens: 40, cacheMissTokens: 5 });
  assert.ok(!p.modelName.startsWith("claude-"), "no pictures go to the program, so the bot is told it cannot see");
});

test("the plan provider maps a sign-in failure and a plan limit to coded errors", async () => {
  const signedOut = new ClaudePlanProvider({ model: "haiku", ...fakeProgram({ is_error: true, result: "Not logged in · Please run /login", api_error_status: 401 }) });
  await assert.rejects(signedOut.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_AUTH");
  const limited = new ClaudePlanProvider({ model: "haiku", ...fakeProgram({ is_error: true, result: "You've hit your limit", api_error_status: 429 }) });
  await assert.rejects(limited.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_LIMIT");
  // The plan's own windows, and a signed-out program that sends no status.
  for (const [result, code] of [
    ["You've hit your session limit · resets 5pm", "PROVIDER_LIMIT"],
    ["You've hit your weekly limit · resets Mon 9am", "PROVIDER_LIMIT"],
    ["Claude AI usage limit reached|1767225600", "PROVIDER_LIMIT"],
    ["Invalid API key · Please run /login", "PROVIDER_AUTH"],
    ["OAuth token has expired · Please run /login", "PROVIDER_AUTH"],
  ] as const) {
    const provider = new ClaudePlanProvider({ model: "haiku", ...fakeProgram({ is_error: true, result }) });
    await assert.rejects(provider.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === code, result);
  }
  // What the program (2.1) really prints for `-p` with no sign-in: no status number.
  const real = new ClaudePlanProvider({ model: "haiku", ...fakeProgram({ type: "result", subtype: "success", is_error: true, api_error_status: null, api_error: "no_credential", terminal_reason: "api_error", result: "Not logged in · Please run /login", modelUsage: {} }) });
  await assert.rejects(real.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_AUTH");
  const missing = new ClaudePlanProvider({ model: "haiku", command: join(tmpdir(), "no-such-claude-program") });
  await assert.rejects(missing.chat({ messages: [{ role: "user", content: "x" }] }), (e: unknown) => e instanceof CodedError && e.code === "PROVIDER_AUTH");
});

test("the plan program is started with tools off twice and no settings, memory or saved session", () => {
  const args = planArgs("sonnet", "S.md");
  assert.deepEqual(args.slice(0, 8), ["-p", "--output-format", "json", "--tools", "", "--disallowedTools", "Read,Write,Edit,Glob,Grep,Bash,WebFetch,WebSearch,Task,NotebookEdit", "--strict-mcp-config"]);
  assert.deepEqual(args.slice(8, 15), ["--disable-slash-commands", "--setting-sources", "", "--no-session-persistence", "--model", "sonnet", "--system-prompt-file"]);
  assert.equal(args[15], "S.md");
  assert.equal(args[16], "--json-schema");
  assert.equal(args.length, 18);
});

test("a plan reply by its tier's model is not called a backup model", async () => {
  const { sameModel } = await import("../src/channels/potato.ts");
  assert.equal(sameModel("claude-sonnet-5-5", "sonnet (Claude plan)"), true);
  assert.equal(sameModel("claude-opus-5-5", "sonnet (Claude plan)"), false);
  assert.equal(sameModel("deepseek-chat", "deepseek-chat"), true);
  assert.equal(sameModel("deepseek-v4", "claude-sonnet-5-5"), false);
});
