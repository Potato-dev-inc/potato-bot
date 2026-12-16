import { USER_AGENT } from "../version.ts";
import type { ChatRequest, ChatResult, Msg, Provider, ToolCall, Usage } from "../types.ts";
import { estimateTokens } from "./budget.ts";
import { CONTEXT_TOO_LONG_REASON, CodedError, codeForStatus } from "./errors.ts";

/** The Anthropic Messages API, streamed, with tool use. One implementation, no SDK (like openai.ts). */
export interface AnthropicOptions {
  apiKey: string;
  model: string;
  /** default https://api.anthropic.com (tests point it at a local server) */
  baseUrl?: string;
  /** No chunk of the reply for this long (ms) means the model is not answering. Default 60 s. */
  stallMs?: number;
}

const DEFAULT_BASE = "https://api.anthropic.com";
const DEFAULT_STALL_MS = 60_000;
const MIN_MAX_TOKENS = 4000;
const MAX_MAX_TOKENS = 16000;
/** Marks `Msg.reasoning` as the thinking blocks of this provider (a JSON list), so they can be sent back as they came. */
const THINKING_MARK = "anthropic-thinking:";

type Block = Record<string, unknown>;

/** Tool ids must match [a-zA-Z0-9_-]+; an id made by another provider (a backup brain mid-run) is cleaned the same way on both sides. */
function safeId(id: string): string {
  const clean = id.replace(/[^a-zA-Z0-9_-]/g, "_");
  return clean === "" ? "call_0" : clean;
}

function parseArgs(raw: string): Record<string, unknown> {
  try {
    const value: unknown = JSON.parse(raw);
    return value !== null && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

function imageBlock(p: { mimeType: string; data: string }): Block {
  return { type: "image", source: { type: "base64", media_type: p.mimeType, data: p.data } };
}

function thinkingBlocks(msg: Msg): Block[] {
  if (!msg.reasoning?.startsWith(THINKING_MARK)) return [];
  try {
    const list: unknown = JSON.parse(msg.reasoning.slice(THINKING_MARK.length));
    return Array.isArray(list) ? (list as Block[]) : [];
  } catch {
    return [];
  }
}

/** The system text, and the rest as the API takes it: tool results ride in user messages, a run of them in one. */
export function toWire(messages: Msg[], keepThinking: boolean): { system: string; messages: Array<{ role: "user" | "assistant"; content: Block[] }> } {
  const system: string[] = [];
  const out: Array<{ role: "user" | "assistant"; content: Block[] }> = [];
  for (const msg of messages) {
    if (msg.role === "system") {
      if (msg.content.trim() !== "") system.push(msg.content);
    } else if (msg.role === "user") {
      out.push({ role: "user", content: [{ type: "text", text: msg.content === "" ? "(empty)" : msg.content }, ...(msg.images ?? []).map(imageBlock)] });
    } else if (msg.role === "assistant") {
      const content: Block[] = keepThinking ? thinkingBlocks(msg) : [];
      if (msg.content.trim() !== "") content.push({ type: "text", text: msg.content });
      for (const call of msg.toolCalls ?? []) content.push({ type: "tool_use", id: safeId(call.id), name: call.name, input: parseArgs(call.arguments) });
      if (content.length === 0) content.push({ type: "text", text: "(no reply)" });
      out.push({ role: "assistant", content });
    } else {
      const result: Block = {
        type: "tool_result",
        tool_use_id: safeId(msg.toolCallId ?? ""),
        content: [{ type: "text", text: msg.content === "" ? "(no output)" : msg.content }, ...(msg.images ?? []).map(imageBlock)],
      };
      const last = out[out.length - 1];
      if (last?.role === "user" && last.content.every((b) => b["type"] === "tool_result")) last.content.push(result);
      else out.push({ role: "user", content: [result] });
    }
  }
  return { system: system.join("\n\n"), messages: out };
}

interface UsageShape {
  input_tokens?: number;
  output_tokens?: number;
  cache_read_input_tokens?: number;
  cache_creation_input_tokens?: number;
}

interface Reply {
  text: string;
  calls: ToolCall[];
  thinking: Block[];
  stop: string;
  usage: UsageShape;
}

function safeStop(raw: unknown): string {
  return typeof raw === "string" && /^[\w-]{1,24}$/.test(raw) ? raw : "unknown";
}

/** Reads the event stream into one reply. `onChunk` runs at every read (the stall timer); `onText` gets the text so far. */
async function readStream(body: ReadableStream<Uint8Array>, onChunk: () => void, onText: (soFar: string) => void): Promise<Reply> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  const reply: Reply = { text: "", calls: [], thinking: [], stop: "", usage: {} };
  const blocks = new Map<number, { type: string; id?: string; name?: string; json: string; thinking: string; signature: string; data?: string }>();
  let ended = false;
  const unreadable = (): CodedError => new CodedError("PROVIDER_DOWN", "unreadable reply", undefined, "unreadable reply");

  const line = (raw: string): void => {
    const text = raw.trim();
    if (!text.startsWith("data:")) return;
    let ev: Record<string, unknown>;
    try {
      ev = JSON.parse(text.slice(5).trim()) as Record<string, unknown>;
    } catch {
      throw unreadable();
    }
    const type = ev["type"];
    if (type === "error") throw unreadable();
    if (type === "message_start") {
      const usage = (ev["message"] as { usage?: UsageShape } | undefined)?.usage;
      if (usage) reply.usage = { ...reply.usage, ...usage };
    } else if (type === "content_block_start") {
      const block = ev["content_block"] as Record<string, unknown> | undefined;
      const index = typeof ev["index"] === "number" ? ev["index"] : blocks.size;
      if (!block) return;
      blocks.set(index, {
        type: String(block["type"]),
        ...(typeof block["id"] === "string" ? { id: block["id"] } : {}),
        ...(typeof block["name"] === "string" ? { name: block["name"] } : {}),
        json: "",
        thinking: typeof block["thinking"] === "string" ? block["thinking"] : "",
        signature: typeof block["signature"] === "string" ? block["signature"] : "",
        ...(typeof block["data"] === "string" ? { data: block["data"] } : {}),
      });
    } else if (type === "content_block_delta") {
      const index = typeof ev["index"] === "number" ? ev["index"] : -1;
      const block = blocks.get(index);
      const delta = ev["delta"] as Record<string, unknown> | undefined;
      if (!block || !delta) return;
      if (delta["type"] === "text_delta" && typeof delta["text"] === "string") {
        reply.text += delta["text"];
        onText(reply.text);
      } else if (delta["type"] === "input_json_delta" && typeof delta["partial_json"] === "string") block.json += delta["partial_json"];
      else if (delta["type"] === "thinking_delta" && typeof delta["thinking"] === "string") block.thinking += delta["thinking"];
      else if (delta["type"] === "signature_delta" && typeof delta["signature"] === "string") block.signature += delta["signature"];
    } else if (type === "message_delta") {
      const delta = ev["delta"] as { stop_reason?: unknown } | undefined;
      if (delta?.stop_reason) reply.stop = safeStop(delta.stop_reason);
      const usage = ev["usage"] as UsageShape | undefined;
      if (usage) reply.usage = { ...reply.usage, ...usage };
    } else if (type === "message_stop") {
      ended = true;
    }
  };

  for (;;) {
    const { value, done } = await reader.read();
    onChunk();
    if (value) buffer += decoder.decode(value, { stream: true });
    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";
    for (const l of lines) line(l);
    if (done || ended) break;
  }
  buffer += decoder.decode();
  if (buffer !== "") line(buffer);
  void reader.cancel().catch(() => {});
  if (!ended && reply.stop === "") throw unreadable();

  for (const [, block] of [...blocks.entries()].sort((a, b) => a[0] - b[0])) {
    if (block.type === "tool_use" && block.name) reply.calls.push({ id: block.id ?? `call-${reply.calls.length}`, name: block.name, arguments: block.json === "" ? "{}" : block.json });
    else if (block.type === "thinking") reply.thinking.push({ type: "thinking", thinking: block.thinking, signature: block.signature });
    else if (block.type === "redacted_thinking" && block.data !== undefined) reply.thinking.push({ type: "redacted_thinking", data: block.data });
  }
  return reply;
}

function usageOf(u: UsageShape, messages: Msg[], text: string): Usage {
  const hit = u.cache_read_input_tokens ?? 0;
  // A cache write is billed a little above a plain input token; it is counted as a plain one here.
  const miss = (u.input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0);
  const known = hit + miss > 0;
  const promptTokens = known ? hit + miss : messages.reduce((n, m) => n + estimateTokens(m.content), 0);
  return { promptTokens, completionTokens: u.output_tokens ?? estimateTokens(text), cacheHitTokens: hit, cacheMissTokens: known ? miss : promptTokens };
}

/** Whether a 400 body says the request did not fit the window or the account has no credit. Reads a little; keeps none of it. */
async function badRequestKind(res: Response): Promise<"too long" | "no credit" | "other"> {
  try {
    const text = (await res.text()).slice(0, 4000);
    if (/credit balance|billing/i.test(text)) return "no credit";
    if (/prompt is too long|context window|too many tokens|exceeds? the (?:model|maximum)/i.test(text)) return "too long";
  } catch {
    // unreadable: treated as any other
  }
  return "other";
}

function pause(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    const stopped = (): CodedError => new CodedError("NETWORK", "stopped", undefined, "stopped");
    if (signal?.aborted) return reject(stopped());
    const onAbort = (): void => {
      clearTimeout(timer);
      reject(stopped());
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", onAbort);
      resolve();
    }, ms);
    signal?.addEventListener("abort", onAbort, { once: true });
  });
}

export class AnthropicProvider implements Provider {
  readonly name = "anthropic";
  private apiKey: string;
  private baseUrl: string;
  private defaultModel: string;
  stallMs: number;
  /** Retry pause for a 5xx or unreadable reply. A field so tests can shorten it. */
  retryDelayMs = 1000;

  constructor(opts: AnthropicOptions) {
    this.apiKey = opts.apiKey;
    this.baseUrl = (opts.baseUrl ?? DEFAULT_BASE).replace(/\/+$/, "");
    this.defaultModel = opts.model;
    this.stallMs = opts.stallMs ?? DEFAULT_STALL_MS;
  }

  get modelName(): string {
    return this.defaultModel;
  }

  async chat(req: ChatRequest): Promise<ChatResult> {
    const model = req.model ?? this.defaultModel;
    const budget = Math.min(MAX_MAX_TOKENS, Math.max(MIN_MAX_TOKENS, req.maxTokens ?? 400));
    let keepThinking = true;
    let retried = false;
    let tokens = budget;
    for (;;) {
      try {
        const reply = await this.attempt(req, model, tokens, keepThinking);
        if (reply.stop === "refusal") throw new CodedError("INTERNAL", "anthropic refusal", undefined, "refusal");
        const empty = reply.text.trim() === "" && reply.calls.length === 0;
        const cutOff = reply.calls.length > 0 && reply.stop === "max_tokens";
        if (empty && !retried) {
          // Everything went on thinking: once more with room.
          retried = true;
          tokens = MAX_MAX_TOKENS;
          continue;
        }
        if (empty) throw new CodedError("PROVIDER_DOWN", `anthropic/${model}: empty reply finish=${reply.stop}`, undefined, `empty reply finish=${reply.stop}`);
        return {
          text: reply.text,
          usage: usageOf(reply.usage, req.messages, reply.text),
          model,
          ...(reply.calls.length > 0 ? { toolCalls: reply.calls } : {}),
          ...(cutOff ? { cutOff: true } : {}),
          ...(reply.thinking.length > 0 ? { reasoning: THINKING_MARK + JSON.stringify(reply.thinking) } : {}),
        };
      } catch (err) {
        if (!(err instanceof CodedError) || req.signal?.aborted) throw err;
        // A 400 after thinking blocks were sent back may be the history check: once more without them.
        if (err.status === 400 && keepThinking && req.messages.some((m) => m.reasoning?.startsWith(THINKING_MARK))) {
          keepThinking = false;
          continue;
        }
        const again = (err.status !== undefined ? err.status >= 500 : err.reason === "unreadable reply" || err.reason === "model stalled") && !retried;
        if (!again) throw err;
        retried = true;
        await pause(this.retryDelayMs, req.signal);
      }
    }
  }

  private async attempt(req: ChatRequest, model: string, maxTokens: number, keepThinking: boolean): Promise<Reply> {
    // A stall timer, not a total cap: it restarts at every chunk.
    const stop = new AbortController();
    let stalled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const arm = (): void => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        stalled = true;
        stop.abort();
      }, this.stallMs);
    };
    const onStop = (): void => stop.abort();
    if (req.signal?.aborted) stop.abort();
    else req.signal?.addEventListener("abort", onStop, { once: true });
    const finish = (): void => {
      clearTimeout(timer);
      req.signal?.removeEventListener("abort", onStop);
    };
    const stallError = (): CodedError => new CodedError("PROVIDER_DOWN", "anthropic: model stalled", undefined, "model stalled");
    req.onDelta?.("");
    const wire = toWire(req.messages, keepThinking);
    const tools = (req.tools ?? []).map((tool) => ({
      name: tool.name,
      description: tool.description,
      input_schema: { type: "object", ...tool.parameters },
    }));

    let res: Response;
    try {
      arm();
      res = await fetch(`${this.baseUrl}/v1/messages`, {
        method: "POST",
        headers: { "Content-Type": "application/json", "x-api-key": this.apiKey, "anthropic-version": "2023-06-01", "User-Agent": USER_AGENT },
        // No temperature, no thinking field and no forced tool choice: the newest models refuse each of them. Effort is the one dial.
        body: JSON.stringify({
          model,
          max_tokens: maxTokens,
          ...(wire.system === "" ? {} : { system: [{ type: "text", text: wire.system }] }),
          messages: wire.messages,
          ...(tools.length > 0 ? { tools } : {}),
          cache_control: { type: "ephemeral" },
          output_config: { effort: req.noThinking ? "low" : "medium" },
          stream: true,
        }),
        signal: stop.signal,
      });
    } catch {
      finish();
      if (stalled) throw stallError();
      throw new CodedError("NETWORK", "anthropic: network error", undefined, "network error");
    }

    if (!res.ok) {
      finish();
      if (res.status === 400) {
        const kind = await badRequestKind(res);
        if (kind === "no credit") throw new CodedError("PROVIDER_LIMIT", "anthropic 400", 400, "no credit");
        if (kind === "too long") throw new CodedError(codeForStatus(400), "anthropic 400", 400, CONTEXT_TOO_LONG_REASON);
      } else if (res.status === 413) {
        void res.body?.cancel().catch(() => {});
        throw new CodedError(codeForStatus(413), "anthropic 413", 413, CONTEXT_TOO_LONG_REASON);
      } else {
        void res.body?.cancel().catch(() => {});
      }
      // The body is never passed on: it can echo the request or the account.
      throw new CodedError(codeForStatus(res.status), `anthropic ${res.status}`, res.status, `http ${res.status}`);
    }

    try {
      arm();
      if (!res.body) throw new CodedError("PROVIDER_DOWN", "anthropic: unreadable reply", undefined, "unreadable reply");
      return await readStream(res.body, arm, (soFar) => req.onDelta?.(soFar));
    } catch (err) {
      if (stalled) throw stallError();
      if (req.signal?.aborted) throw new CodedError("NETWORK", "anthropic: network error", undefined, "network error");
      if (err instanceof CodedError) throw err;
      throw new CodedError("PROVIDER_DOWN", "anthropic: unreadable reply", undefined, "unreadable reply");
    } finally {
      finish();
    }
  }
}
