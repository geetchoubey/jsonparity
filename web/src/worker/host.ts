// The worker's message handler (SPEC §16), independent of the Worker global
// so it can be driven in Node: `createWorkerHost` takes the engine and a
// `post` function; `engine.worker.ts` wires it to `self`.

import { concat, encodingInfo, TranscodeError, Utf8Converter, type EncodingInfo } from './input';
import {
  DIFF_BUDGET,
  DOC_IDS,
  DOC_INDEX,
  MAX_DOC_BYTES,
  OPS_PAGE,
  PATCH_CHUNK_BYTES,
  PROGRESS_INTERVAL_MS,
  REHASH_BUDGET,
  SLICE_BYTES,
  type DocId,
  type PageMessage,
  type ReadyPayload,
  type Summary,
  type WorkerMessage,
  type Diagnostic,
} from './protocol';

/** The part of the WASM `Engine` (SPEC §17) the host uses. */
export interface EngineApi {
  reset(doc: number, sizeHint: number): void;
  feed(doc: number, bytes: Uint8Array): number;
  note_bom(doc: number, label: string): void;
  reject(doc: number, code: string, offset: number): void;
  finish(doc: number): string;
  clear(doc: number): void;
  swap(): void;
  set_options(json: string): string;
  set_sort_keys(on: boolean): number;
  roots_equal(): boolean;
  roots_equal_raw(): boolean;
  root_hash(doc: number): string;
  rehash_pending(): boolean;
  rehash_step(budget: number): number;
  diff_begin(): void;
  diff_step(budget: number): number;
  diff_units(): number;
  summary(): string;
  ops(start: number, count: number): string;
  total_rows(): number;
  rows(start: number, count: number): string;
  expand(fold: number): number;
  expand_all(): number;
  collapse(fold: number): number;
  collapse_unchanged(): number;
  locate(op: number): number;
  full_text(doc: number, node: number, offset: number): string;
  format(doc: number): string;
  pane_total(doc: number): number;
  pane_rows(doc: number, start: number, count: number): string;
  patch_begin(): void;
  patch_step(maxBytes: number): string;
  memory_bytes(): number;
}

export interface HostDeps {
  engine: EngineApi;
  /** Engine encoding detection from the first bytes (`detect_encoding`). */
  detectEncoding: (first: Uint8Array) => number;
  post: (msg: WorkerMessage) => void;
  /** Yields to the event loop so queued messages run (default: a
   *  `MessageChannel` round trip). */
  yieldTask?: () => Promise<void>;
  /** Unexpected errors (e.g. a WASM trap); the worker rethrows them so the
   *  page's `onerror` restarts it (SPEC §16.3). */
  fatal?: (error: unknown) => void;
  now?: () => number;
}

export interface WorkerHost {
  handle(msg: PageMessage): void;
}

type DocStatus = 'empty' | 'parsing' | 'ready' | 'failed';
type Slot = 0 | 1;

/** One parse: which slot it feeds (swapped by `swap`) and its generation. */
interface ParseJob {
  doc: Slot;
  gen: number;
  /** When the input arrived (`now()`), for `ready.parseMs`. */
  start: number;
}

/** Raw input delivered in batches of about 1 MiB. */
interface RawSource {
  total: number;
  next(): Promise<Uint8Array | null>;
  cancel(): void;
}

const NO_ROW = 0xffff_ffff;

/** The browser failed to read a file (E023). */
class ReadError extends Error {
  constructor(cause: unknown) {
    super('Could not read the file', { cause });
  }
}

/** `yieldTask()` (SPEC §16.2): a `MessageChannel` round trip. */
export function createYield(): () => Promise<void> {
  const channel = new MessageChannel();
  const waiting: (() => void)[] = [];
  channel.port1.onmessage = () => {
    waiting.shift()?.();
  };
  // Node: don't keep the process alive for the channel.
  (channel.port1 as { unref?: () => void }).unref?.();
  (channel.port2 as { unref?: () => void }).unref?.();
  return () =>
    new Promise<void>((resolve) => {
      waiting.push(resolve);
      channel.port2.postMessage(null);
    });
}

function bytesSource(bytes: Uint8Array): RawSource {
  let at = 0;
  return {
    total: bytes.length,
    next: () => {
      if (at >= bytes.length) return Promise.resolve(null);
      const slice = bytes.subarray(at, at + SLICE_BYTES);
      at += slice.length;
      return Promise.resolve(slice);
    },
    cancel: () => {
      at = bytes.length;
    },
  };
}

/** `file.stream()` gathered into 1 MiB batches (SPEC §16.2). */
function fileSource(file: Blob): RawSource {
  const reader = file.stream().getReader();
  let ended = false;
  return {
    total: file.size,
    next: async () => {
      const chunks: Uint8Array[] = [];
      let size = 0;
      while (!ended && size < SLICE_BYTES) {
        const { done, value } = await reader.read().catch((e: unknown) => {
          ended = true;
          throw new ReadError(e);
        });
        if (done) {
          ended = true;
        } else {
          chunks.push(value);
          size += value.length;
        }
      }
      return size === 0 ? null : concat(chunks, size);
    },
    cancel: () => {
      ended = true;
      reader.cancel().catch(() => undefined);
    },
  };
}

function throttle(now: () => number): () => boolean {
  let last = -Infinity;
  return () => {
    const t = now();
    if (t - last < PROGRESS_INTERVAL_MS) return false;
    last = t;
    return true;
  };
}

/** Bytes to reserve: the input size, 1.5× for UTF-16 (SPEC §6.3). */
function sizeHint(total: number, enc: EncodingInfo): number {
  const hint = enc.utf16 ? Math.ceil(total * 1.5) : total;
  return Math.min(hint, MAX_DOC_BYTES - 1);
}

export function createWorkerHost(deps: HostDeps): WorkerHost {
  const { engine, post } = deps;
  const yieldTask = deps.yieldTask ?? createYield();
  const now = deps.now ?? (() => performance.now());
  const fatal =
    deps.fatal ??
    ((e: unknown) => {
      throw e;
    });

  /** Current generation per slot. Drawn from one counter so generations
   *  stay unique when `swap` exchanges the slots. */
  const gen: [number, number] = [0, 0];
  let lastGen = 0;
  const status: [DocStatus, DocStatus] = ['empty', 'empty'];
  const active: [ParseJob | null, ParseJob | null] = [null, null];
  let diffGen = 0;
  /** A compare was requested for the current inputs (queued until both are ready). */
  let wantDiff = false;
  let exportToken = 0;
  /** The running re-hash loop (SPEC §8.5), shared by every waiter. */
  let hashing: Promise<void> | null = null;

  const stale = (job: ParseJob) => active[job.doc] !== job;
  const bothReady = () => status[0] === 'ready' && status[1] === 'ready';
  const run = (p: Promise<void>) => {
    p.catch(fatal);
  };

  // ----- parsing --------------------------------------------------------------------

  function startInput(docId: DocId, source: () => RawSource): void {
    const doc = DOC_INDEX[docId];
    gen[doc] = ++lastGen;
    diffGen += 1;
    wantDiff = false;
    status[doc] = 'parsing';
    const job: ParseJob = { doc, gen: gen[doc], start: now() };
    active[doc] = job;
    // Drop the old document (and any result) right away.
    engine.clear(doc);
    run(parse(job, source()));
  }

  async function parse(job: ParseJob, src: RawSource): Promise<void> {
    if (src.total >= MAX_DOC_BYTES) {
      src.cancel();
      engine.reset(job.doc, 0);
      engine.reject(job.doc, 'E020', 0);
      await finishDoc(job);
      return;
    }
    const first = await readNext(src);
    if (stale(job)) {
      src.cancel();
      return;
    }
    if (first instanceof ReadError) {
      engine.reset(job.doc, 0);
      await failRead(job, 0);
      return;
    }
    const enc = encodingInfo(first ? deps.detectEncoding(first.subarray(0, 4)) : 0);
    engine.reset(job.doc, sizeHint(src.total, enc));
    if (enc.unsupported) {
      src.cancel();
      engine.reject(job.doc, 'E021', 0);
      await finishDoc(job);
      return;
    }
    if (enc.bom) engine.note_bom(job.doc, enc.label);
    await pump(job, src, new Utf8Converter(enc), first);
  }

  /** Feeds batches with a yield after each; stops when the job is stale or
   *  the document failed. */
  async function pump(
    job: ParseJob,
    src: RawSource,
    conv: Utf8Converter,
    first: Uint8Array | null,
  ): Promise<void> {
    const progress = throttle(now);
    let raw = first;
    let rawDone = 0;
    let fed = 0;
    while (raw) {
      rawDone += raw.length;
      const res = feedChunk(job, conv, raw, false, fed);
      if (res < 0) break;
      fed += res;
      if (progress()) {
        post({
          type: 'progress',
          doc: DOC_IDS[job.doc],
          gen: job.gen,
          bytesDone: rawDone,
          bytesTotal: src.total,
        });
      }
      await yieldTask();
      if (stale(job)) {
        src.cancel();
        return;
      }
      const next = await readNext(src);
      if (stale(job)) {
        src.cancel();
        return;
      }
      if (next instanceof ReadError) {
        await failRead(job, fed);
        return;
      }
      raw = next;
    }
    if (raw) src.cancel();
    else feedChunk(job, conv, new Uint8Array(0), true, fed);
    await finishDoc(job);
  }

  /** The next batch, or the read failure (anything else is rethrown). */
  async function readNext(src: RawSource): Promise<Uint8Array | null | ReadError> {
    try {
      return await src.next();
    } catch (e) {
      if (e instanceof ReadError) return e;
      throw e;
    }
  }

  function failRead(job: ParseJob, offset: number): Promise<void> {
    engine.reject(job.doc, 'E023', offset);
    return finishDoc(job);
  }

  /** Converts and feeds one chunk. Returns the UTF-8 bytes fed, or -1 if
   *  the document failed. */
  function feedChunk(
    job: ParseJob,
    conv: Utf8Converter,
    raw: Uint8Array,
    final: boolean,
    fed: number,
  ): number {
    let utf8: Uint8Array;
    try {
      utf8 = conv.push(raw, final);
    } catch (e) {
      if (!(e instanceof TranscodeError)) throw e;
      engine.reject(job.doc, 'E008', fed);
      return -1;
    }
    if (utf8.length === 0) return 0;
    return engine.feed(job.doc, utf8) === 0 ? utf8.length : -1;
  }

  /** Ends a parse. A document is `ready` only once its hashes reflect the
   *  current ignore rules, so a successful parse re-hashes first. */
  async function finishDoc(job: ParseJob): Promise<void> {
    const payload = JSON.parse(engine.finish(job.doc)) as ReadyPayload;
    const parsed = now();
    if (payload.ok) {
      await ensureHashed();
      if (stale(job)) return;
      payload.rootHash = engine.root_hash(job.doc) || null;
    }
    const timing = { parseMs: parsed - job.start, hashMs: now() - parsed };
    active[job.doc] = null;
    status[job.doc] = payload.ok ? 'ready' : 'failed';
    post({ type: 'ready', doc: DOC_IDS[job.doc], gen: job.gen, ...payload, ...timing });
    if (!bothReady()) return;
    postIdentical();
    maybeDiff();
  }

  // ----- ignore rules ---------------------------------------------------------------

  async function rehashLoop(): Promise<void> {
    while (engine.rehash_step(REHASH_BUDGET) === 0) await yieldTask();
  }

  /** Resolves once every ready document reflects the current ignore rules.
   *  One loop serves every waiter; the engine restarts a re-hash itself
   *  when the rules or the inputs change meanwhile. */
  async function ensureHashed(): Promise<void> {
    while (engine.rehash_pending()) {
      hashing ??= rehashLoop().finally(() => {
        hashing = null;
      });
      await hashing;
    }
  }

  function postIdentical(): void {
    const equal = engine.roots_equal();
    post({ type: 'identical', equal, exceptIgnored: equal && !engine.roots_equal_raw() });
  }

  /** After the hashes changed under ready documents (options, swap during a
   *  re-hash): re-hash, then report `identical` and run a queued compare. */
  async function refreshAfterRehash(g: number): Promise<void> {
    await ensureHashed();
    if (diffGen !== g) return;
    if (bothReady()) postIdentical();
    maybeDiff();
  }

  // ----- diff -----------------------------------------------------------------------

  /** A queued compare waits for both documents and for any re-hash. */
  function maybeDiff(): void {
    if (wantDiff && bothReady() && hashing === null && !engine.rehash_pending()) startDiff();
  }

  function startDiff(): void {
    diffGen += 1;
    const g = diffGen;
    const start = now();
    engine.diff_begin();
    run(runDiff(g, start));
  }

  async function runDiff(g: number, start: number): Promise<void> {
    const progress = throttle(now);
    for (;;) {
      if (engine.diff_step(DIFF_BUDGET) === 1) {
        const summary = JSON.parse(engine.summary()) as Summary;
        post({ type: 'diffDone', summary, ms: now() - start });
        return;
      }
      if (progress()) post({ type: 'diffProgress', units: engine.diff_units() });
      await yieldTask();
      if (diffGen !== g) return;
    }
  }

  // ----- patch export ---------------------------------------------------------------

  async function exportPatch(req: number): Promise<void> {
    exportToken += 1;
    const token = exportToken;
    const g = diffGen;
    engine.patch_begin();
    for (;;) {
      const text = engine.patch_step(PATCH_CHUNK_BYTES);
      post({ type: 'patchChunk', req, text, done: text === '' });
      if (text === '') return;
      await yieldTask();
      // A newer export or an input change ends this one with E030.
      if (token !== exportToken || diffGen !== g) {
        post({
          type: 'error',
          code: 'E030',
          message: 'Export cancelled: inputs changed',
          req,
        });
        return;
      }
    }
  }

  // ----- other messages -------------------------------------------------------------

  function swap(): void {
    engine.swap();
    gen.reverse();
    status.reverse();
    active.reverse();
    for (const job of active) if (job) job.doc = job.doc === 0 ? 1 : 0;
    diffGen += 1;
    if (engine.rehash_pending()) {
      run(refreshAfterRehash(diffGen));
      return;
    }
    if (bothReady()) postIdentical();
    maybeDiff();
  }

  function clear(docId: DocId): void {
    const doc = DOC_INDEX[docId];
    gen[doc] = ++lastGen;
    diffGen += 1;
    wantDiff = false;
    status[doc] = 'empty';
    active[doc] = null;
    engine.clear(doc);
  }

  function setOptions(json: string): void {
    const result = engine.set_options(json);
    if (result !== '') {
      const diagnostics = JSON.parse(result) as Diagnostic[];
      const first = diagnostics[0];
      post({
        type: 'error',
        code: first?.code ?? 'O002',
        message: first?.message ?? 'Invalid options',
        diagnostics,
      });
      return;
    }
    diffGen += 1;
    if (engine.rehash_pending()) {
      run(refreshAfterRehash(diffGen));
      return;
    }
    maybeDiff();
  }

  const viewChanged = (totalRows: number) => {
    post({ type: 'viewChanged', totalRows });
  };

  function locate(req: number, op: number): void {
    const row = engine.locate(op);
    const json = JSON.stringify({
      row: row === NO_ROW ? null : row,
      totalRows: engine.total_rows(),
    });
    post({ type: 'locateResult', req, json });
  }

  type Handlers = { [K in PageMessage['type']]: (msg: Extract<PageMessage, { type: K }>) => void };

  const handlers: Handlers = {
    text: (m) => {
      startInput(m.doc, () => bytesSource(new Uint8Array(m.bytes)));
    },
    file: (m) => {
      startInput(m.doc, () => fileSource(m.file));
    },
    clear: (m) => {
      clear(m.doc);
    },
    swap,
    options: (m) => {
      setOptions(m.json);
    },
    sortKeys: (m) => {
      viewChanged(engine.set_sort_keys(m.on));
    },
    compare: () => {
      wantDiff = true;
      maybeDiff();
    },
    rows: (m) => {
      const json = engine.rows(m.start, m.count);
      post({ type: 'rowsResult', req: m.req, json, total: engine.total_rows() });
    },
    paneRows: (m) => {
      const doc = DOC_INDEX[m.doc];
      const json = engine.pane_rows(doc, m.start, m.count);
      post({ type: 'rowsResult', req: m.req, json, total: engine.pane_total(doc) });
    },
    expand: (m) => {
      viewChanged(m.foldId === 'all' ? engine.expand_all() : engine.expand(m.foldId));
    },
    collapse: (m) => {
      viewChanged(
        m.foldId === 'unchanged' ? engine.collapse_unchanged() : engine.collapse(m.foldId),
      );
    },
    locate: (m) => {
      locate(m.req, m.op);
    },
    ops: (m) => {
      const json = engine.ops(m.start, Math.min(m.count, OPS_PAGE));
      post({ type: 'opsResult', req: m.req, json });
    },
    fullText: (m) => {
      const json = engine.full_text(DOC_INDEX[m.doc], m.node, m.offset);
      post({ type: 'fullTextResult', req: m.req, json });
    },
    exportPatch: (m) => {
      run(exportPatch(m.req));
    },
    format: (m) => {
      post({ type: 'formatResult', req: m.req, text: engine.format(DOC_INDEX[m.doc]) });
    },
    stats: (m) => {
      post({ type: 'statsResult', req: m.req, memoryBytes: engine.memory_bytes() });
    },
  };

  return {
    handle(msg: PageMessage): void {
      try {
        const handler = handlers[msg.type] as (m: PageMessage) => void;
        handler(msg);
      } catch (e) {
        fatal(e);
      }
    },
  };
}
