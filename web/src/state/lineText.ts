// Display strings cut at 2,000 characters end with `… (+N chars)` (SPEC
// §14.1). The marker is clickable; the full text is fetched in pieces.

const MARKER = /… \(\+[\d,]+ chars\)/g;
export const DISPLAY_CHARS = 2_000;

export interface CutLine {
  /** Text before the marker (key and the first 2,000 characters). */
  before: string;
  marker: string;
  /** Text after the marker (a trailing comma). */
  after: string;
}

/** Splits a line at its last cut marker; `null` if it has none. */
export function splitCut(text: string): CutLine | null {
  let last: RegExpExecArray | null = null;
  MARKER.lastIndex = 0;
  for (let m = MARKER.exec(text); m; m = MARKER.exec(text)) last = m;
  if (!last) return null;
  return {
    before: text.slice(0, last.index),
    marker: last[0],
    after: text.slice(last.index + last[0].length),
  };
}

/** The line with the cut value replaced by its full raw text. */
export function spliceFull(cut: CutLine, full: string): string {
  const head = Array.from(full).slice(0, DISPLAY_CHARS).join('');
  const prefix = cut.before.endsWith(head) ? cut.before.slice(0, cut.before.length - head.length) : null;
  return prefix === null ? cut.before + full.slice(head.length) + cut.after : prefix + full + cut.after;
}
