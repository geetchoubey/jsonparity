// Worker protocol tests (SPEC §21) with the real WASM engine in Node.

import { describe, expect, it } from 'vitest';
import { createWorkerHost, type WorkerHost } from './host';
import type {
  DiffDoneMsg,
  ErrorMsg,
  LocateResult,
  PageMessage,
  PatchChunkMsg,
  ReadyMsg,
  Row,
  RowsResultMsg,
  WorkerMessage,
} from './protocol';
import { DEFAULT_OPTIONS, O002_MESSAGE, toWire } from '../state/options';
import { loadEngine } from './wasm';

const enc = new TextEncoder();

interface Harness {
  host: WorkerHost;
  messages: WorkerMessage[];
  errors: unknown[];
  send: (msg: PageMessage) => void;
  text: (doc: 'A' | 'B', text: string | Uint8Array) => void;
  waitFor: <T extends WorkerMessage>(pred: (m: WorkerMessage) => m is T, from?: number) => Promise<T>;
  settle: (rounds?: number) => Promise<void>;
}

async function harness(): Promise<Harness> {
  const { createEngine, detectEncoding } = await loadEngine();
  const messages: WorkerMessage[] = [];
  const errors: unknown[] = [];
  let wake: (() => void)[] = [];
  const host = createWorkerHost({
    engine: createEngine(),
    detectEncoding,
    post: (m) => {
      messages.push(m);
      const w = wake;
      wake = [];
      for (const f of w) f();
    },
    fatal: (e) => errors.push(e),
  });
  const send = (msg: PageMessage) => {
    host.handle(msg);
  };
  const h: Harness = {
    host,
    messages,
    errors,
    send,
    text: (doc, text) => {
      const bytes = typeof text === 'string' ? enc.encode(text) : text;
      send({ type: 'text', doc, bytes: bytes.slice().buffer });
    },
    waitFor: async <T extends WorkerMessage>(pred: (m: WorkerMessage) => m is T, from = 0) => {
      for (;;) {
        const found = messages.slice(from).find(pred);
        if (found) return found;
        if (errors.length) throw errors[0] as Error;
        await new Promise<void>((resolve) => wake.push(resolve));
      }
    },
    settle: async (rounds = 20) => {
      for (let i = 0; i < rounds; i++) await new Promise((r) => setTimeout(r, 0));
    },
  };
  return h;
}

const isReady =
  (doc: 'A' | 'B', gen?: number) =>
  (m: WorkerMessage): m is ReadyMsg =>
    m.type === 'ready' && m.doc === doc && (gen === undefined || m.gen === gen);
const isDiffDone = (m: WorkerMessage): m is DiffDoneMsg => m.type === 'diffDone';
const isType =
  <K extends WorkerMessage['type']>(type: K, req?: number) =>
  (m: WorkerMessage): m is Extract<WorkerMessage, { type: K }> =>
    m.type === type && (req === undefined || ('req' in m && m.req === req));

/** A JSON array of `n` numbers (about 7 bytes each). */
const bigArray = (n: number, f: (i: number) => number = (i) => i) =>
  `[${Array.from({ length: n }, (_, i) => f(i)).join(',')}]`;

function utf16(text: string, littleEndian: boolean, bom: boolean): Uint8Array<ArrayBuffer> {
  const units = (bom ? '﻿' : '') + text;
  const out = new Uint8Array(units.length * 2);
  const view = new DataView(out.buffer);
  for (let i = 0; i < units.length; i++) view.setUint16(i * 2, units.charCodeAt(i), littleEndian);
  return out;
}

describe('worker protocol', () => {
  it('parses, compares and round-trips rows and locate', async () => {
    const h = await harness();
    h.text('A', '{"a":1,"keep":{"x":[1,2,3]},"list":[1,2]}');
    h.text('B', '{"a":2,"keep":{"x":[1,2,3]},"list":[1,2,3]}');
    h.send({ type: 'compare' });
    const ready = await h.waitFor(isReady('A'));
    expect(ready).toMatchObject({ ok: true, gen: 1, bytes: 41 });
    expect(ready.rootHash).toMatch(/^[0-9a-f]{32}$/);
    expect(await h.waitFor(isType('identical'))).toMatchObject({ equal: false });
    const done = await h.waitFor(isDiffDone);
    expect(done.summary.counts).toMatchObject({ change: 1, add: 1 });

    h.send({ type: 'rows', req: 1, start: 0, count: 1000 });
    const rowsMsg = await h.waitFor(isType('rowsResult', 1));
    expect(rowsMsg.total).toBe(done.summary.totalRows);
    const rows = JSON.parse(rowsMsg.json) as Row[];
    expect(rows).toHaveLength(rowsMsg.total);

    h.send({ type: 'ops', req: 2, start: 0, count: 5000 });
    const ops = JSON.parse((await h.waitFor(isType('opsResult', 2))).json) as unknown[];
    expect(ops).toHaveLength(2);
    for (let op = 0; op < ops.length; op++) {
      h.send({ type: 'locate', req: 10 + op, op });
      const loc = JSON.parse((await h.waitFor(isType('locateResult', 10 + op))).json) as LocateResult;
      expect(loc.row).not.toBeNull();
      expect(rows[loc.row!]!.op).toBe(op);
    }
    h.send({ type: 'locate', req: 99, op: 1234 });
    expect(JSON.parse((await h.waitFor(isType('locateResult', 99))).json)).toMatchObject({
      row: null,
    });

    // Expand a fold, then collapse it again.
    const fold = rows.find((r) => r.fold)!.fold!.id;
    const from = h.messages.length;
    h.send({ type: 'expand', foldId: fold });
    const expanded = await h.waitFor(isType('viewChanged'), from);
    expect(expanded.totalRows).toBeGreaterThan(rowsMsg.total);
    h.send({ type: 'rows', req: 3, start: 0, count: 1000 });
    const open = JSON.parse((await h.waitFor(isType('rowsResult', 3))).json) as Row[];
    expect(open.some((r) => r.open === fold)).toBe(true);
    const from2 = h.messages.length;
    h.send({ type: 'collapse', foldId: fold });
    expect((await h.waitFor(isType('viewChanged'), from2)).totalRows).toBe(rowsMsg.total);
    const from3 = h.messages.length;
    h.send({ type: 'sortKeys', on: true });
    expect((await h.waitFor(isType('viewChanged'), from3)).totalRows).toBe(rowsMsg.total);

    h.send({ type: 'format', req: 4, doc: 'A' });
    expect((await h.waitFor(isType('formatResult', 4))).text).toContain('  "a": 1,\n');
    h.send({ type: 'paneRows', req: 5, doc: 'B', start: 0, count: 3 });
    const pane = await h.waitFor(isType('rowsResult', 5));
    expect(pane.total).toBe(15);
    expect((JSON.parse(pane.json) as Row[])[1]!.l!.text).toBe('"a": 2,');
    h.send({ type: 'fullText', req: 6, doc: 'A', node: 0, offset: 0 });
    const piece = JSON.parse((await h.waitFor(isType('fullTextResult', 6))).json) as {
      total: number;
    };
    expect(piece.total).toBe(41);
    expect(h.errors).toEqual([]);
  });

  it('cancels a stale parse when a newer input arrives (generations)', async () => {
    const h = await harness();
    h.text('A', bigArray(1_000_000)); // ~6.9 MB: several 1 MiB slices
    await h.waitFor(isType('progress'));
    h.text('A', '[1,2]');
    const ready = await h.waitFor(isReady('A'));
    expect(ready).toMatchObject({ gen: 2, ok: true, nodes: 3 });
    await h.settle();
    expect(h.messages.filter(isReady('A'))).toHaveLength(1);
    const lastStale = h.messages.findLastIndex((m) => m.type === 'progress' && m.gen === 1);
    expect(lastStale).toBeLessThan(h.messages.indexOf(ready));
    // B never touched.
    expect(h.messages.some(isReady('B'))).toBe(false);
  });

  it('queues compare until both documents are ready', async () => {
    const h = await harness();
    h.text('A', bigArray(400_000));
    h.text('B', bigArray(400_000, (i) => (i === 7 ? -1 : i)));
    h.send({ type: 'compare' }); // both still parsing: queued
    const done = await h.waitFor(isDiffDone);
    const i = h.messages.indexOf(done);
    expect(h.messages.findIndex(isReady('A'))).toBeLessThan(i);
    expect(h.messages.findIndex(isReady('B'))).toBeLessThan(i);
    expect(done.summary.counts.change).toBe(1);

    // A new input cancels a requested compare; it isn't queued again.
    const h2 = await harness();
    h2.text('A', '[1]');
    h2.send({ type: 'compare' });
    h2.text('B', '[2]');
    await h2.waitFor(isReady('B'));
    await h2.settle();
    expect(h2.messages.some(isDiffDone)).toBe(false);
    h2.send({ type: 'compare' });
    expect((await h2.waitFor(isDiffDone)).summary.counts.change).toBe(1);
  });

  it('stops a running diff when an input changes (diffGen)', async () => {
    const h = await harness();
    h.text('A', bigArray(300_000));
    h.text('B', bigArray(300_000, (i) => (i % 3 === 0 ? -i : i)));
    h.send({ type: 'compare' });
    await h.waitFor(isType('diffProgress'));
    const from = h.messages.length;
    h.text('A', '[1]');
    await h.waitFor(isReady('A'), from);
    await h.settle();
    expect(h.messages.some(isDiffDone)).toBe(false);
    expect(h.messages.slice(from).some((m) => m.type === 'diffProgress')).toBe(false);
    expect(h.errors).toEqual([]);
  });

  it('throttles progress messages to one per 100 ms', async () => {
    let t = 0;
    const { createEngine, detectEncoding } = await loadEngine();
    const messages: WorkerMessage[] = [];
    const host = createWorkerHost({
      engine: createEngine(),
      detectEncoding,
      post: (m) => messages.push(m),
      now: () => (t += 30), // each check advances the clock by 30 ms
    });
    host.handle({ type: 'text', doc: 'A', bytes: enc.encode(bigArray(1_000_000)).buffer });
    for (let i = 0; i < 200 && !messages.some(isReady('A')); i++) {
      await new Promise((r) => setTimeout(r, 0));
    }
    const progress = messages.filter((m) => m.type === 'progress');
    // ~7 slices, one throttle check each at 30 ms apart: at most every 4th posts.
    expect(progress.length).toBeGreaterThan(0);
    expect(progress.length).toBeLessThanOrEqual(3);
  });

  it('swaps documents without re-parsing and re-diffs', async () => {
    const h = await harness();
    h.text('A', '[1]');
    h.text('B', '[1,2]');
    h.send({ type: 'compare' });
    expect((await h.waitFor(isDiffDone)).summary.counts.add).toBe(1);
    const from = h.messages.length;
    h.send({ type: 'swap' });
    const again = await h.waitFor(isDiffDone, from);
    expect(again.summary.counts).toMatchObject({ add: 0, remove: 1 });
    expect(h.messages.slice(from).some((m) => m.type === 'ready')).toBe(false);
  });

  it('swaps an in-flight parse along with its slot', async () => {
    const h = await harness();
    h.text('B', '{"x":1}');
    await h.waitFor(isReady('B'));
    h.text('A', bigArray(500_000));
    await h.waitFor(isType('progress'));
    h.send({ type: 'swap' });
    const ready = await h.waitFor(isReady('B', 2));
    expect(ready.nodes).toBe(500_001);
    h.send({ type: 'format', req: 1, doc: 'A' });
    expect((await h.waitFor(isType('formatResult', 1))).text).toBe('{\n  "x": 1\n}\n');
  });

  it('cancels a patch export when the inputs change (E030)', async () => {
    const h = await harness();
    h.text('A', bigArray(200_000));
    h.text('B', bigArray(200_000, (i) => i + 1_000_000));
    h.send({ type: 'compare' });
    await h.waitFor(isDiffDone);
    h.send({ type: 'exportPatch', req: 7 });
    const first = await h.waitFor(isType('patchChunk', 7));
    expect(first.done).toBe(false);
    h.text('A', '[]');
    const err = await h.waitFor((m): m is ErrorMsg => m.type === 'error');
    expect(err).toMatchObject({ code: 'E030', req: 7 });
    await h.settle();
    const chunks = h.messages.filter(isType('patchChunk', 7));
    expect(chunks.some((c) => c.done)).toBe(false);
  });

  it('ends a running export with E030 when a newer export starts', async () => {
    const h = await harness();
    h.text('A', bigArray(200_000));
    h.text('B', bigArray(200_000, (i) => i + 1_000_000));
    h.send({ type: 'compare' });
    await h.waitFor(isDiffDone);
    h.send({ type: 'exportPatch', req: 1 });
    await h.waitFor(isType('patchChunk', 1));
    h.send({ type: 'exportPatch', req: 2 });
    const err = await h.waitFor((m): m is ErrorMsg => m.type === 'error');
    expect(err).toMatchObject({ code: 'E030', req: 1 });
    await h.waitFor((m): m is PatchChunkMsg => isType('patchChunk', 2)(m) && m.done);
    expect(h.messages.filter(isType('patchChunk', 1)).some((c) => c.done)).toBe(false);
  });

  it('exports a complete patch in chunks', async () => {
    const h = await harness();
    h.text('A', bigArray(100_000));
    h.text('B', bigArray(100_000, (i) => (i % 2 ? i : -i - 1)));
    h.send({ type: 'compare' });
    await h.waitFor(isDiffDone);
    h.send({ type: 'exportPatch', req: 1 });
    await h.waitFor((m): m is PatchChunkMsg => isType('patchChunk', 1)(m) && m.done);
    const chunks = h.messages.filter(isType('patchChunk', 1));
    expect(chunks.length).toBeGreaterThan(2);
    const patch = JSON.parse(chunks.map((c) => c.text).join('')) as unknown[];
    expect(patch).toHaveLength(50_000);
  });

  it('reports invalid options and keeps the previous ones', async () => {
    const h = await harness();
    h.send({ type: 'options', json: '{"arrayKeys":[{"path":"items","key":{"type":"field","fields":["id"]}}]}' });
    const err = await h.waitFor((m): m is ErrorMsg => m.type === 'error');
    expect(err.code).toBe('O001');
    expect(err.diagnostics?.[0]?.code).toBe('O001');
  });

  it('reports O002 with the same message the options bar shows', async () => {
    const h = await harness();
    h.send({ type: 'options', json: '{"arrayKeys":[{"path":"$.items","key":{"type":"composite","fields":["id"]}}]}' });
    const err = await h.waitFor((m): m is ErrorMsg => m.type === 'error');
    expect(err.code).toBe('O002');
    expect(err.message).toBe(O002_MESSAGE);
  });

  it('returns key-rule suggestions with ready', async () => {
    const h = await harness();
    h.text('A', '{"users":[{"id":"u1","n":1},{"id":"u2","n":2}]}');
    const ready = await h.waitFor(isReady('A'));
    expect(ready.suggestions).toEqual([{ path: '$.users', field: 'id' }]);
  });

  it('reports parse, re-hash and diff timings, and the engine memory (SPEC §15.8)', async () => {
    const h = await harness();
    h.send({ type: 'options', json: toWire({ ...DEFAULT_OPTIONS, ignore: ['$..ts'] }) });
    h.text('A', '{"ts":1,"v":1}');
    h.text('B', '{"ts":2,"v":2}');
    h.send({ type: 'compare' });
    for (const doc of ['A', 'B'] as const) {
      const ready = await h.waitFor(isReady(doc));
      expect(ready.parseMs).toBeGreaterThanOrEqual(0);
      expect(ready.hashMs).toBeGreaterThanOrEqual(0);
    }
    const done = await h.waitFor(isDiffDone);
    expect(done.ms).toBeGreaterThanOrEqual(0);
    h.send({ type: 'stats', req: 7 });
    const stats = await h.waitFor(isType('statsResult', 7));
    expect(stats.memoryBytes).toBeGreaterThan(0);
    expect(stats.memoryBytes % 65_536).toBe(0);
  });
});

describe('ignore rules (SPEC §8.5)', () => {
  const isIdentical = isType('identical');
  /** `n` records `{"ts":…,"v":…}`: 3 nodes each, so 100k need several steps. */
  const records = (n: number, ts: (i: number) => number, v: (i: number) => number) =>
    `[${Array.from({ length: n }, (_, i) => `{"ts":${ts(i)},"v":${v(i)}}`).join(',')}]`;

  it('re-hashes on an options change without re-parsing, then runs a queued compare', async () => {
    const h = await harness();
    h.text('A', '{"a":1,"ts":1}');
    h.text('B', '{"a":1,"ts":2}');
    await h.waitFor(isReady('B'));
    expect(await h.waitFor(isIdentical)).toMatchObject({ equal: false, exceptIgnored: false });
    const from = h.messages.length;
    h.send({ type: 'options', json: '{"ignore":["$.ts"]}' });
    h.send({ type: 'compare' });
    const identical = await h.waitFor(isIdentical, from);
    expect(identical).toMatchObject({ equal: true, exceptIgnored: true });
    const done = await h.waitFor(isDiffDone, from);
    expect(h.messages.indexOf(done)).toBeGreaterThan(h.messages.indexOf(identical));
    expect(done.summary).toMatchObject({ identical: true, ignored: { A: 1, B: 1 } });
    expect(done.summary.stats.units).toBeGreaterThanOrEqual(0);
    const after = h.messages.slice(from);
    expect(after.some((m) => m.type === 'progress' || m.type === 'ready')).toBe(false);
  });

  it('reports ready hashes under the current rules', async () => {
    const h = await harness();
    h.send({ type: 'options', json: '{"ignore":["$..ts"]}' });
    h.text('A', '{"x":[{"ts":1,"k":0}]}');
    h.text('B', '{"x":[{"k":0,"ts":2}]}');
    const [a, b] = [await h.waitFor(isReady('A')), await h.waitFor(isReady('B'))];
    expect(a.rootHash).toMatch(/^[0-9a-f]{32}$/);
    expect(a.rootHash).toBe(b.rootHash);
    expect(await h.waitFor(isIdentical)).toMatchObject({ equal: true, exceptIgnored: true });
  });

  it('cancels a re-hash when a new input arrives', async () => {
    const h = await harness();
    h.text('A', records(100_000, () => 0, (i) => i));
    h.text('B', records(100_000, () => 1, (i) => i));
    await h.waitFor(isReady('B'));
    await h.waitFor(isReady('A'));
    const from = h.messages.length;
    h.send({ type: 'options', json: '{"ignore":["$[*].ts"]}' });
    h.text('A', records(3, () => 5, (i) => i));
    const ready = await h.waitFor(isReady('A'), from);
    expect(ready).toMatchObject({ ok: true, nodes: 10 });
    expect(await h.waitFor(isIdentical, from)).toMatchObject({ equal: false });
    await h.settle();
    expect(h.messages.slice(from).filter(isReady('A'))).toHaveLength(1);
    expect(h.errors).toEqual([]);
  });

  it('restarts a re-hash when the rules change again', async () => {
    const h = await harness();
    h.text('A', records(100_000, () => 0, (i) => i));
    h.text('B', records(100_000, () => 0, (i) => i + 1));
    await h.waitFor(isReady('A'));
    await h.waitFor(isReady('B'));
    const from = h.messages.length;
    h.send({ type: 'options', json: '{"ignore":["$[*].ts"]}' });
    h.send({ type: 'options', json: '{"ignore":["$[*].v"]}' });
    h.send({ type: 'compare' });
    const done = await h.waitFor(isDiffDone, from);
    expect(done.summary).toMatchObject({ identical: true, ignored: { A: 100_000, B: 100_000 } });
    const identical = h.messages.slice(from).filter(isIdentical);
    expect(identical).toEqual([{ type: 'identical', equal: true, exceptIgnored: true }]);
  });
});

describe('encodings (SPEC §6.2)', () => {
  const doc = '{"name":"Zoë 😀","list":[1,2,3]}';
  const utf8Len = enc.encode(doc).length;

  const cases: [string, Uint8Array, string | null][] = [
    ['UTF-8 BOM', new Uint8Array([0xef, 0xbb, 0xbf, ...enc.encode(doc)]), 'UTF-8'],
    ['UTF-16 LE BOM', utf16(doc, true, true), 'UTF-16 LE'],
    ['UTF-16 BE BOM', utf16(doc, false, true), 'UTF-16 BE'],
    ['UTF-16 LE', utf16(doc, true, false), null],
    ['UTF-16 BE', utf16(doc, false, false), null],
  ];

  it.each(cases)('%s is transcoded to UTF-8', async (_name, bytes, bom) => {
    const h = await harness();
    h.text('A', bytes);
    const ready = await h.waitFor(isReady('A'));
    expect(ready.ok).toBe(true);
    expect(ready.bytes).toBe(utf8Len);
    const w001 = ready.diagnostics.filter((d) => d.code === 'W001');
    expect(w001.map((d) => d.message)).toEqual(
      bom ? [`Byte order mark removed (input: ${bom})`] : [],
    );
    h.text('B', doc);
    await h.waitFor(isReady('B'));
    expect(await h.waitFor(isType('identical'))).toMatchObject({ equal: true });
  });

  it('transcodes UTF-16 larger than one slice (pairs split across slices)', async () => {
    const text = JSON.stringify({ s: '😀a'.repeat(400_000) });
    const h = await harness();
    h.text('A', utf16(text, true, true));
    h.text('B', text);
    await h.waitFor(isReady('A'));
    await h.waitFor(isReady('B'));
    expect(await h.waitFor(isType('identical'))).toMatchObject({ equal: true });
  });

  it('rejects UTF-32 with E021', async () => {
    const h = await harness();
    h.text('A', new Uint8Array([0, 0, 0, 0x5b, 0, 0, 0, 0x5d]));
    const ready = await h.waitFor(isReady('A'));
    expect(ready.ok).toBe(false);
    expect(ready.diagnostics[0]?.code).toBe('E021');
  });

  it('rejects invalid UTF-16 with E008', async () => {
    const lone = new Uint8Array([0xff, 0xfe, 0x5b, 0, 0x00, 0xd8, 0x5d, 0]);
    const odd = new Uint8Array([0x5b, 0, 0x5d]);
    for (const bytes of [lone, odd]) {
      const h = await harness();
      h.text('A', bytes);
      const ready = await h.waitFor(isReady('A'));
      expect(ready.ok).toBe(false);
      expect(ready.diagnostics.map((d) => d.code)).toContain('E008');
    }
  });

  it('reports invalid UTF-8 from the tokenizer (E008)', async () => {
    const h = await harness();
    h.text('A', new Uint8Array([0x22, 0xc3, 0x28, 0x22]));
    const ready = await h.waitFor(isReady('A'));
    expect(ready.diagnostics[0]?.code).toBe('E008');
  });
});

describe('file streaming', () => {
  it('reads File.stream() in batches with progress', async () => {
    const h = await harness();
    const text = bigArray(600_000);
    const file = new File([text], 'a.json');
    h.send({ type: 'file', doc: 'A', file });
    const ready = await h.waitFor(isReady('A'));
    expect(ready).toMatchObject({ ok: true, bytes: text.length, nodes: 600_001 });
    const progress = h.messages.filter(isType('progress'));
    expect(progress.length).toBeGreaterThan(0);
    expect(progress[0]).toMatchObject({ doc: 'A', gen: 1, bytesTotal: file.size });
  });

  it('streams UTF-16 files', async () => {
    const h = await harness();
    h.send({ type: 'file', doc: 'B', file: new File([utf16('[true]', false, true)], 'b.json') });
    const ready = await h.waitFor(isReady('B'));
    expect(ready).toMatchObject({ ok: true, bytes: 6 });
  });

  it('cancels the reader when the file is replaced', async () => {
    const h = await harness();
    let cancelled = false;
    let pulls = 0;
    const chunk = enc.encode('1,'.repeat(300_000));
    const stream = new ReadableStream<Uint8Array>({
      start(c) {
        c.enqueue(enc.encode('['));
      },
      pull(c) {
        pulls++;
        c.enqueue(chunk);
      },
      cancel() {
        cancelled = true;
      },
    });
    const endless = { size: 1e9, stream: () => stream } as unknown as Blob;
    h.send({ type: 'file', doc: 'A', file: endless });
    await h.waitFor(isType('progress'));
    h.text('A', '[0]');
    expect(await h.waitFor(isReady('A'))).toMatchObject({ gen: 2, ok: true });
    await h.settle();
    expect(cancelled).toBe(true);
    const settledPulls = pulls;
    await h.settle();
    expect(pulls).toBe(settledPulls);
  });

  it('fails the document with E023 when the file cannot be read', async () => {
    const h = await harness();
    const failing = (afterFirst: boolean) => {
      let sent = false;
      const stream = new ReadableStream<Uint8Array>({
        pull(c) {
          if (afterFirst && !sent) {
            sent = true;
            c.enqueue(enc.encode('['.repeat(10) + '1,'.repeat(600_000)));
            return;
          }
          c.error(new DOMException('gone', 'NotReadableError'));
        },
      });
      return { size: 2e6, stream: () => stream } as unknown as Blob;
    };
    h.send({ type: 'file', doc: 'A', file: failing(false) });
    h.send({ type: 'file', doc: 'B', file: failing(true) });
    const a = await h.waitFor(isReady('A'));
    const b = await h.waitFor(isReady('B'));
    expect(h.errors).toEqual([]);
    expect(a).toMatchObject({ ok: false });
    expect(a.diagnostics[0]?.code).toBe('E023');
    expect(b).toMatchObject({ ok: false });
    expect(b.diagnostics[0]?.code).toBe('E023');
  });

  it('rejects inputs of 4 GiB or more with E020', async () => {
    const h = await harness();
    const huge = {
      size: 2 ** 32,
      stream: () => new ReadableStream<Uint8Array>(),
    } as unknown as Blob;
    h.send({ type: 'file', doc: 'A', file: huge });
    const ready = await h.waitFor(isReady('A'));
    expect(ready.ok).toBe(false);
    expect(ready.diagnostics[0]?.code).toBe('E020');
  });
});

describe('rows result typing', () => {
  it('rows before any diff are empty', async () => {
    const h = await harness();
    h.send({ type: 'rows', req: 1, start: 0, count: 10 });
    const r: RowsResultMsg = await h.waitFor(isType('rowsResult', 1));
    expect(r).toMatchObject({ json: '[]', total: 0 });
  });
});
