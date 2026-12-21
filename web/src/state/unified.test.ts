import { describe, expect, it } from 'vitest';
import type { Line, LineKind, OpKind, Row } from '../worker/protocol';
import { ROW_PAGE } from './rowCache';
import { buildIndex, isPair, lineOf, locate, pageExtras } from './unified';

const line = (kind: LineKind, text = 'x'): Line => ({ n: 1, depth: 0, text, kind, cut: null });
const row = (l: Line | null, r: Line | null, extra: Partial<Row> = {}): Row => ({
  l,
  r,
  op: null,
  fold: null,
  open: null,
  badge: null,
  ...extra,
});
const none: ReadonlySet<OpKind> = new Set();
const same = row(line('same'), line('same'));
const changed = row(line('change', 'a'), line('change', 'b'));

describe('isPair', () => {
  it('shows unchanged and one-sided rows once', () => {
    expect(isPair(same, none)).toBe(false);
    expect(isPair(row(null, line('add')), none)).toBe(false);
    expect(isPair(row(line('remove'), null), none)).toBe(false);
  });
  it('stacks old then new when the sides differ', () => {
    expect(isPair(changed, none)).toBe(true);
    expect(isPair(row(line('move'), line('move')), none)).toBe(true);
  });
  it('shows a hidden kind as unchanged', () => {
    const r = row(line('change', 'a'), line('change', 'a'));
    expect(isPair(r, none)).toBe(true);
    expect(isPair(r, new Set<OpKind>(['change']))).toBe(false);
  });
  it('shows a fold once', () => {
    const fold = { id: 1, linesA: 3, linesB: 3, text: '▸ 3' };
    expect(isPair(row(line('same', 'a'), line('same', 'b'), { fold }), none)).toBe(false);
    const badge = { l: 'moved to [0]', r: 'moved from [2]' };
    expect(isPair(row(line('move'), line('move'), { fold, badge }), none)).toBe(true);
  });
});

describe('line index', () => {
  const rows: Row[] = [same, changed, same, changed];
  const total = ROW_PAGE + 2;
  const page = (p: number) =>
    p === 0 ? Array.from({ length: ROW_PAGE }, (_, i) => rows[i % 4] as Row) : undefined;
  const extras = (p: number) => pageExtras(page(p) ?? [], none);
  const index = buildIndex(total, extras);

  it('counts one line per row plus one per pair, per loaded page', () => {
    expect(index.starts).toEqual([0, ROW_PAGE + ROW_PAGE / 2]);
    expect(index.total).toBe(ROW_PAGE + ROW_PAGE / 2 + 2);
  });
  it('maps lines to rows and back', () => {
    expect(locate(index, 0, total, page, none)).toEqual({ row: 0, sub: 0 });
    expect(locate(index, 2, total, page, none)).toEqual({ row: 1, sub: 1 });
    expect(locate(index, 3, total, page, none)).toEqual({ row: 2, sub: 0 });
    expect(lineOf(index, 3, page, none)).toBe(4);
    // A page still loading counts a line per row.
    expect(locate(index, ROW_PAGE + ROW_PAGE / 2 + 1, total, page, none)).toEqual({ row: ROW_PAGE + 1, sub: 0 });
    expect(lineOf(index, ROW_PAGE + 1, page, none)).toBe(ROW_PAGE + ROW_PAGE / 2 + 1);
  });
});
