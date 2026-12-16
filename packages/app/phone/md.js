// A small, safe markdown renderer for bot replies. Builds DOM nodes only (never HTML strings); links must be http(s).
// Handles: fenced code, headings, bullet/numbered lists, quotes, tables, rules, **bold**, *italic*, `code`, [text](url) and bare URLs.
// shortcut: lists nest up to 3 levels by indent and tables have no alignment; upgrade if replies need more.

const URL_RE = /^https?:\/\/[^\s<>"']+$/i;
// Neither a link label nor its url may hold '[': a hostile line of '[' or '[x](http://a"' then scans in linear time, not quadratic.
const INLINE = /`([^`\n]+)`|\*\*([^*\n]+?)\*\*|\[([^[\]\n]+)\]\((https?:\/\/[^\s)[\]]+)\)|(https?:\/\/[^\s<>"'`]+)|(?<![\w*])\*([^*\s][^*\n]*?)\*(?![\w*])/g;

/** "example.com" for a link chip. */
export function hostOf(url) {
  try { return new URL(url).hostname.replace(/^www\./, ''); } catch { return url; }
}
function shortUrl(url) {
  const bare = url.replace(/^https?:\/\/(www\.)?/i, '').replace(/\/$/, '');
  return bare.length > 42 ? bare.slice(0, 40) + '…' : bare;
}

export function renderMarkdown(text, doc, { onCopy, copyLabel } = {}) {
  const el = (tag, cls, ...kids) => {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    for (const k of kids) e.append(k);
    return e;
  };
  const link = (url, label) => {
    const a = el('a', 'md-a', label);
    a.href = url; a.target = '_blank'; a.rel = 'noopener noreferrer';
    return a;
  };
  const inline = (src) => {
    const out = [];
    let at = 0;
    for (const m of src.matchAll(INLINE)) {
      if (m.index > at) out.push(src.slice(at, m.index));
      if (m[1] != null) out.push(el('code', 'md-c', m[1]));
      else if (m[2] != null) out.push(el('strong', '', ...inline(m[2])));
      else if (m[3] != null) { // the label can lie about where it goes, so the real site is shown beside it
        out.push(link(m[4], m[3]));
        if (hostOf('https://' + m[3].trim().replace(/^https?:\/\//i, '')).toLowerCase() !== hostOf(m[4])) out.push(el('span', 'md-host', ' (' + hostOf(m[4]) + ')'));
      }
      else if (m[5] != null) {
        const url = m[5].replace(/[.,;:!?)\]]+$/, '');
        out.push(link(url, shortUrl(url)));
        if (url.length < m[5].length) out.push(m[5].slice(url.length));
      } else out.push(el('em', '', ...inline(m[6])));
      at = m.index + m[0].length;
    }
    if (at < src.length) out.push(src.slice(at));
    return out;
  };
  const cells = (line) => line.trim().replace(/^\||\|$/g, '').split('|').map((c) => c.trim());
  // Trimmed first, so no two `\s*` sit side by side: a long run of spaces was quadratic.
  const isRule = (l) => /^\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?$/.test(l.trim());
  // A number marker has at most 3 digits, so "2026. Great year" stays a sentence.
  const LIST = /^\s*([-*•]|\d{1,3}[.)])\s+(.*)$/;
  const indentOf = (l) => l.match(/^\s*/)[0].replace(/	/g, '    ').length;
  // A wide code block or table scrolls sideways; a soft fade on the cut edge says there is more.
  const edgeFade = (box) => {
    const upd = () => {
      box.classList.toggle('fade-r', box.scrollWidth > box.clientWidth + 1 && box.scrollLeft + box.clientWidth < box.scrollWidth - 1);
      box.classList.toggle('fade-l', box.scrollLeft > 1);
    };
    box.addEventListener('scroll', upd, { passive: true });
    const w = doc.defaultView;
    if (w && w.ResizeObserver) new w.ResizeObserver(upd).observe(box);
    return box;
  };
  const root = el('div', 'md');
  const lines = String(text).replace(/\r\n?/g, '\n').split('\n');
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const fence = /^\s*```\s*([\w+#.-]*)/.exec(line);
    if (fence) {
      const body = [];
      i++;
      while (i < lines.length && !/^\s*```\s*$/.test(lines[i])) body.push(lines[i++]);
      i++; // an unclosed fence (a reply still being written) runs to the end
      const code = body.join('\n');
      const head = el('div', 'code-head', el('span', 'code-lang', fence[1] || ''));
      if (onCopy) {
        const b = el('button', 'code-copy', copyLabel || 'Copy');
        b.type = 'button';
        b.addEventListener('click', () => onCopy(code));
        head.append(b);
      }
      root.append(el('div', 'code', head, edgeFade(el('pre', '', el('code', '', code)))));
    } else if (!line.trim()) i++;
    else if (/^\s{0,3}#{1,6}\s/.test(line)) { root.append(el('p', 'md-h', ...inline(line.replace(/^\s*#+\s+/, '')))); i++; }
    else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) { root.append(el('hr')); i++; }
    else if (line.includes('|') && i + 1 < lines.length && isRule(lines[i + 1])) {
      const head = cells(line);
      i += 2;
      const rows = [];
      while (i < lines.length && lines[i].includes('|') && lines[i].trim()) rows.push(cells(lines[i++]));
      const tr = (cs, tag) => el('tr', '', ...head.map((_, k) => el(tag, '', ...inline(cs[k] || ''))));
      root.append(edgeFade(el('div', 'md-table', el('table', '', el('thead', '', tr(head, 'th')), el('tbody', '', ...rows.map((r) => tr(r, 'td')))))));
    } else if (LIST.test(line)) {
      // Items nest by indent (up to 3 levels); a number that does not start at 1 keeps its start.
      const stack = [];
      const open = (ordered, n, indent, into) => {
        const l = el(ordered ? 'ol' : 'ul', '');
        if (ordered && n !== 1) l.setAttribute('start', String(n));
        (into || root).append(l);
        stack.push({ l, ordered, indent, li: null });
      };
      while (i < lines.length && LIST.test(lines[i])) {
        const m = LIST.exec(lines[i]);
        const ordered = /^\d/.test(m[1]);
        const indent = indentOf(lines[i]);
        if (!stack.length) open(ordered, ordered ? parseInt(m[1], 10) : 1, indent);
        else {
          while (stack.length > 1 && indent < stack[stack.length - 1].indent) stack.pop();
          const top = stack[stack.length - 1];
          if (indent > top.indent && top.li && stack.length < 3) open(ordered, ordered ? parseInt(m[1], 10) : 1, indent, top.li);
          else if (stack.length === 1 && top.ordered !== ordered) break; // a different kind of list starts a new one
        }
        const top = stack[stack.length - 1];
        top.li = el('li', '', ...inline(m[2]));
        top.l.append(top.li);
        i++;
      }
    } else if (/^\s*>/.test(line)) {
      const q = [];
      while (i < lines.length && /^\s*>/.test(lines[i])) q.push(lines[i++].replace(/^\s*>\s?/, ''));
      root.append(el('blockquote', '', ...inline(q.join('\n'))));
    } else {
      const p = [];
      while (i < lines.length && lines[i].trim() && !/^\s*```/.test(lines[i]) && !/^\s{0,3}#{1,6}\s/.test(lines[i]) && !LIST.test(lines[i]) && !/^\s*>/.test(lines[i])) p.push(lines[i++]);
      root.append(el('p', '', ...inline(p.join('\n'))));
    }
  }
  return root;
}

/** The unique http(s) links in a text, in order: the "Sources" chips under a reply. */
export function linksIn(text) {
  const out = [];
  for (const m of String(text).matchAll(/\]\((https?:\/\/[^\s)]+)\)|(https?:\/\/[^\s<>"'`)\]]+)/g)) {
    const u = (m[1] || m[2]).replace(/[.,;:!?]+$/, '');
    if (URL_RE.test(u) && !out.includes(u)) out.push(u);
  }
  return out;
}

/** A reply still being written, without its last unfinished piece: "[the docs](ex" or an open "**bold" would flash as raw marks before they close.
 * Scans only the last line with indexOf (no regex), so a hostile reply costs linear time. */
export function holdBack(text) {
  const s = String(text);
  const nl = s.lastIndexOf('\n') + 1;
  let cut = s.length;
  const b = s.lastIndexOf('[');
  if (b >= nl) {
    const c = s.indexOf(']', b);
    if (c < 0 || c + 1 === s.length || (s[c + 1] === '(' && s.indexOf(')', c) < 0)) cut = b;
  }
  const head = s.slice(nl, cut);
  const stars = head.split('**').length - 1;
  if (stars % 2 === 1) cut = nl + head.lastIndexOf('**');
  return s.slice(0, cut);
}
