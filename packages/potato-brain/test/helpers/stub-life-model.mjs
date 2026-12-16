// Like stub-deepseek.mjs, but the model maker answers by a SCRIPT: STUB_LIFE_SCRIPT is a JSON list of steps, taken in order,
// whatever the request says: {"text": "..."} or {"tool": "life_write", "args": {...}}. After the last step it says "done".
// Every request is logged to STUB_DEEPSEEK_LOG as one JSON line: the tool names offered, find_tool's description (tools hidden behind it are listed there) and the messages as text.
import { appendFileSync } from "node:fs";

const real = globalThis.fetch;
const logFile = process.env.STUB_DEEPSEEK_LOG ?? "";
const script = JSON.parse(process.env.STUB_LIFE_SCRIPT ?? "[]");
let next = 0;

globalThis.fetch = async (input, init) => {
  const url = typeof input === "string" ? input : input instanceof URL ? input.href : input.url;
  if (!url.startsWith("https://api.deepseek.com")) return real(input, init);
  let body = {};
  try {
    body = JSON.parse(String(init?.body ?? "{}"));
  } catch {
    // a body that is not JSON is logged as empty
  }
  if (logFile !== "") {
    const tools = (body.tools ?? []).map((t) => t.function?.name);
    const find = (body.tools ?? []).find((t) => t.function?.name === "find_tool")?.function?.description ?? "";
    appendFileSync(logFile, `${JSON.stringify({ tools, find, prompt: JSON.stringify(body.messages ?? []) })}\n`);
  }
  const step = script[next++] ?? { text: "done" };
  const message = step.tool
    ? { role: "assistant", content: "", tool_calls: [{ id: `call_${next}`, type: "function", function: { name: step.tool, arguments: JSON.stringify(step.args ?? {}) } }] }
    : { role: "assistant", content: step.text };
  return new Response(
    JSON.stringify({
      choices: [{ message, finish_reason: step.tool ? "tool_calls" : "stop" }],
      usage: { prompt_tokens: 120, completion_tokens: 4, prompt_cache_hit_tokens: 0, prompt_cache_miss_tokens: 120 },
    }),
    { status: 200, headers: { "content-type": "application/json" } },
  );
};
