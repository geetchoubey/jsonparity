// Size rules of the UI (SPEC §6.1, §6.3, §13, §15.2).

const MiB = 1024 * 1024;

/** Pastes and decoded URL values above this become a pasted-data card. */
export const EDITOR_MAX_BYTES = 5 * MiB;
/** Format is offered for editor content up to this size. */
export const FORMAT_MAX_BYTES = 5 * MiB;
/** Both documents at most this size: live diff. */
export const LIVE_DIFF_MAX_BYTES = 1 * MiB;
/** Copy JSON Patch is offered up to this size. */
export const COPY_PATCH_MAX_BYTES = 10 * MiB;
export const LIVE_DIFF_DELAY_MS = 150;
export const TYPING_DEBOUNCE_MS = 250;
export const HIGHLIGHT_MS = 1_500;

/** The UTF-8 size the live-diff rule goes by (SPEC §15.2): known only once
 *  a document has parsed. While it is read, or after it failed, its raw
 *  size says nothing (a file that turns out not to be JSON, or UTF-16, which
 *  shrinks), so it counts as 0 and never flips the UI into Compare mode. */
export function knownUtf8Bytes(d: { status: string; ready: { bytes: number } | null }): number {
  return d.status === 'ready' && d.ready ? d.ready.bytes : 0;
}

export function liveDiffApplies(bytesA: number, bytesB: number): boolean {
  return bytesA <= LIVE_DIFF_MAX_BYTES && bytesB <= LIVE_DIFF_MAX_BYTES;
}

/** Pre-parse warning: `(sizeA + sizeB) × 6 > 3 GiB`. */
export function memoryWarning(sizeA: number, sizeB: number): boolean {
  return (sizeA + sizeB) * 6 > 3 * 1024 * MiB;
}

/** UTF-8 length of a string without encoding it. */
export function utf8Length(text: string): number {
  let n = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c < 0x80) n += 1;
    else if (c < 0x800) n += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < text.length) {
      const d = text.charCodeAt(i + 1);
      if (d >= 0xdc00 && d <= 0xdfff) {
        n += 4;
        i += 1;
      } else n += 3;
    } else n += 3;
  }
  return n;
}

/** `report.json` → `report`; editor input → `jsonparity`. */
export function patchFileName(fileName: string | null): string {
  if (!fileName) return 'jsonparity.patch.json';
  const dot = fileName.lastIndexOf('.');
  const base = dot > 0 ? fileName.slice(0, dot) : fileName;
  return `${base || 'jsonparity'}.patch.json`;
}
