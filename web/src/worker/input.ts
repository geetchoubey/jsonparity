// Input encodings (SPEC §6.2). Detection itself is the engine's
// (`detect_encoding`, core `encoding::detect`); this module maps its result
// to an action and transcodes UTF-16 to UTF-8 as a stream.

export interface EncodingInfo {
  /** Label used in the W001 message. */
  label: string;
  /** BOM bytes to strip (UTF-8 only; the UTF-16 decoder strips its own). */
  stripBytes: number;
  /** A BOM is present: report W001. */
  bom: boolean;
  /** `TextDecoder` label for UTF-16 input. */
  utf16: 'utf-16le' | 'utf-16be' | null;
  /** UTF-32: rejected with E021. */
  unsupported: boolean;
}

const info = (
  label: string,
  bom: boolean,
  utf16: EncodingInfo['utf16'],
  stripBytes = 0,
): EncodingInfo => ({ label, bom, utf16, stripBytes, unsupported: false });

/** Indexed by the engine's `detect_encoding` result. */
const ENCODINGS: readonly EncodingInfo[] = [
  info('UTF-8', false, null),
  info('UTF-8', true, null, 3),
  info('UTF-16 LE', false, 'utf-16le'),
  info('UTF-16 LE', true, 'utf-16le'),
  info('UTF-16 BE', false, 'utf-16be'),
  info('UTF-16 BE', true, 'utf-16be'),
  { label: 'UTF-32', bom: false, utf16: null, stripBytes: 0, unsupported: true },
];

const UTF8 = info('UTF-8', false, null);

export function encodingInfo(code: number): EncodingInfo {
  return ENCODINGS[code] ?? UTF8;
}

/** Invalid UTF-16 data (E008). */
export class TranscodeError extends Error {
  constructor() {
    super('Invalid UTF-16 byte sequence');
  }
}

/** Turns raw input chunks into UTF-8 chunks for the engine. */
export class Utf8Converter {
  private skip: number;
  private readonly decoder: TextDecoder | null;
  private readonly encoder = new TextEncoder();

  constructor(enc: EncodingInfo) {
    this.skip = enc.stripBytes;
    this.decoder = enc.utf16 ? new TextDecoder(enc.utf16, { fatal: true }) : null;
  }

  /** Converts the next raw chunk; `final` flushes the decoder. Throws
   *  [`TranscodeError`] on invalid UTF-16. */
  push(chunk: Uint8Array, final: boolean): Uint8Array {
    if (this.skip > 0) {
      const n = Math.min(this.skip, chunk.length);
      this.skip -= n;
      chunk = chunk.subarray(n);
    }
    if (!this.decoder) return chunk;
    let text: string;
    try {
      text = this.decoder.decode(chunk, { stream: !final });
    } catch {
      throw new TranscodeError();
    }
    return this.encoder.encode(text);
  }
}

/** Concatenates chunks into one buffer. */
export function concat(chunks: readonly Uint8Array[], total: number): Uint8Array {
  const [only] = chunks;
  if (chunks.length === 1 && only) return only;
  const out = new Uint8Array(total);
  let at = 0;
  for (const c of chunks) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}
