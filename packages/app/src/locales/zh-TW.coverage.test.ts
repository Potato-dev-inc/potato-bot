// Static zh-TW sweep: every English sentence the screens can show has a Chinese entry, so a new untranslated string fails here.
// It reads the source (no rendering): t('…') calls, JSX text, and aria-label / title / placeholder / alt / label values, plus
// sentence-shaped string literals (capital first letter, a space, 3+ letters) that are passed on to the screen. Names live in COVERAGE_ALLOW.
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import ts from 'typescript';
import { describe, expect, it } from 'vitest';
import { ZH_TW } from './zh-TW';
import { COVERAGE_ALLOW, COVERAGE_PENDING_DIRS } from './zh-TW.coverage-allow';

const SRC = join(__dirname, '..');
const ATTRS = new Set(['aria-label', 'title', 'placeholder', 'alt', 'label', 'aria-description', 'aria-roledescription', 'description']);
// Settings components that run their string children / label / description through t() themselves.
const SAYS = new Set(['Btn', 'FieldLabel', 'Note']);
const SAYS_TAG_ATTRS = new Set(['Choice']); // the sandbox wizard's choice rows translate their title and description
const SAYS_ATTR = new Set(['label', 'description']);
const hasEnglish = (s: string) => /[A-Za-z]{3}/.test(s) && !/[㐀-鿿]/.test(s);

function sources(dir: string, out: string[] = []): string[] {
  for (const e of readdirSync(dir, { withFileTypes: true })) {
    const p = join(dir, e.name);
    if (e.isDirectory()) {
      if (e.name !== 'node_modules' && e.name !== 'locales') sources(p, out);
    } else if (/\.tsx?$/.test(e.name) && !/\.(test|d)\.tsx?$/.test(e.name)) out.push(p);
  }
  return out;
}

type Hit = { where: string; text: string; raw: boolean };

/** Every English string a file puts on screen: `kind` 1 are certain (t(), JSX), 2 are sentence-shaped literals. */
export function scanFile(path: string): Hit[] {
  const sf = ts.createSourceFile(path, readFileSync(path, 'utf8'), ts.ScriptTarget.Latest, true, path.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const hits: Hit[] = [];
  const rel = relative(SRC, path).split(sep).join('/');
  // raw: literal text in JSX, which nothing translates for you, so it must go through t() even when the dictionary has it.
  const add = (n: ts.Node, text: string, raw = false) => hits.push({ where: `${rel}:${sf.getLineAndCharacterOfPosition(n.getStart()).line + 1}`, text, raw });
  const lit = (n: ts.Node | undefined): string | null => (n && (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) ? n.text : null);
  (function visit(n: ts.Node) {
    if (ts.isJsxText(n)) {
      const s = n.text.replace(/\s+/g, ' ').trim();
      const tag = ts.isJsxElement(n.parent) ? n.parent.openingElement.tagName.getText() : '';
      if (s) add(n, s, !SAYS.has(tag));
    } else if (ts.isJsxAttribute(n) && ATTRS.has(n.name.getText()) && n.initializer) {
      const s = lit(n.initializer);
      if (s !== null) add(n, s, !SAYS_ATTR.has(n.name.getText()) && !(SAYS_TAG_ATTRS.has((n.parent.parent as ts.JsxOpeningLikeElement).tagName.getText())));
    } else if (ts.isJsxExpression(n) && n.parent && (ts.isJsxElement(n.parent) || ts.isJsxFragment(n.parent))) {
      const s = lit(n.expression);
      if (s !== null) add(n, s, true);
    } else if (ts.isCallExpression(n) && ts.isIdentifier(n.expression) && n.expression.text === 't') {
      const s = lit(n.arguments[0]);
      if (s !== null) add(n, s);
    } else if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) {
      // A sentence-shaped literal that is not an import path, a type member or a JSX attribute: it is bound for the screen.
      const p = n.parent;
      const skip = ts.isImportDeclaration(p) || ts.isNewExpression(p) || (ts.isCallExpression(p) && ts.isIdentifier(p.expression) && p.expression.text === 't') || ts.isExportDeclaration(p) || ts.isLiteralTypeNode(p) || ts.isJsxAttribute(p) || ts.isElementAccessExpression(p)
        || ts.isCaseClause(p) || (ts.isBinaryExpression(p) && /[=!]==?|[<>]/.test(p.operatorToken.getText())) || (ts.isCallExpression(p) && !ts.isIdentifier(p.expression) && ts.isPropertyAccessExpression(p.expression) && /^(invoke|querySelector|addEventListener|getItem|setItem|emit|listen|includes|startsWith|endsWith|test|match|replace|split|join)$/.test(p.expression.name.text));
      if (!skip && /^[A-Z].*\s/.test(n.text) && !n.text.includes('\n') && /[a-z]{2}/.test(n.text)) add(n, n.text);
    }
    ts.forEachChild(n, visit);
  })(sf);
  return hits.filter((h) => hasEnglish(h.text));
}

describe('zh-TW coverage sweep', () => {
  it('every English sentence the screens show has a zh-TW entry', () => {
    const missing: string[] = [];
    for (const file of sources(SRC)) {
      const rel = relative(SRC, file).split(sep).join('/');
      if (COVERAGE_PENDING_DIRS.some((d) => rel.startsWith(d))) continue;
      for (const h of scanFile(file)) if ((h.raw || !(h.text in ZH_TW)) && !COVERAGE_ALLOW.test(h.text)) missing.push(`${h.where}  ${JSON.stringify(h.text)}`);
    }
    if (process.env.SWEEP_OUT) writeFileSync(process.env.SWEEP_OUT, missing.join(String.fromCharCode(10)));
    expect(missing).toEqual([]);
  });
});
