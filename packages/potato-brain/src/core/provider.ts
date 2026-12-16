import { randomUUID } from "node:crypto";
import { USER_AGENT } from "../version.ts";
import type { ChatRequest, ChatResult, Msg, Provider, Usage } from "../types.ts";
import { estimateTokens } from "./budget.ts";
import { AnthropicProvider } from "./anthropic.ts";
import { ClaudePlanProvider } from "./claude-plan.ts";
import { OpenAICompatProvider } from "./openai.ts";
import { readAuthKey } from "./opencode-auth.ts";

export { OpenAICompatProvider } from "./openai.ts";
export { AnthropicProvider } from "./anthropic.ts";
export { ClaudePlanProvider } from "./claude-plan.ts";

function countPrompt(messages: Msg[]): number {
  return messages.reduce((n, m) => n + estimateTokens(m.content), 0);
}

/**
 * Offline provider. It simulates prefix caching the way a real one behaves:
 * the hit equals the length of the previous prompt when the prefix hash is
 * unchanged, and zero when it is not.
 */
export class StubProvider implements Provider {
  readonly name = "stub";
  private lastPromptTokens = 0;
  private lastPrefix = "";
  private turn = 0;
  private replies: string[];

  constructor(replies?: string[]) {
    this.replies = replies ?? [
      "唔……我在喔。*尾巴擺了一下*",
      "欸嘿，這個我知道啦 (๑•̀ㅂ•́)و✧",
      "哼，才、才不是特意回答你的 (〃▽〃)",
      "好喔，不過等一下要吃飯，白飯 (๑´ڡ`๑)",
    ];
  }

  async chat(req: ChatRequest): Promise<ChatResult> {
    const promptTokens = countPrompt(req.messages);
    const prefix = req.meta?.prefixHash ?? "";
    const cached = prefix !== "" && prefix === this.lastPrefix;

    const hit = cached ? Math.min(this.lastPromptTokens, promptTokens) : 0;
    const usage: Usage = {
      promptTokens,
      completionTokens: 24,
      cacheHitTokens: hit,
      cacheMissTokens: promptTokens - hit,
    };

    this.lastPromptTokens = promptTokens;
    this.lastPrefix = prefix;

    const text = this.replies[this.turn % this.replies.length] ?? "……";
    this.turn++;
    return { text, usage, model: "stub" };
  }
}

const GO_BASE = "https://opencode.ai/inference/go/openai/v1";

function modelFor(fallback: string): string {
  const model = (process.env.FISHD_MODEL ?? "").trim();
  if (model === "") return fallback;
  // the old default, still sitting in some .env files
  if (model === "deepseek-chat") return "deepseek-v4.1-flash";
  return model;
}

type Mode = "opencode" | "deepseek" | "custom" | "stub";

function chooseMode(choice: string, hasGo: boolean, hasDeepSeek: boolean): Mode {
  if (choice === "opencode" || choice === "deepseek" || choice === "custom" || choice === "stub") return choice;
  // An explicitly set key beats an incidental one found in opencode's auth file,
  // otherwise every opencode user would silently spend their Go allowance.
  if (hasDeepSeek) return "deepseek";
  if (hasGo) return "opencode";
  return "stub";
}

function thinkingFor(): "auto" | "enabled" | "disabled" {
  const raw = (process.env.FISHD_REASONING ?? "").trim().toLowerCase();
  if (raw === "off" || raw === "0" || raw === "disabled" || raw === "false") return "disabled";
  if (raw === "on" || raw === "1" || raw === "enabled" || raw === "true") return "enabled";
  return "auto";
}

function effortFor(): string {
  const raw = (process.env.FISHD_REASONING_EFFORT ?? "").trim().toLowerCase();
  return raw === "" ? "" : raw;
}

/**
 * The backup model: another model on the same provider and key, so nothing has to be set up. FISHD_FALLBACK_MODEL
 * picks another one ("off" turns it off). Never one for a custom endpoint: only the person knows its other models.
 */
function fallbackFor(main: string, defaults: { main: string; other: string }): string {
  const set = (process.env.FISHD_FALLBACK_MODEL ?? "").trim();
  if (set.toLowerCase() === "off") return "";
  if (set !== "") return set;
  return main === defaults.other ? defaults.main : defaults.other;
}

function stallMs(): number | undefined {
  const ms = Number((process.env.FISHD_STALL_MS ?? "").trim());
  return Number.isFinite(ms) && ms >= 100 ? ms : undefined;
}

export function makeProvider(): Provider {
  const choice = (process.env.FISHD_PROVIDER ?? "").trim().toLowerCase();
  // The offline stub touches nothing: no key, no login file, no network.
  if (choice === "stub") return new StubProvider();

  // Any OpenAI-compatible endpoint the person chose (OpenAI, OpenRouter, a local server, ...).
  if (choice === "custom") {
    const key = (process.env.POTATO_PROVIDER_API_KEY ?? "").trim();
    const baseUrl = (process.env.PM_PROVIDER_BASE_URL ?? "").trim();
    const model = (process.env.FISHD_MODEL ?? "").trim();
    if (key === "" || baseUrl === "" || model === "") {
      throw new Error("the custom provider needs a key, a base URL and a model");
    }
    return new OpenAICompatProvider({ name: "custom", apiKey: key, baseUrl, model, stallMs: stallMs() });
  }

  // Claude through the person's own Anthropic API key.
  if (choice === "anthropic") {
    const key = (process.env.ANTHROPIC_API_KEY ?? "").trim();
    if (key === "") throw new Error("the Anthropic provider needs ANTHROPIC_API_KEY");
    const explicit = (process.env.FISHD_MODEL ?? "").trim();
    const baseUrl = (process.env.FISHD_ANTHROPIC_BASE_URL ?? "").trim();
    return new AnthropicProvider({ apiKey: key, model: explicit === "" || explicit === "deepseek-chat" ? "claude-sonnet-5-5" : explicit, ...(baseUrl === "" ? {} : { baseUrl }), stallMs: stallMs() });
  }

  // Claude through the person's own Claude plan: their own `claude` program, signed in by them.
  if (choice === "anthropic-plan") {
    return new ClaudePlanProvider({ model: (process.env.FISHD_MODEL ?? "").trim() || "sonnet", command: process.env.POTATO_PLAN_BIN ?? "" });
  }

  // An empty value in .env is "not set", not a key.
  const deepseekKey = (process.env.DEEPSEEK_API_KEY ?? "").trim();
  let goKey = (process.env.OPENCODE_API_KEY ?? "").trim();
  // The login file is read only when the opencode route can actually be taken.
  const mayUseGo = choice === "opencode" || (choice !== "deepseek" && deepseekKey === "");
  if (goKey === "" && mayUseGo) {
    goKey = readAuthKey("opencode-go") || readAuthKey("opencode") || "";
  }

  const mode = chooseMode(choice, goKey !== "", deepseekKey !== "");

  if (mode === "opencode") {
    if (!goKey) {
      throw new Error("FISHD_PROVIDER=opencode but no key was found (OPENCODE_API_KEY or the saved login file)");
    }
    const model = modelFor("deepseek-v4.1-flash");
    return new OpenAICompatProvider({
      name: "opencode-go",
      apiKey: goKey,
      baseUrl: process.env.OPENCODE_BASE_URL ?? GO_BASE,
      model,
      fallbackModel: fallbackFor(model, { main: "deepseek-v4.1-flash", other: "glm-5.3-flash" }),
      stallMs: stallMs(),
      headers: {
        "x-opencode-session": randomUUID(),
        "User-Agent": USER_AGENT,
      },
    });
  }

  if (mode === "deepseek") {
    const explicit = (process.env.FISHD_MODEL ?? "").trim();
    const model = explicit === "" || explicit === "deepseek-chat" ? "deepseek-flash" : explicit;
    return new OpenAICompatProvider({
      name: "deepseek",
      apiKey: deepseekKey,
      baseUrl: process.env.FISHD_DEEPSEEK_BASE_URL?.trim() || "https://api.deepseek.com",
      model,
      fallbackModel: fallbackFor(model, { main: "deepseek-flash", other: "deepseek-v4-pro" }),
      stallMs: stallMs(),
      thinking: thinkingFor(),
      reasoningEffort: effortFor(),
    });
  }

  return new StubProvider();
}
