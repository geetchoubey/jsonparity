// Reads `public/_headers`, the Cloudflare Pages header file (SPEC §19) and
// the single source of truth for the response headers: vite.config.ts uses
// it for `vite preview` (per path) and the <meta> CSP of every page; the
// e2e suite checks against it.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';

/** One line of a rule: a header to attach, or (`value` null) a `! Name`
 *  line that detaches a header attached by an earlier matching rule. */
export interface HeaderLine {
  name: string;
  value: string | null;
}

export interface HeaderRule {
  /** URL path pattern; `*` is a splat, `:name` a placeholder (one segment). */
  pattern: string;
  lines: HeaderLine[];
}

function parseLine(line: string): HeaderLine | null {
  const text = line.trim();
  if (text.startsWith('!')) return { name: text.slice(1).trim(), value: null };
  const colon = text.indexOf(':');
  return colon > 0 ? { name: text.slice(0, colon).trim(), value: text.slice(colon + 1).trim() } : null;
}

/** The rules of a `_headers` file, in file order. */
export function parseRules(text: string): HeaderRule[] {
  const rules: HeaderRule[] = [];
  for (const line of text.split('\n')) {
    if (line.trim() === '' || line.trimStart().startsWith('#')) continue;
    if (!/^\s/.test(line)) {
      rules.push({ pattern: line.trim(), lines: [] });
      continue;
    }
    const parsed = parseLine(line);
    const rule = rules.at(-1);
    if (parsed && rule) rule.lines.push(parsed);
  }
  return rules;
}

const escapeRegExp = (s: string): string => s.replace(/[.+?^${}()|[\]\\]/g, '\\$&');

/** Whether a rule's pattern matches a URL path. */
export function pathMatches(pattern: string, path: string): boolean {
  const source = pattern
    .split('*')
    .map((part) => escapeRegExp(part).replace(/:[A-Za-z]\w*/g, '[^/]+'))
    .join('.*');
  return new RegExp(`^${source}$`).test(path);
}

/** The headers Cloudflare Pages sends for `path`: every matching rule in
 *  file order; a header attached twice has its values joined with a comma,
 *  and `! Name` removes what earlier matching rules attached. */
export function headersFor(rules: readonly HeaderRule[], path: string): Record<string, string> {
  const headers = new Map<string, { name: string; value: string }>();
  for (const rule of rules) {
    if (!pathMatches(rule.pattern, path)) continue;
    for (const { name, value } of rule.lines) {
      const key = name.toLowerCase();
      const prev = headers.get(key);
      if (value === null) headers.delete(key);
      else headers.set(key, { name, value: prev ? `${prev.value}, ${value}` : value });
    }
  }
  return Object.fromEntries([...headers.values()].map((h) => [h.name, h.value]));
}

export const SITE_RULES = parseRules(readFileSync(join(import.meta.dirname, 'public', '_headers'), 'utf8'));

/** The headers of the pages (the `/*` rule alone). */
export const SITE_HEADERS = headersFor(SITE_RULES, '/');

/** The `<meta>` CSP: the pages' header CSP, without `frame-ancestors`
 *  (ignored, with a console warning, in a `<meta>` policy). */
export const META_CSP = (SITE_HEADERS['Content-Security-Policy'] ?? '')
  .split(';')
  .map((d) => d.trim())
  .filter((d) => d !== '' && !d.startsWith('frame-ancestors'))
  .join('; ');
