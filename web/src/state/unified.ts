// Unified view (issue #8): each aligned row `{l, r}` becomes one line, or two
// (the old line then the new one) when the sides differ. Rows load in pages,
// so line indices are counted per loaded page; a page still loading counts one
// line per row.

import type { LineKind, OpKind, Row } from '../worker/protocol';
import { ROW_PAGE } from './rowCache';

const OP_KINDS: ReadonlySet<string> = new Set(['add', 'remove', 'change', 'replace', 'move']);

function shown(kind: LineKind, hidden: ReadonlySet<OpKind>): LineKind {
  return OP_KINDS.has(kind) && hidden.has(kind as OpKind) ? 'same' : kind;
}

/** Whether the row shows as two lines (old, then new). */
export function isPair(row: Row, hidden: ReadonlySet<OpKind>): boolean {
  const { l, r } = row;
  if (!l || !r) return false;
  // A fold of both sides is one line, unless a badge says it moved.
  if (row.fold) return row.badge !== null;
  const kl = shown(l.kind, hidden);
  if (kl !== shown(r.kind, hidden) || l.text !== r.text) return true;
  return OP_KINDS.has(kl) || row.badge !== null;
}

export function linesOf(row: Row, hidden: ReadonlySet<OpKind>): number {
  return isPair(row, hidden) ? 2 : 1;
}

/** How many lines a loaded page has beyond one per row. */
export function pageExtras(rows: readonly Row[], hidden: ReadonlySet<OpKind>): number {
  let n = 0;
  for (const r of rows) if (isPair(r, hidden)) n += 1;
  return n;
}

export interface UnifiedIndex {
  /** Total lines. */
  total: number;
  /** Line index of the first line of each page. */
  starts: number[];
}

export function buildIndex(
  totalRows: number,
  extras: (page: number) => number,
): UnifiedIndex {
  const pages = Math.ceil(totalRows / ROW_PAGE);
  const starts: number[] = [];
  let u = 0;
  for (let p = 0; p < pages; p++) {
    starts.push(u);
    u += Math.min(ROW_PAGE, totalRows - p * ROW_PAGE) + extras(p);
  }
  return { total: u, starts };
}

export interface Pos {
  row: number;
  /** 0 for the first line of the row, 1 for the second of a pair. */
  sub: number;
}

/** The row and line at line index `u`. */
export function locate(
  index: UnifiedIndex,
  u: number,
  totalRows: number,
  page: (p: number) => readonly Row[] | undefined,
  hidden: ReadonlySet<OpKind>,
): Pos {
  const { starts } = index;
  if (starts.length === 0) return { row: 0, sub: 0 };
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if ((starts[mid] ?? 0) <= u) lo = mid;
    else hi = mid - 1;
  }
  const rows = page(lo);
  let at = starts[lo] ?? 0;
  const base = lo * ROW_PAGE;
  if (!rows) return { row: Math.min(totalRows - 1, base + Math.max(0, u - at)), sub: 0 };
  for (let k = 0; k < rows.length; k++) {
    const n = linesOf(rows[k] as Row, hidden);
    if (u < at + n) return { row: base + k, sub: u - at };
    at += n;
  }
  return { row: Math.min(totalRows - 1, base + rows.length - 1), sub: 0 };
}

/** The line index of the first line of `row`. */
export function lineOf(
  index: UnifiedIndex,
  row: number,
  page: (p: number) => readonly Row[] | undefined,
  hidden: ReadonlySet<OpKind>,
): number {
  const p = Math.floor(row / ROW_PAGE);
  let u = index.starts[p] ?? index.total;
  const rows = page(p);
  if (!rows) return u + (row - p * ROW_PAGE);
  const end = row - p * ROW_PAGE;
  for (let k = 0; k < end && k < rows.length; k++) u += linesOf(rows[k] as Row, hidden);
  return u;
}
