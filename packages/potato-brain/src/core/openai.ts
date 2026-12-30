import { USER_AGENT } from "../version.ts";
import type { ChatRequest, ChatResult, Msg, Provider, ToolCall, Usage } from "../types.ts";
import { estimateTokens } from "./budget.ts";
import { modelSeesImages } from "./models.ts";
import { CONTEXT_TOO_LONG_REASON, CodedError, codeForStatus } from "./errors.ts";

export interface OpenAIOptions {
  apiKey: string;
  /** e.g. https://api.deepseek.com or https://opencode.ai/inference/go/openai/v1 */
  baseUrl: string;
  model: string;
  name?: string;
  headers?: Record<string, string>;
  /**
   * "auto" sends nothing and lets the server decide (DeepSeek enables thinking
   * by default). Only providers known to accept the field are given a value.
   */
  thinking?: "auto" | "enabled" | "disabled";
  /** low | high | max — DeepSeek maps medium/xhigh/ultra itself */
  reasoningEffort?: string;
  /** Another model on the same key and base URL, tried when this one stalls or is down. "" or the main model: none. */
  fallbackModel?: string;
  /** No chunk of the reply for this long (ms) means the model is not answering. Default 60 s. */
  stallMs?: number;
}

/** The reason of a model that stopped sending: retried once, then the backup model. */
export const STALL_REASON = "model stalled";
const DEFAULT_STALL_MS = 60_000;
/** After a switch to the backup model, the next calls stay on it this long (a turn has many rounds). */
const BACKUP_STICKY_MS = 5 * 60_000;

interface UsageShape {
  prompt_tokens?: number;
  completion_tokens?: number;
  prompt_cache_hit_tokens?: number;
  prompt_cache_miss_tokens?: number;
  prompt_tokens_details?: { cached_tokens?: number };
}

function promptTokensOf(messages: Msg[]): number {
  return messages.reduce((n, m) => n + estimateTokens(m.content), 0);
}

function toWire(msg: Msg, userImages: boolean): Record<string, unknown> {
  const wire: Record<string, unknown> = { role: msg.role, content: msg.content };
  // The pictures a person attached ride on their own message, for a model that can see.
  if (userImages && msg.role === "user" && msg.images && msg.images.length > 0) {
    wire["content"] = [
      { type: "text", text: msg.content },
      ...msg.images.map((p) => ({ type: "image_url", image_url: { url: `data:${p.mimeType};base64,${p.data}` } })),
    ];
  }
  if (msg.toolCalls && msg.toolCalls.length > 0) {
    wire["tool_calls"] = msg.toolCalls.map((call) => ({
      id: call.id,
      type: "function",
      function: { name: call.name, arguments: call.arguments },
    }));
  }
  if (msg.toolCallId) wire["tool_call_id"] = msg.toolCallId;
  // DeepSeek: with `tools` in the request, prior reasoning must come back
  // verbatim or the API rejects the whole round.
  if (msg.reasoning && msg.role === "assistant") wire["reasoning_content"] = msg.reasoning;
  return wire;
}

/**
 * The messages as the endpoint takes them. A tool message cannot hold a picture, so the pictures of a run of
 * tool messages follow it as one user message (the usual way to show a model a screenshot a tool took).
 */
export function toWireAll(messages: Msg[], userImages: boolean = true): Array<Record<string, unknown>> {
  const out: Array<Record<string, unknown>> = [];
  let pictures: Array<{ mimeType: string; data: string }> = [];
  const flush = (): void => {
    if (pictures.length === 0) return;
    out.push({
      role: "user",
      content: [
        { type: "text", text: "The picture from the tool result above:" },
        ...pictures.map((p) => ({ type: "image_url", image_url: { url: `data:${p.mimeType};base64,${p.data}` } })),
      ],
    });
    pictures = [];
  };
  for (const msg of messages) {
    if (msg.role !== "tool") flush();
    out.push(toWire(msg, userImages));
    if (msg.role === "tool" && msg.images) pictures.push(...msg.images);
  }
  flush();
  return out;
}

interface WireToolCall {
  id?: unknown;
  function?: { name?: unknown; arguments?: unknown };
}

function parseToolCalls(raw: unknown): ToolCall[] {
  if (!Array.isArray(raw)) return [];
  const calls: ToolCall[] = [];
  for (const item of raw as WireToolCall[]) {
    const name = typeof item?.function?.name === "string" ? item.function.name : "";
    if (name === "") continue;
    calls.push({
      id: typeof item.id === "string" ? item.id : `call-${calls.length}`,
      name,
      arguments:
        typeof item.function?.arguments === "string" ? item.function.arguments : "{}",
    });
  }
  return calls;
}

function xmlText(value: string): string {
  return value
    .replaceAll("&lt;", "<")
    .replaceAll("&gt;", ">")
    .replaceAll("&quot;", '"')
    .replaceAll("&apos;", "'")
    .replaceAll("&amp;", "&");
}

/**
 * DSML markers: one or two pipes on each side of DSML, ASCII `|` or fullwidth `\uFF5C` (the fullwidth ones are
 * turned into `|` before matching), with optional spaces around and inside the bars. Written with
 * String.raw so the backslashes stay literal in the regex source.
 */
const DSML_BAR = String.raw`\|{1,2}\s*DSML\s*\|{1,2}`;
const DSML_BLOCK_NAME = String.raw`(?:function_calls|calls)`;
/** Group 1: the body of a calls block. Group 2: its closing tag, or "" when the reply ends before it. */
const DSML_BLOCK = new RegExp(
  String.raw`<\s*${DSML_BAR}\s*${DSML_BLOCK_NAME}\s*>([\s\S]*?)(<\/\s*${DSML_BAR}\s*${DSML_BLOCK_NAME}\s*>|$)`,
  "g",
);
const DSML_INVOKE = new RegExp(
  String.raw`<\s*${DSML_BAR}\s*invoke\s+name\s*=\s*"([^"]+)"\s*>([\s\S]*?)<\/\s*${DSML_BAR}\s*invoke\s*>`,
  "g",
);
const DSML_PARAMETER = new RegExp(
  String.raw`<\s*${DSML_BAR}\s*parameter\s+name\s*=\s*"([^"]+)"(?:\s+string\s*=\s*"(true|false)")?\s*>([\s\S]*?)<\/\s*${DSML_BAR}\s*parameter\s*>`,
  "g",
);

/** Reads the invoke elements of one closed calls block into `calls`, in order. */
function readDsmlCalls(body: string, calls: ToolCall[]): void {
  for (const call of body.matchAll(DSML_INVOKE)) {
    const name = xmlText(call[1] ?? "").trim();
    if (name === "") continue;
    const args: Record<string, unknown> = {};
    for (const p of (call[2] ?? "").matchAll(DSML_PARAMETER)) {
      const key = xmlText(p[1] ?? "").trim();
      if (key === "") continue;
      const value = xmlText(p[3] ?? "");
      if (p[2] === "false") {
        try {
          args[key] = JSON.parse(value.trim());
        } catch {
          args[key] = value;
        }
      } else {
        args[key] = value;
      }
    }
    calls.push({ id: `dsml-${calls.length}`, name, arguments: JSON.stringify(args) });
  }
}

/**
 * Some models (DeepSeek's newer chat templates) print a tool call into `content` instead of the OpenAI
 * `tool_calls` field, in a DSML `calls` (or `function_calls`) block. This reads every closed block so such
 * calls still run, and returns the text with the blocks taken out. A block the reply cut off is taken out
 * too, but none of its calls run. Text with no block, or only closed blocks with no calls, comes back unchanged.
 */
export function parseTextToolCalls(raw: string): { text: string; calls: ToolCall[] } {
  const text = raw.replaceAll("\uFF5C", "|");
  const calls: ToolCall[] = [];
  let visible = "";
  let last = 0;
  let cutOff = false;
  for (const block of text.matchAll(DSML_BLOCK)) {
    const at = block.index ?? 0;
    visible += raw.slice(last, at);
    last = at + block[0].length;
    if ((block[2] ?? "") === "") {
      cutOff = true;
      continue;
    }
    readDsmlCalls(block[1] ?? "", calls);
  }
  if (calls.length === 0 && !cutOff) return { text: raw, calls: [] };
  visible += raw.slice(last);
  return { text: visible.trim(), calls };
}

type Attempt = { ok: true; result: ChatResult } | { ok: false; reason: string; usage: Usage; cut?: ChatResult };

/** The room a retry gets after an empty or cut-off reply: four times the budget, between these bounds. */
const MIN_RETRY_TOKENS = 4000;
const MAX_RETRY_TOKENS = 16000;

/** Whether an error reply says the prompt does not fit the model's window. Reads a little of the body; keeps none of it. */
async function bodyMeansTooLong(res: Response): Promise<boolean> {
  try {
    const text = (await res.text()).slice(0, 4000);
    return /context[_ ]length|context window|maximum context|too many tokens|prompt is too long|input.{0,20}too long|exceeds? the (?:model|maximum)|reduce the length/i.test(text);
  } catch {
    return false;
  }
}

/** A server fault or an unreadable reply is worth one more try; 4xx (401, 402, 403, 429 too) and a lost network are not. */
function retryable(err: CodedError): boolean {
  if (err.status !== undefined) return err.status >= 500;
  // Not a stall: asking the same silent model again only doubles the wait (the backup and the loop's retries follow).
  return err.reason === "unreadable reply";
}

interface Message {
  content?: string;
  reasoning_content?: string;
  tool_calls?: unknown;
}
interface Completion {
  choices?: Array<{ message?: Message; finish_reason?: string }>;
  usage?: UsageShape;
}
interface StreamChunk {
  usage?: UsageShape;
  error?: unknown;
  choices?: Array<{
    finish_reason?: string | null;
    delta?: {
      content?: string | null;
      reasoning_content?: string | null;
      tool_calls?: Array<{ index?: number; id?: string; function?: { name?: string; arguments?: string } }>;
    };
  }>;
}

/**
 * Reads a server-sent-events reply into the same shape a plain JSON reply has, so everything after it is one path.
 * `onChunk` runs at every read (the stall timer); `onText` gets the content so far. Throws "unreadable reply" when
 * the stream carries an error or ends without a finish.
 */
async function readStream(body: ReadableStream<Uint8Array>, onChunk: () => void, onText: (soFar: string) => void): Promise<Completion> {
  const reader = body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  let content = "";
  let reasoning = "";
  let finish: string | undefined;
  let usage: UsageShape | undefined;
  let done = false;
  const calls: Array<{ id?: string; name: string; args: string } | undefined> = [];
  const unreadable = (): CodedError => new CodedError("PROVIDER_DOWN", "unreadable reply", undefined, "unreadable reply");

  const line = (raw: string): void => {
    const text = raw.trim();
    if (!text.startsWith("data:")) return;
    const payload = text.slice(5).trim();
    if (payload === "[DONE]") {
      done = true;
      return;
    }
    let chunk: StreamChunk;
    try {
      chunk = JSON.parse(payload) as StreamChunk;
    } catch {
      throw unreadable();
    }
    if (chunk.error) throw unreadable();
    if (chunk.usage) usage = chunk.usage;
    const choice = chunk.choices?.[0];
    if (!choice) return;
    if (typeof choice.finish_reason === "string") finish = choice.finish_reason;
    const delta = choice.delta;
    if (!delta) return;
    if (typeof delta.reasoning_content === "string") reasoning += delta.reasoning_content;
    if (typeof delta.content === "string" && delta.content !== "") {
      content += delta.content;
      onText(content);
    }
    for (const part of delta.tool_calls ?? []) {
      const at = typeof part.index === "number" ? part.index : Math.max(0, calls.length - 1);
      const call = (calls[at] ??= { name: "", args: "" });
      if (typeof part.id === "string" && part.id !== "") call.id = part.id;
      if (typeof part.function?.name === "string") call.name += part.function.name;
      if (typeof part.function?.arguments === "string") call.args += part.function.arguments;
    }
  };

  for (;;) {
    const { value, done: end } = await reader.read();
    onChunk();
    if (value) buffer += decoder.decode(value, { stream: true });
    const lines = buffer.split("\n");
    buffer = lines.pop() ?? "";
    for (const l of lines) line(l);
    if (end || done) break;
  }
  buffer += decoder.decode();
  if (buffer !== "") line(buffer);
  void reader.cancel().catch(() => {});
  if (finish === undefined && !done) throw unreadable();
  const tool_calls = calls.flatMap((c) => (c ? [{ ...(c.id ? { id: c.id } : {}), function: { name: c.name, arguments: c.args } }] : []));
  return {
    choices: [
      {
        message: { content, ...(reasoning === "" ? {} : { reasoning_content: reasoning }), ...(tool_calls.length > 0 ? { tool_calls } : {}) },
        ...(finish === undefined ? {} : { finish_reason: finish }),
      },
    ],
    ...(usage ? { usage } : {}),
  };
}

function safeFinish(raw: unknown): string {
  return typeof raw === "string" && /^[\w-]{1,24}$/.test(raw) ? raw : "unknown";
}

function addUsage(a: Usage, b: Usage): Usage {
  return {
    promptTokens: a.promptTokens + b.promptTokens,
    completionTokens: a.completionTokens + b.completionTokens,
    cacheHitTokens: a.cacheHitTokens + b.cacheHitTokens,
    cacheMissTokens: a.cacheMissTokens + b.cacheMissTokens,
  };
}

function usageOf(u: UsageShape, messages: Msg[], text: string): Usage {
  const promptTokens = u.prompt_tokens ?? promptTokensOf(messages);
  const reported = u.prompt_cache_hit_tokens ?? u.prompt_tokens_details?.cached_tokens ?? 0;
  const hit = Math.max(0, Math.min(reported, promptTokens));
  const miss = u.prompt_cache_miss_tokens ?? Math.max(0, promptTokens - hit);
  return { promptTokens, completionTokens: u.completion_tokens ?? estimateTokens(text), cacheHitTokens: hit, cacheMissTokens: miss };
}

/** Wait, but end at once when Stop is pressed. */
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

/**
 * Any OpenAI-compatible chat completions endpoint: DeepSeek, OpenCode Go,
 * OpenRouter, vLLM, llama.cpp. One implementation, no SDK.
 */
export class OpenAICompatProvider implements Provider {
  readonly name: string;
  get modelName(): string {
    return this.defaultModel;
  }
  private apiKey: string;
  private baseUrl: string;
  private defaultModel: string;
  private extraHeaders: Record<string, string>;
  private thinking: "auto" | "enabled" | "disabled";
  private reasoningEffort: string;
  private fallbackModel: string;
  /** Until this time (ms) every call goes to the backup model: the main one just failed. */
  private backupUntil = 0;
  /** For tests: act as if the main model just failed. */
  backupUntilForTest(at: number): void {
    this.backupUntil = at;
  }
  /** A new turn tries the main model first (the backup keeps only the rounds of the turn that needed it). */
  startTurn(): void {
    this.backupUntil = 0;
  }

  /** A field so tests can shorten it. */
  stallMs: number;

  constructor(opts: OpenAIOptions) {
    this.name = opts.name ?? "openai-compatible";
    this.apiKey = opts.apiKey;
    this.baseUrl = opts.baseUrl.replace(/\/+$/, "");
    this.defaultModel = opts.model;
    this.extraHeaders = opts.headers ?? {};
    this.thinking = opts.thinking ?? "auto";
    this.reasoningEffort = (opts.reasoningEffort ?? "").trim().toLowerCase();
    const backup = (opts.fallbackModel ?? "").trim();
    this.fallbackModel = backup === opts.model ? "" : backup;
    this.stallMs = opts.stallMs ?? DEFAULT_STALL_MS;
  }

  /** Retry pause for a 5xx or unreadable reply. A field so tests can shorten it. */
  retryDelayMs = 1000;

  /**
   * The main model, with the backup model behind it: when the main one stalls or is down (after its own retry),
   * the same request goes to the backup on the same key. Auth and limit errors never switch (same key, same balance).
   * After a switch the backup keeps the next calls for a while, so every round of a turn does not wait out a stall.
   */
  async chat(req: ChatRequest): Promise<ChatResult> {
    const main = req.model ?? this.defaultModel;
    const backup = this.fallbackModel;
    if (backup === "" || backup === main) return this.chatOn(req, main);
    if (Date.now() < this.backupUntil) {
      try {
        return await this.chatOn(req, backup);
      } catch (err) {
        // The backup is down too: the main model may be back, so ask it before giving up.
        if (!(err instanceof CodedError) || err.code !== "PROVIDER_DOWN" || req.signal?.aborted) throw err;
        this.backupUntil = 0;
        return this.chatOn(req, main);
      }
    }
    try {
      return await this.chatOn(req, main);
    } catch (err) {
      if (!(err instanceof CodedError) || err.code !== "PROVIDER_DOWN" || req.signal?.aborted) throw err;
      try {
        const res = await this.chatOn(req, backup);
        // Lands in the bot's log: a reply written by another model must never be a silent swap.
        console.error(`[provider] fell back from ${main} to ${backup}: ${err.reason ?? "model down"}`);
        this.backupUntil = Date.now() + BACKUP_STICKY_MS;
        return res;
      } catch {
        throw err;
      }
    }
  }

  private async chatOn(req: ChatRequest, model: string): Promise<ChatResult> {
    const budget = req.maxTokens ?? 400;

    let first: Attempt;
    try {
      first = await this.attempt(req, model, budget, false);
    } catch (err) {
      if (!(err instanceof CodedError) || !retryable(err)) throw err;
      await pause(this.retryDelayMs, req.signal);
      const again = await this.attempt(req, model, budget, false);
      if (again.ok) return again.result;
      throw new CodedError("PROVIDER_DOWN", `${this.name}/${model}: ${again.reason}`, undefined, again.reason);
    }
    if (first.ok) return first.result;
    // Empty or cut off: the budget went on thinking, or the tool call hit the limit. Once more, with room.
    const bigger = Math.min(MAX_RETRY_TOKENS, Math.max(MIN_RETRY_TOKENS, budget * 4));
    const second = await this.attempt(req, model, bigger, true);
    if (second.ok) return { ...second.result, usage: addUsage(first.usage, second.result.usage) };
    // Cut off even with room: the loop hears of it (cutOff) and tells the model to write smaller pieces. Nothing runs.
    if (second.cut) return { ...second.cut, usage: addUsage(first.usage, second.cut.usage) };
    throw new CodedError("PROVIDER_DOWN", `${this.name}/${model}: ${second.reason}`, undefined, second.reason);
  }

  private async attempt(req: ChatRequest, model: string, maxTokens: number, retry: boolean): Promise<Attempt> {
    // A stall timer, not a total cap: it restarts at every chunk, so a long answer that keeps coming is never cut.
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
    const thinking = this.thinking === "auto" && req.noThinking && this.name === "deepseek" ? "disabled" : this.thinking;
    // A new try starts the text over.
    req.onDelta?.("");
    let hidden = false;
    const stallError = (): CodedError => new CodedError("PROVIDER_DOWN", `${this.name}: ${STALL_REASON}`, undefined, STALL_REASON);

    let res: Response;
    try {
      arm();
      res = await fetch(`${this.baseUrl}/chat/completions`, {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          Authorization: `Bearer ${this.apiKey}`,
          "User-Agent": USER_AGENT,
          ...this.extraHeaders,
          // Go: one stable session per conversation (routing and prompt caching), not one per brain process.
          ...("x-opencode-session" in this.extraHeaders && req.meta?.session ? { "x-opencode-session": req.meta.session } : {}),
        },
        body: JSON.stringify({
          model,
          messages: toWireAll(req.messages, modelSeesImages(model)),
          ...(req.tools && req.tools.length > 0
            ? {
                tools: req.tools.map((tool) => ({
                  type: "function",
                  function: {
                    name: tool.name,
                    description: tool.description,
                    parameters: tool.parameters,
                  },
                })),
              }
            : {}),
          temperature: req.temperature ?? 1.0,
          max_tokens: maxTokens,
          // On the larger retry, thinking goes off, but only where the provider is known to take the field.
          ...(thinking === "auto" ? {} : { thinking: { type: retry ? "disabled" : thinking } }),
          ...(this.reasoningEffort === "" || this.reasoningEffort === "auto"
            ? {}
            : { reasoning_effort: this.reasoningEffort }),
          stream: true,
          stream_options: { include_usage: true },
        }),
        signal: stop.signal,
      });
    } catch {
      finish();
      if (stalled) throw stallError();
      // the cause can carry the url or headers; the code is all that leaves
      throw new CodedError("NETWORK", `${this.name}: network error`, undefined, "network error");
    }

    if (!res.ok) {
      finish();
      // The body is never read: it can echo the request or the account.
      // Only a 400/413 body is looked at, for the one question "was the request too long?"; none of it is kept or passed on.
      if ((res.status === 400 || res.status === 413) && (await bodyMeansTooLong(res))) {
        throw new CodedError(codeForStatus(res.status), `${this.name} ${res.status}`, res.status, CONTEXT_TOO_LONG_REASON);
      }
      void res.body?.cancel().catch(() => {});
      throw new CodedError(codeForStatus(res.status), `${this.name} ${res.status}`, res.status, `http ${res.status}`);
    }

    let data: Completion;
    try {
      arm();
      if ((res.headers.get("content-type") ?? "").includes("text/event-stream") && res.body) {
        data = await readStream(res.body, arm, (soFar) => {
          // A tool call printed as text is never shown.
          if (soFar.includes("DSML")) hidden = true;
          if (!hidden) req.onDelta?.(soFar);
        });
      } else {
        data = (await res.json()) as Completion;
      }
    } catch (err) {
      if (stalled) throw stallError();
      if (req.signal?.aborted) throw new CodedError("NETWORK", `${this.name}: network error`, undefined, "network error");
      if (err instanceof CodedError) throw err;
      throw new CodedError("PROVIDER_DOWN", `${this.name}: unreadable reply`, undefined, "unreadable reply");
    } finally {
      finish();
    }

    const choice = data.choices?.[0];
    let text = choice?.message?.content ?? "";
    let toolCalls = parseToolCalls(choice?.message?.tool_calls);
    // Some DeepSeek builds print the call in the text; read it so the turn still works.
    if (text.includes("DSML")) {
      // Also takes out a block the reply cut off (no calls from it), so its markup is never shown.
      const printed = parseTextToolCalls(text);
      if (toolCalls.length === 0) toolCalls = printed.calls;
      text = printed.text;
    }
    const reasoning = choice?.message?.reasoning_content ?? "";

    const finishReason = safeFinish(choice?.finish_reason);
    const u = data.usage ?? {};
    const empty = text.trim() === "" && toolCalls.length === 0;
    // A tool call stopped by the limit has cut-off arguments: it is never passed on.
    const cutOff = toolCalls.length > 0 && finishReason === "length";
    if (empty || cutOff) {
      const reason = empty ? `empty reply finish=${finishReason}` : "tool call cut off finish=length";
      const spent = usageOf(u, req.messages, text);
      const cut: ChatResult | undefined = cutOff
        ? { text, usage: spent, model, toolCalls, cutOff: true, ...(reasoning === "" ? {} : { reasoning }) }
        : undefined;
      return { ok: false, reason, usage: spent, ...(cut ? { cut } : {}) };
    }
    const usage = usageOf(u, req.messages, text);

    return {
      ok: true,
      result: {
        text,
        usage,
        model,
        toolCalls: toolCalls.length > 0 ? toolCalls : undefined,
        reasoning: reasoning === "" ? undefined : reasoning,
      },
    };
  }
}
