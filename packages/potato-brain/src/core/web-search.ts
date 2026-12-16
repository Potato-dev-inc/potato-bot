/**
 * `web_search`: turns a search page's HTML into a short list of results (title, address, snippet). The page itself is
 * fetched by the app through the same `web_fetch` path as any page (curl on the bot's computer, redirects checked, size
 * and time limits, the owner's site list), so this file only reads text. It is not a full HTML parser: it reads the
 * result blocks of one provider (Bing's plain HTML page, which answers a keyless GET) and returns nothing if the page
 * is not shaped as expected. Nothing here logs.
 */

export interface SearchResult {
  title: string;
  url: string;
  snippet: string;
}

export const SEARCH_MAX_RESULTS = 8;
const SNIPPET_MAX = 300;

export function searchUrl(query: string): string {
  // A keyless request gets the market of the PC's address; for a plain-ASCII query ask for the English one (news, sites), a CJK query keeps the local one.
  const market = /^[\x00-\x7f]*$/.test(query) ? "&setmkt=en-US&setlang=en-US&cc=US" : "";
  return `https://www.bing.com/search?q=${encodeURIComponent(query)}&count=10${market}`;
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };

function plain(html: string): string {
  return html
    .replace(/<[^<>]*>/g, "")
    .replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, body: string) => {
      if (body.startsWith("#")) {
        const code = body[1]?.toLowerCase() === "x" ? parseInt(body.slice(2), 16) : parseInt(body.slice(1), 10);
        return Number.isFinite(code) && code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : whole;
      }
      return ENTITIES[body.toLowerCase()] ?? whole;
    })
    .replace(/\s+/g, " ")
    .trim();
}

/** Bing wraps each link in a redirect whose `u` parameter is "a1" plus the address in base64url. Anything else stays as it is. */
function realUrl(href: string): string | null {
  let url = plain(href);
  try {
    const u = new URL(url);
    const wrapped = /^(www\.)?bing\.com$/.test(u.hostname) && u.pathname === "/ck/a" ? u.searchParams.get("u") : null;
    if (wrapped?.startsWith("a1")) url = Buffer.from(wrapped.slice(2), "base64url").toString("utf8");
    const out = new URL(url);
    return out.protocol === "https:" || out.protocol === "http:" ? out.href : null;
  } catch {
    return null;
  }
}

/** The results in one search page, best first, at most `SEARCH_MAX_RESULTS`. An unreadable page gives []. */
export function parseSearchResults(html: string): SearchResult[] {
  const out: SearchResult[] = [];
  const seen = new Set<string>();
  for (const block of html.split(/<li class="b_algo[" ]/).slice(1)) {
    const end = block.indexOf("</li>");
    const part = end < 0 ? block : block.slice(0, end);
    const link = /<h2[^<>]*>\s*<a\b[^<>]*?\bhref="([^"<>]+)"[^<>]*>([\s\S]*?)(?:<\/a>|$)/i.exec(part);
    if (!link) continue;
    const url = realUrl(link[1] ?? "");
    const title = plain(link[2] ?? "");
    if (!url || !title || seen.has(url)) continue;
    seen.add(url);
    const p = /<p\b[^<>]*>([\s\S]*?)(?:<\/p>|$)/i.exec(part);
    const snippet = plain((p?.[1] ?? "").replace(/<a\b[^<>]*>[\s\S]*?(?:<\/a>|$)/gi, "")).slice(0, SNIPPET_MAX);
    out.push({ title: title.slice(0, 200), url, snippet });
    if (out.length >= SEARCH_MAX_RESULTS) break;
  }
  return out;
}
