// Virtualized row rendering (SPEC §14): the two-pane results view with
// linked scrolling, and the one-pane view of a file card (§14.7).

import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { DocId, Line, LineKind, OpKind, Row } from '../worker/protocol';
import { splitCut, spliceFull } from '../state/lineText';
import type { RowCache } from '../state/rowCache';
import { app, track } from '../state/store';
import { scrollTopFor, virtualWindow, type Viewport } from '../state/virtual';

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

function Cell({ row, line, side, doc, focusable }: CellProps) {
  if (!line) return <div class="line filler" aria-hidden="true" />;
  const kind = shownKind(line.kind, app.hidden.value);
  const badge = row.badge ? row.badge[side] : null;
  const open = row.open;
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
        {LINE_SYMBOL[kind]}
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

/** Two panes scrolled together, vertically and horizontally (SPEC §14.5). */
export function DiffView({ dimmed }: { dimmed: boolean }) {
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
    app.scrollToRow = (row) => {
      const l = left.current;
      const r = right.current;
      if (!l || !r) return;
      const top = scrollTopFor(row, l.clientHeight, app.totalRows.value, ROW_H);
      const behavior = prefersReducedMotion() ? 'auto' : 'smooth';
      programmatic.current = Date.now() + 800;
      l.scrollTo({ top, behavior });
      r.scrollTo({ top, behavior });
    };
    return () => {
      app.scrollToRow = null;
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
