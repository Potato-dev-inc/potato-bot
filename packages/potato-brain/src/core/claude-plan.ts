import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { ChatRequest, ChatResult, Msg, Provider, ToolCall, ToolSpec, Usage } from "../types.ts";
import { estimateTokens } from "./budget.ts";
import { CodedError } from "./errors.ts";

/**
 * The person's own Claude plan, through their own `claude` program: one print-mode run per model call, no tools of its own, no settings,
 * no saved session. The brain never opens or copies the sign-in files: the program reads them itself. Its tool calls come back through a
 * JSON schema, so the brain's own tools (and their gates) are the only ones the model can reach.
 */
export interface ClaudePlanOptions {
  /** haiku | sonnet | opus (the program's own names; they follow the newest model of each) */
  model: string;
  /** the program: an absolute path found by the app, or just "claude" */
  command?: string;
  /** arguments put before the usual ones (a test runs `node script.mjs`) */
  commandArgs?: string[];
  /** ms for one call; default 4 minutes */
  timeoutMs?: number;
}

const SCHEMA = {
  type: "object",
  properties: {
    text: { type: "string" },
    tool_calls: {
      type: "array",
      items: { type: "object", properties: { name: { type: "string" }, arguments_json: { type: "string" } }, required: ["name", "arguments_json"] },
    },
  },
  required: ["text", "tool_calls"],
};

const RULES = [
  "You are the model behind a chat bot. The text below this line from the bot's owner describes who you are and what you may do: follow it.",
  "You have no tools of your own. Answer only through the JSON schema you were given:",
  '- "text" is what you say to the person (leave it empty when you only call a tool).',
  '- "tool_calls" lists the tools you want run, in order; each has "name" and "arguments_json" (the arguments as one JSON object written as a string). Use [] when you call none.',
  "When tool results appear in the conversation, continue from them. Call only the tools listed below.",
].join("\n");

/** The names the program is told; anything else becomes the program's default for that tier. */
const ALIASES = new Set(["haiku", "sonnet", "opus"]);

function transcript(messages: Msg[]): { system: string; prompt: string } {
  const system: string[] = [];
  const lines: string[] = [];
  const ids = new Map<string, string>();
  for (const m of messages) {
    if (m.role === "system") {
      if (m.content.trim() !== "") system.push(m.content);
    } else if (m.role === "user") {
      lines.push(`[User]\n${m.content}`);
    } else if (m.role === "assistant") {
      if (m.content.trim() !== "") lines.push(`[You said]\n${m.content}`);
      for (const call of m.toolCalls ?? []) {
        ids.set(call.id, call.name);
        lines.push(`[You called the tool ${call.name} (call ${call.id})]\n${call.arguments}`);
      }
    } else {
      lines.push(`[Tool result for call ${m.toolCallId ?? ""}${ids.has(m.toolCallId ?? "") ? ` (${ids.get(m.toolCallId ?? "")})` : ""}]\n${m.content}`);
    }
  }
  return { system: system.join("\n\n"), prompt: `${lines.join("\n\n")}\n\n[Now write your next turn as the JSON object.]` };
}

function toolSection(tools: ToolSpec[] | undefined): string {
  if (!tools || tools.length === 0) return "\n\nNo tools are offered this time: tool_calls must be [].";
  const rows = tools.map((t) => JSON.stringify({ name: t.name, description: t.description, parameters: t.parameters }));
  return `\n\nThe tools you may call (one per line):\n${rows.join("\n")}`;
}

/** The only variables the program gets: where to find itself and the person's own sign-in. Never a key, never the brain's token. */
function childEnv(): NodeJS.ProcessEnv {
  const keep = ["PATH", "Path", "SystemRoot", "WINDIR", "TEMP", "TMP", "HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "CLAUDE_CONFIG_DIR"];
  const env: NodeJS.ProcessEnv = {};
  for (const name of keep) {
    const value = process.env[name];
    if (value !== undefined && value !== "") env[name] = value;
  }
  return env;
}

interface PlanResult {
  is_error?: boolean;
  result?: unknown;
  api_error_status?: unknown;
  structured_output?: { text?: unknown; tool_calls?: unknown };
  usage?: { input_tokens?: number; output_tokens?: number; cache_read_input_tokens?: number; cache_creation_input_tokens?: number };
  modelUsage?: Record<string, unknown>;
}

function run(command: string, args: string[], input: string, cwd: string, timeoutMs: number, signal?: AbortSignal): Promise<string> {
  return new Promise((resolve, reject) => {
    const failed = (reason: string, code: CodedError["code"] = "PROVIDER_DOWN"): CodedError => new CodedError(code, `claude-plan: ${reason}`, undefined, reason);
    if (signal?.aborted) return reject(new CodedError("NETWORK", "claude-plan: stopped", undefined, "stopped"));
    const child = spawn(command, args, { cwd, env: childEnv(), stdio: ["pipe", "pipe", "ignore"], windowsHide: true });
    let out = "";
    let settled = false;
    const done = (fn: () => void): void => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      signal?.removeEventListener("abort", onAbort);
      fn();
    };
    const onAbort = (): void => {
      child.kill();
      done(() => reject(new CodedError("NETWORK", "claude-plan: stopped", undefined, "stopped")));
    };
    const timer = setTimeout(() => {
      child.kill();
      done(() => reject(failed("model stalled")));
    }, timeoutMs);
    signal?.addEventListener("abort", onAbort, { once: true });
    child.stdout.on("data", (chunk: Buffer) => {
      out += chunk.toString("utf8");
      if (out.length > 8_000_000) child.kill();
    });
    child.on("error", () => done(() => reject(failed("program missing", "PROVIDER_AUTH"))));
    child.on("close", () => done(() => resolve(out)));
    child.stdin.on("error", () => {});
    child.stdin.end(input);
  });
}

function limitText(text: string): boolean {
  return /hit your (?:\w+ )?limit|usage limit|rate limit|limit reached|out of (?:extra )?usage/i.test(text);
}

/** The program's arguments. Tools are off twice (an empty tool list, and each built-in named as denied); no settings, memory files, plugins or saved session are read. */
export function planArgs(alias: string, sysFile: string): string[] {
  return [
    "-p", "--output-format", "json", "--tools", "", "--disallowedTools", "Read,Write,Edit,Glob,Grep,Bash,WebFetch,WebSearch,Task,NotebookEdit",
    "--strict-mcp-config", "--disable-slash-commands", "--setting-sources", "", "--no-session-persistence", "--model", alias,
    "--system-prompt-file", sysFile, "--json-schema", JSON.stringify(SCHEMA),
  ];
}

export class ClaudePlanProvider implements Provider {
  readonly name = "claude-plan";
  private alias: string;
  private command: string;
  private commandArgs: string[];
  private timeoutMs: number;
  private seq = 0;

  constructor(opts: ClaudePlanOptions) {
    const model = opts.model.trim().toLowerCase();
    this.alias = ALIASES.has(model) ? model : "sonnet";
    this.command = opts.command?.trim() || "claude";
    this.commandArgs = opts.commandArgs ?? [];
    this.timeoutMs = opts.timeoutMs ?? 240_000;
  }

  /** No picture is passed to the program, so the bot is told this model cannot see (its sandbox tools then answer in words). */
  get modelName(): string {
    return `${this.alias} (Claude plan)`;
  }

  async chat(req: ChatRequest): Promise<ChatResult> {
    req.onDelta?.("");
    const { system, prompt } = transcript(req.messages);
    const dir = mkdtempSync(join(tmpdir(), "potato-plan-"));
    try {
      const sysFile = join(dir, "system.md");
      writeFileSync(sysFile, `${RULES}\n\n${system}${toolSection(req.tools)}`, { encoding: "utf8", mode: 0o600 });
      const work = join(dir, "work");
      mkdirSync(work);
      const args = [...this.commandArgs, ...planArgs(this.alias, sysFile)];
      const raw = await run(this.command, args, prompt, work, this.timeoutMs, req.signal);
      return this.read(raw, req);
    } finally {
      try {
        rmSync(dir, { recursive: true, force: true });
      } catch {
        // a leftover temp folder holds only the persona text
      }
    }
  }

  private read(raw: string, req: ChatRequest): ChatResult {
    let data: PlanResult;
    try {
      data = JSON.parse(raw.trim().split("\n").pop() ?? "") as PlanResult;
    } catch {
      throw new CodedError("PROVIDER_DOWN", "claude-plan: unreadable reply", undefined, "unreadable reply");
    }
    const message = typeof data.result === "string" ? data.result : "";
    if (data.is_error === true) {
      const status = Number(data.api_error_status);
      if (status === 401 || status === 403 || /not logged in|please run \/login|invalid api key|authentication/i.test(message)) throw new CodedError("PROVIDER_AUTH", "claude-plan: not signed in", status || undefined, "not signed in");
      if (status === 429 || limitText(message)) throw new CodedError("PROVIDER_LIMIT", "claude-plan: limit", status || undefined, "plan limit");
      throw new CodedError("PROVIDER_DOWN", "claude-plan: failed", status || undefined, "program failed");
    }
    const out = data.structured_output ?? this.fromText(message);
    const text = typeof out.text === "string" ? out.text : "";
    const calls: ToolCall[] = [];
    if (Array.isArray(out.tool_calls)) {
      for (const item of out.tool_calls as Array<{ name?: unknown; arguments_json?: unknown }>) {
        if (typeof item?.name !== "string" || item.name === "") continue;
        // Only a tool that was offered runs; a made-up name is dropped here and the model hears "unknown tool" nowhere, it simply did not call.
        if (req.tools && !req.tools.some((t) => t.name === item.name)) continue;
        calls.push({ id: `plan-${randomBytes(4).toString("hex")}-${this.seq++}`, name: item.name, arguments: typeof item.arguments_json === "string" && item.arguments_json.trim() !== "" ? item.arguments_json : "{}" });
      }
    }
    if (text.trim() === "" && calls.length === 0) throw new CodedError("PROVIDER_DOWN", "claude-plan: empty reply", undefined, "empty reply");
    const u = data.usage ?? {};
    const hit = u.cache_read_input_tokens ?? 0;
    const miss = (u.input_tokens ?? 0) + (u.cache_creation_input_tokens ?? 0);
    const known = hit + miss > 0;
    const prompt = known ? hit + miss : req.messages.reduce((n, m) => n + estimateTokens(m.content), 0);
    const usage: Usage = { promptTokens: prompt, completionTokens: u.output_tokens ?? estimateTokens(text), cacheHitTokens: hit, cacheMissTokens: known ? miss : prompt };
    const used = Object.keys(data.modelUsage ?? {}).find((k) => k.startsWith("claude-"));
    return { text, usage, model: used ?? this.fallbackId(), ...(calls.length > 0 ? { toolCalls: calls } : {}) };
  }

  /** A reply that came as plain text (the schema was not applied): a JSON object is read from it, else it is the words. */
  private fromText(message: string): { text?: unknown; tool_calls?: unknown } {
    try {
      const value: unknown = JSON.parse(message);
      if (value !== null && typeof value === "object") return value as { text?: unknown; tool_calls?: unknown };
    } catch {
      // plain words
    }
    return { text: message, tool_calls: [] };
  }

  /** Priced like the newest model of its tier when the program did not say which one answered. */
  private fallbackId(): string {
    return this.alias === "haiku" ? "claude-haiku-5-5" : this.alias === "opus" ? "claude-opus-5-5" : "claude-sonnet-5-5";
  }
}
