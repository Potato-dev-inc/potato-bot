// A tiny code colourer for chat code blocks: comments, strings, numbers, keywords, calls and Capitalised names. One regex, no
// language grammar (a shortcut: it can mis-colour odd code, and the colours only show in the colour themes). Long blocks stay plain.
import type { ReactNode } from 'react';

const KEYWORDS = 'if|else|elif|for|while|return|function|const|let|var|def|class|import|from|export|async|await|try|catch|except|finally|new|in|of|not|and|or|true|false|null|None|True|False|fn|pub|use|struct|impl|match|print|echo|cd|git|npm|pip|python3|python|source|cargo';
const TOKEN = new RegExp(
  String.raw`(//[^\n]*|#[^\n]*|/\*[\s\S]*?\*/)|("(?:[^"\\n]|\.)*"|'(?:[^'\\n]|\.)*'|` + '`[^`]*`' + String.raw`)|(\b\d+(?:\.\d+)?\b)|\b(${KEYWORDS})\b|(\b[A-Za-z_]\w*(?=\())|(\b[A-Z][A-Za-z0-9]*\b)`,
  'g',
);
const CLASSES = ['', 'comment', 'string', 'number', 'keyword', 'fn', 'type'];
export const HIGHLIGHT_MAX = 20_000;

export function highlight(text: string): ReactNode {
  if (text.length > HIGHLIGHT_MAX) return text;
  const out: ReactNode[] = [];
  let last = 0;
  for (const m of text.matchAll(TOKEN)) {
    const at = m.index ?? 0;
    if (at > last) out.push(text.slice(last, at));
    const kind = CLASSES[m.findIndex((g, i) => i > 0 && g !== undefined)];
    out.push(<span key={at} className={`ck-syn-${kind}`}>{m[0]}</span>);
    last = at + m[0].length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}
