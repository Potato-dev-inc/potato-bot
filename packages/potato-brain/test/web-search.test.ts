import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseSearchResults, searchUrl } from "../src/core/web-search.ts";
import { sandboxTools, type SandboxReply } from "../src/core/sandbox-tools.ts";
import { stepFacts } from "../src/core/step-label.ts";

const html = readFileSync(new URL("./fixtures/search-bing.html", import.meta.url), "utf8");
const CTX = { model: "x" } as never;
const page = (body: string): SandboxReply => ({ ok: true, result: { ok: true, url: "u", contentType: "text/html", body, truncated: false } });
const tool = (reply: SandboxReply, seen: Array<Record<string, unknown>> = []) =>
  sandboxTools({ call: async (_n, args) => (seen.push(args), reply) }).find((t) => t.spec.name === "web_search")!;
const textOf = (out: unknown) => (typeof out === "string" ? out : (out as { text: string }).text);

test("the parser reads title, real address and snippet from a saved Bing page, and skips ads", () => {
  const r = parseSearchResults(html);
  assert.ok(r.length >= 2 && r.length <= 8);
  assert.equal(r[0]?.url, "https://rust-lang.org/");
  assert.match(r[0]?.title ?? "", /Rust/);
  assert.ok((r[0]?.snippet ?? "").length > 10 && !(r[0]?.snippet ?? "").includes("Read more"));
  assert.ok(r.every((x) => /^https?:\/\//.test(x.url) && !x.url.includes("bing.com/ck")));
  assert.ok(!r.some((x) => x.url.includes("ad.example")));
});

test("the parser gives nothing for a page it cannot read", () => {
  assert.deepEqual(parseSearchResults("<html><body>Please solve this</body></html>"), []);
  assert.deepEqual(parseSearchResults(""), []);
});

test("a result with a javascript: address is dropped", () => {
  assert.deepEqual(parseSearchResults('<li class="b_algo"><h2><a href="javascript:alert(1)">x</a></h2></li>'), []);
});

test("web_search is on by default: owner gate, one query parameter, fetches the search page through web_fetch", async () => {
  const seen: Array<Record<string, unknown>> = [];
  const t = tool(page(html), seen);
  assert.equal(t.gate, "sandbox_owner");
  assert.deepEqual(Object.keys((t.spec.parameters as { properties: object }).properties), ["query"]);
  const out = textOf(await t.run({ query: "rust news & más" }, CTX));
  assert.equal(seen[0]?.["url"], searchUrl("rust news & más"));
  assert.match(out, /<sandbox_data tool="web_search">/);
  assert.match(out, /https:\/\/rust-lang\.org\//);
});

test("an empty query or an unreadable page or a failed fetch gives one line the model can act on", async () => {
  for (const [args, reply] of [
    [{ query: "  " }, page(html)],
    [{ query: "x" }, page("<html>captcha</html>")],
    [{ query: "x" }, { ok: false, error: { code: "SANDBOX_PAGE_TIMEOUT", message: "The page took too long to answer." } } as SandboxReply],
  ] as const) {
    const out = await tool(reply).run(args, CTX);
    assert.equal(typeof out === "string" ? false : out.isError, true);
    assert.match(textOf(out), /web_fetch on a known site/);
  }
});

test("the step line says what was searched", () => {
  assert.equal(stepFacts("web_search", { query: "rust news" }).detail, "Searched the web: rust news");
});

test("a page full of unclosed tags is read in linear time", () => {
  const t = Date.now();
  parseSearchResults('<li class="b_algo"><h2><a href="https://a.b/">' + "<".repeat(500_000) + "</a></h2><p>" + "<".repeat(500_000));
  parseSearchResults('<li class="b_algo">' + '<h2><a href="x">'.repeat(60_000));
  parseSearchResults('<li class="b_algo"><h2><a href="https://a.b/">t</a></h2>' + "<p>".repeat(300_000));
  parseSearchResults('<li class="b_algo"><h2><a href="https://a.b/">t</a></h2><p>' + "<a>".repeat(300_000) + "</p>");
  assert.ok(Date.now() - t < 2000);
});
