// Fixed-height virtualization with a capped scroll height: browsers limit
// element heights (Firefox to about 17.9 million px), so above the cap the
// scroll position maps proportionally onto row indices.

export const MAX_SCROLL_PX = 8_000_000;

export interface Viewport {
  scrollTop: number;
  height: number;
}

export interface VirtualWindow {
  /** First and last (exclusive) rows to render. */
  first: number;
  end: number;
  /** Total spacer height. */
  height: number;
  /** Top of row `i` in content coordinates. */
  top: (i: number) => number;
}

export function contentHeight(total: number, rowH: number): number {
  return Math.min(total * rowH, MAX_SCROLL_PX);
}

/** The fractional row index at the top of the viewport. */
export function topRow(scrollTop: number, viewH: number, total: number, rowH: number): number {
  const full = total * rowH;
  const height = contentHeight(total, rowH);
  if (full <= height) return scrollTop / rowH;
  const maxScroll = Math.max(1, height - viewH);
  const maxRow = Math.max(0, total - viewH / rowH);
  return (Math.min(scrollTop, maxScroll) / maxScroll) * maxRow;
}

export function virtualWindow(
  v: Viewport,
  total: number,
  rowH: number,
  overscan = 8,
): VirtualWindow {
  const exact = topRow(v.scrollTop, v.height, total, rowH);
  const first = Math.max(0, Math.floor(exact) - overscan);
  const end = Math.min(total, Math.ceil(exact + v.height / rowH) + overscan);
  return {
    first,
    end,
    height: contentHeight(total, rowH),
    top: (i) => v.scrollTop + (i - exact) * rowH,
  };
}

/** The scroll position that shows `row` near the middle of the viewport. */
export function scrollTopFor(row: number, viewH: number, total: number, rowH: number): number {
  const visible = viewH / rowH;
  // The row's top so that the row is centred.
  const target = Math.max(0, row - (visible - 1) / 2);
  const full = total * rowH;
  const height = contentHeight(total, rowH);
  if (full <= height) return Math.min(target * rowH, Math.max(0, full - viewH));
  const maxScroll = Math.max(1, height - viewH);
  const maxRow = Math.max(1, total - visible);
  return Math.min(maxScroll, (Math.min(target, maxRow) / maxRow) * maxScroll);
}
