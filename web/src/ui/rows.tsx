// Virtualized row rendering (SPEC §14): the two-pane results view with
// linked scrolling, and the one-pane view of a file card (§14.7).

import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { DocId, Line, LineKind, OpKind, Row } from '../worker/protocol';
import { buildIndex, isPair, linesOf, lineOf, locate, pageExtras } from '../state/unified';
import { chooseViewMode, viewMode, type ViewMode } from '../state/viewMode';
import { splitCut, spliceFull } from '../state/lineText';
import { ROW_PAGE, type RowCache } from '../state/rowCache';
import { app, track } from '../state/store';
import { scrollTopFor, topRow, virtualWindow, type Viewport } from '../state/virtual';

/** Must match `--row-h` in app.css. */
export const ROW_H = 20;

const LINE_SYMBOL: Record<LineKind, string> = {
  same: ' ',
  add: '+',
  remove: '−',
  change: '~',
  replace: '⇄',
  move: '↕',
  shadowed: '!',
  ignored: '⊘',
};

/** Hover text of a line symbol, where the symbol alone is unclear. */
const LINE_TITLE: Partial<Record<LineKind, string>> = {
  ignored: 'Ignored by a rule',
};

const OP_KINDS: ReadonlySet<string> = new Set(['add', 'remove', 'change', 'replace', 'move']);

export function prefersReducedMotion(): boolean {
  return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

function shownKind(kind: LineKind, hidden: ReadonlySet<OpKind>): LineKind {
  return OP_KINDS.has(kind) && hidden.has(kind as OpKind) ? 'same' : kind;
}

function LineText({ line, doc }: { line: Line; doc: DocId }) {
  if (line.cut === null) return <>{line.text}</>;
  const cut = splitCut(line.text);
  if (!cut) return <>{line.text}</>;
  const full = app.fullTexts.value.get(`${doc}:${line.cut}`);
  if (full !== undefined) return <>{spliceFull(cut, full)}</>;
  const node = line.cut;
  return (
    <>
      {cut.before}
      <button
        type="button"
        class="cut-marker"
        title="Show the full text"
        onClick={(e) => {
          e.stopPropagation();
          app.fullText(doc, node);
        }}
      >
        {cut.marker}
      </button>
      {cut.after}
    </>
  );
}

interface CellProps {
  row: Row;
  line: Line | null;
  side: 'l' | 'r';
  doc: DocId;
  focusable: boolean;
  /** Unified view: the symbol to show instead of the line's own (− or +). */
  sym?: string | undefined;
  /** Whether the fold toggle (▾) shows on this line. */
  showOpen?: boolean;
}

function FoldText({ row, line, focusable }: { row: Row; line: Line; focusable: boolean }) {
  const fold = row.fold;
  if (!fold) return null;
  return (
    <button
      type="button"
      class="fold-btn"
      tabIndex={focusable ? 0 : -1}
      aria-label={`Expand ${fold.text.replace('▸ ', '')}`}
      onClick={() => {
        app.expand(fold.id);
      }}
    >
      ▸ {line.text}
    </button>
  );
}

function Cell({ row, line, side, doc, focusable, sym, showOpen = true }: CellProps) {
  if (!line) return <div class="line filler" aria-hidden="true" />;
  const kind = shownKind(line.kind, app.hidden.value);
  const badge = row.badge ? row.badge[side] : null;
  const open = showOpen ? row.open : null;
  return (
    <div class={`line k-${kind}`}>
      <span class="ln">{line.n}</span>
      <span
        class="sym"
        role={kind === 'same' ? undefined : 'img'}
        aria-label={kind === 'same' ? undefined : kind}
        aria-hidden={kind === 'same' ? 'true' : undefined}
        title={LINE_TITLE[kind]}
      >
        {sym ?? LINE_SYMBOL[kind]}
      </span>
      <span class="code" style={{ paddingLeft: `${line.depth * 2}ch` }}>
        {open !== null && (
          <button
            type="button"
            class="fold-toggle"
            tabIndex={focusable ? 0 : -1}
            aria-label="Collapse"
            onClick={() => {
              app.collapse(open);
            }}
          >
            ▾
          </button>
        )}
        {row.fold ? <FoldText row={row} line={line} focusable={focusable} /> : <LineText line={line} doc={doc} />}
        {badge && <span class="badge">{badge}</span>}
        {line.kind === 'shadowed' && (
          <span class="badge badge-warn" title="Duplicate key; the last occurrence is used">
            W002
          </span>
        )}
      </span>
    </div>
  );
}

function rowClass(i: number, row: Row | undefined): string {
  let cls = 'row';
  if (app.highlight.value === i) cls += ' highlight';
  if (row?.op !== null && row?.op !== undefined && row.op === app.current.value) cls += ' current';
  return cls;
}

/** Widest line (in characters) among the rendered rows. */
function widthOf(rows: readonly (Row | undefined)[]): number {
  let max = 0;
  for (const r of rows) {
    for (const l of [r?.l, r?.r]) if (l) max = Math.max(max, l.depth * 2 + l.text.length + 16);
  }
  return max;
}

function useViewport(ref: { current: HTMLElement | null }): [Viewport, (v: Viewport) => void] {
  const [vp, setVp] = useState<Viewport>({ scrollTop: 0, height: 400 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => {
      setVp({ scrollTop: el.scrollTop, height: el.clientHeight });
    });
    ro.observe(el);
    return () => {
      ro.disconnect();
    };
  }, [ref]);
  return [vp, setVp];
}

// The scroll position carried across a switch of view: the row at the top.
let topRowOf: (() => number) | null = null;
let anchorRow: number | null = null;

/** Switches the view (a stored choice), keeping the row at the top in view. */
export function switchViewMode(mode: ViewMode): void {
  if (mode === viewMode.value) return;
  anchorRow = topRowOf?.() ?? null;
  chooseViewMode(mode);
}

/** The scroll position that puts `row` at the top of a view `viewH` high. */
function topAligned(row: number, viewH: number, total: number): number {
  return scrollTopFor(row + (viewH / ROW_H - 1) / 2, viewH, total, ROW_H);
}

/** The results view: split panes or one unified pane. */
export function DiffView({ dimmed }: { dimmed: boolean }) {
  return viewMode.value === 'unified' ? <UnifiedView dimmed={dimmed} /> : <SplitView dimmed={dimmed} />;
}

/** Two panes scrolled together, vertically and horizontally (SPEC §14.5). */
function SplitView({ dimmed }: { dimmed: boolean }) {
  const left = useRef<HTMLDivElement>(null);
  const right = useRef<HTMLDivElement>(null);
  const [vp, setVp] = useViewport(left);
  const width = useRef(0);
  const programmatic = useRef(0);
  const frame = useRef(0);
  track(app.rows.tick.value);
  const total = app.totalRows.value;
  const win = virtualWindow(vp, total, ROW_H);
  const rows: (Row | undefined)[] = [];
  for (let i = win.first; i < win.end; i++) rows.push(app.rows.row(i));
  // The content keeps the widest width seen for this result.
  const widthFor = useRef<unknown>(null);
  if (widthFor.current !== app.summary.value) {
    widthFor.current = app.summary.value;
    width.current = 0;
  }
  width.current = Math.max(width.current, widthOf(rows));

  useEffect(() => {
    const mine = (app.scrollToRow = (row: number) => {
      const l = left.current;
      const r = right.current;
      if (!l || !r) return;
      const top = scrollTopFor(row, l.clientHeight, app.totalRows.value, ROW_H);
      const behavior = prefersReducedMotion() ? 'auto' : 'smooth';
      programmatic.current = Date.now() + 800;
      l.scrollTo({ top, behavior });
      r.scrollTo({ top, behavior });
    });
    return () => {
      // A view that replaced this one on a switch has already set its own.
      if (app.scrollToRow === mine) app.scrollToRow = null;
    };
  }, []);

  useLayoutEffect(() => {
    const l = left.current;
    const r = right.current;
    if (l && r && anchorRow !== null) {
      const top = topAligned(anchorRow, l.clientHeight, app.totalRows.value);
      l.scrollTop = top;
      r.scrollTop = top;
      setVp({ scrollTop: l.scrollTop, height: l.clientHeight });
    }
    anchorRow = null;
    topRowOf = () => {
      const el = left.current;
      return el ? Math.floor(topRow(el.scrollTop, el.clientHeight, app.totalRows.value, ROW_H)) : 0;
    };
    return () => {
      topRowOf = null;
    };
  }, []);

  const onScroll = (from: HTMLDivElement | null, to: HTMLDivElement | null) => {
    if (!from || !to) return;
    if (Date.now() > programmatic.current) {
      if (to.scrollTop !== from.scrollTop) to.scrollTop = from.scrollTop;
      if (to.scrollLeft !== from.scrollLeft) to.scrollLeft = from.scrollLeft;
    }
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => {
      setVp({ scrollTop: from.scrollTop, height: from.clientHeight });
    });
  };

  const pane = (side: 'l' | 'r', ref: typeof left, other: typeof left) => (
    <div
      class="pane"
      ref={ref}
      role="region"
      tabIndex={0}
      aria-label={side === 'l' ? 'Original (results)' : 'Modified (results)'}
      data-testid={side === 'l' ? 'pane-left' : 'pane-right'}
      onScroll={() => {
        onScroll(ref.current, other.current);
      }}
    >
      <div class="pane-content" style={{ height: `${win.height}px`, minWidth: `${width.current}ch` }}>
        {rows.map((row, k) => {
          const i = win.first + k;
          return (
            <div key={i} class={rowClass(i, row)} data-row={i} style={{ top: `${win.top(i)}px` }}>
              {row ? (
                <Cell
                  row={row}
                  line={row[side]}
                  side={side}
                  doc={side === 'l' ? 'A' : 'B'}
                  focusable={side === 'l' || row.l === null}
                />
              ) : (
                <div class="line loading" />
              )}
            </div>
          );
        })}
      </div>
    </div>
  );

  return (
    <div class={dimmed ? 'diff-view dimmed' : 'diff-view'} data-testid="diff-view">
      {pane('l', left, right)}
      {pane('r', right, left)}
    </div>
  );
}

/** Which side of a row a unified line shows. */
function unifiedSide(row: Row, pair: boolean, sub: number): 'l' | 'r' {
  if (pair) return sub === 0 ? 'l' : 'r';
  if (row.fold) return row.l ? 'l' : 'r';
  return row.r ? 'r' : 'l';
}

interface UnifiedLine {
  i: number;
  sub: number;
  row: Row | undefined;
}

/** One pane of stacked lines: unchanged lines once, a changed row as its old
 *  line (−) then its new one (+). Lines are indexed across rows, so the fixed
 *  row height and the window of rendered lines work as in the split view. */
function UnifiedView({ dimmed }: { dimmed: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const [vp, setVp] = useViewport(ref);
  const cache = app.rows;
  track(cache.tick.value);
  const hidden = app.hidden.value;
  const totalRows = app.totalRows.value;
  const extras = useRef(new Map<number, { rows: readonly Row[]; hidden: ReadonlySet<OpKind>; n: number }>());
  const index = buildIndex(totalRows, (p) => {
    const rows = cache.page(p);
    if (!rows) return 0;
    let e = extras.current.get(p);
    if (e?.rows !== rows || e.hidden !== hidden) {
      e = { rows, hidden, n: pageExtras(rows, hidden) };
      extras.current.set(p, e);
    }
    return e.n;
  });
  const win = virtualWindow(vp, index.total, ROW_H);
  const lines: UnifiedLine[] = [];
  const start = locate(index, win.first, totalRows, (p) => cache.page(p), hidden);
  let u = win.first;
  for (let i = start.row, sub = start.sub; u < win.end && i < totalRows; i++, sub = 0) {
    const row = cache.row(i);
    const n = row ? linesOf(row, hidden) : 1;
    for (let s = sub; s < n && u < win.end; s++, u++) lines.push({ i, sub: s, row });
  }
  const rowsShown = lines.map((x) => x.row);
  const widthFor = useRef<unknown>(null);
  const width = useRef(0);
  if (widthFor.current !== app.summary.value) {
    widthFor.current = app.summary.value;
    width.current = 0;
  }
  width.current = Math.max(width.current, widthOf(rowsShown));

  // What the callbacks below see of the latest render.
  const latest = useRef({ index, totalRows, hidden });
  latest.current = { index, totalRows, hidden };
  // A row to bring into view; kept until its page is loaded, since the
  // lines above it are only counted then.
  const pending = useRef<{ row: number; center: boolean } | null>(null);
  const lastTop = useRef<number | null>(null);
  const go = (row: number, center: boolean, behavior: ScrollBehavior): void => {
    const el = ref.current;
    if (!el) return;
    const { index: ix, totalRows: total, hidden: h } = latest.current;
    const line = lineOf(ix, row, (p) => cache.page(p), h);
    const top = center
      ? scrollTopFor(line, el.clientHeight, ix.total, ROW_H)
      : topAligned(line, el.clientHeight, ix.total);
    // Not again for the same position: a repeated scroll cuts off one still
    // running, which then ends elsewhere.
    if (behavior === 'smooth' || lastTop.current !== top) el.scrollTo({ top, behavior });
    lastTop.current = top;
    const loaded = cache.page(Math.floor(row / ROW_PAGE)) !== undefined;
    pending.current = loaded || total === 0 ? null : { row, center };
  };

  useLayoutEffect(() => {
    const mine = (app.scrollToRow = (row: number) => {
      go(row, true, prefersReducedMotion() ? 'auto' : 'smooth');
    });
    if (anchorRow !== null) go(anchorRow, false, 'auto');
    anchorRow = null;
    topRowOf = () => {
      const el = ref.current;
      if (!el) return 0;
      const { index: ix, totalRows: total, hidden: h } = latest.current;
      const u0 = Math.floor(topRow(el.scrollTop, el.clientHeight, ix.total, ROW_H));
      return locate(ix, u0, total, (p) => cache.page(p), h).row;
    };
    return () => {
      if (app.scrollToRow === mine) app.scrollToRow = null;
      topRowOf = null;
    };
  }, []);
  // Once the page of a pending row has loaded, its line index is exact.
  useLayoutEffect(() => {
    const p = pending.current;
    if (p && cache.page(Math.floor(p.row / ROW_PAGE))) go(p.row, p.center, 'auto');
  });

  const frame = useRef(0);
  return (
    <div class={dimmed ? 'diff-view unified dimmed' : 'diff-view unified'} data-testid="diff-view">
      <div
        class="pane"
        ref={ref}
        role="region"
        tabIndex={0}
        aria-label="Changes (unified results)"
        data-testid="pane-unified"
        onScroll={(e) => {
          const el = e.currentTarget;
          cancelAnimationFrame(frame.current);
          frame.current = requestAnimationFrame(() => {
            setVp({ scrollTop: el.scrollTop, height: el.clientHeight });
          });
        }}
      >
        <div class="pane-content" style={{ height: `${win.height}px`, minWidth: `${width.current}ch` }}>
          {lines.map(({ i, sub, row }, k) => {
            const top = `${win.top(win.first + k)}px`;
            if (!row) {
              return (
                <div key={`${i}:${sub}`} class="row" data-row={i} style={{ top }}>
                  <div class="line loading" />
                </div>
              );
            }
            const pair = isPair(row, hidden);
            const side = unifiedSide(row, pair, sub);
            const line = row[side];
            return (
              <div key={`${i}:${sub}`} class={rowClass(i, row)} data-row={i} style={{ top }}>
                <Cell
                  row={row}
                  line={line}
                  side={side}
                  doc={side === 'l' ? 'A' : 'B'}
                  focusable
                  sym={pair ? (sub === 0 ? '−' : '+') : undefined}
                  showOpen={sub === 0}
                />
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

/** One-pane view of a single document (file card "View", SPEC §14.7). */
export function PaneView({ doc, cache }: { doc: DocId; cache: RowCache }) {
  const ref = useRef<HTMLDivElement>(null);
  const [vp, setVp] = useViewport(ref);
  track(cache.tick.value);
  const total = Math.max(0, cache.total);
  const win = virtualWindow(vp, total, ROW_H);
  const rows: (Row | undefined)[] = [];
  for (let i = win.first; i < win.end; i++) rows.push(cache.row(i));
  const width = widthOf(rows);
  return (
    <div
      class="pane single"
      ref={ref}
      role="region"
      tabIndex={0}
      aria-label="Formatted document"
      data-testid="pane-view"
      onScroll={(e) => {
        const el = e.currentTarget;
        setVp({ scrollTop: el.scrollTop, height: el.clientHeight });
      }}
    >
      <div class="pane-content" style={{ height: `${win.height}px`, minWidth: `${width}ch` }}>
        {rows.map((row, k) => {
          const i = win.first + k;
          return (
            <div key={i} class="row" style={{ top: `${win.top(i)}px` }}>
              {row ? <Cell row={row} line={row.l} side="l" doc={doc} focusable /> : <div class="line loading" />}
            </div>
          );
        })}
      </div>
    </div>
  );
}
