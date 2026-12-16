// Display formatting: numbers, sizes and the panel status line (SPEC §15.1).

import type { Diagnostic, ReadyPayload } from '../worker/protocol';

const intFormat = new Intl.NumberFormat('en-US');

/** `12430` → `"12,430"`. */
export function formatInt(n: number): string {
  return intFormat.format(n);
}

const UNITS = ['KB', 'MB', 'GB', 'TB'] as const;

/** Decimal sizes: `812 B`, `1.2 MB`. */
export function formatBytes(n: number): string {
  if (n < 1000) return `${n} B`;
  let v = n / 1000;
  let unit = 0;
  while (v >= 999.95 && unit < UNITS.length - 1) {
    v /= 1000;
    unit += 1;
  }
  return `${v.toFixed(1)} ${UNITS[unit] ?? 'TB'}`;
}

export type DocStatus = 'empty' | 'parsing' | 'ready' | 'invalid';

export interface StatusInput {
  status: DocStatus;
  /** Parse progress, 0..1. */
  progress: number;
  ready: ReadyPayload | null;
}

/** The first error diagnostic of a document, if any. */
export function firstError(ready: ReadyPayload | null): Diagnostic | null {
  return ready?.diagnostics.find((d) => d.severity === 'error') ?? null;
}

export function warningCount(ready: ReadyPayload | null): number {
  return ready?.diagnostics.filter((d) => d.severity === 'warning').length ?? 0;
}

/** `Error E002 at 12:5 — Unexpected character 'x'`. */
export function errorText(d: Diagnostic): string {
  return `Error ${d.code} at ${d.line}:${d.col} — ${d.message}`;
}

function plural(n: number, word: string): string {
  return `${formatInt(n)} ${word}${n === 1 ? '' : 's'}`;
}

/** The panel status line: `Empty` / `Parsing… 43%` /
 *  `Valid · 12,430 nodes · 1.2 MB` / `Error E002 at 12:5 — …`, plus a
 *  warnings count. */
export function statusText(s: StatusInput): string {
  const warnings = warningCount(s.ready);
  const suffix = warnings > 0 ? ` · ${plural(warnings, 'warning')}` : '';
  switch (s.status) {
    case 'empty':
      return 'Empty';
    case 'parsing':
      return `Parsing… ${Math.floor(Math.min(1, Math.max(0, s.progress)) * 100)}%`;
    case 'ready': {
      const nodes = s.ready?.nodes ?? 0;
      return `Valid · ${formatInt(nodes)} nodes · ${formatBytes(s.ready?.bytes ?? 0)}${suffix}`;
    }
    case 'invalid': {
      const err = firstError(s.ready);
      return (err ? errorText(err) : 'Error') + suffix;
    }
  }
}

/** One line for a change preview: whitespace runs collapsed. */
export function oneLine(text: string | null): string {
  return text === null ? '' : text.replace(/\s+/g, ' ');
}
