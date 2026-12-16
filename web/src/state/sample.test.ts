// The built-in samples (SPEC §15.4) through the real WASM engine: each
// shows the intended kinds of change, its key rules produce keyed paths,
// and its tolerance hides the changes within it.

import { describe, expect, it } from 'vitest';
import { createWorkerHost } from '../worker/host';
import type { DiffDoneMsg, JsonResultMsg, Op, OpKind, WorkerMessage } from '../worker/protocol';
import { loadEngine } from '../worker/wasm';
import { toWire, type UiOptions } from './options';
import { SAMPLES, sampleById, type SampleId } from './sample';

interface DiffResult {
  counts: Record<OpKind, number>;
  ops: Op[];
  /** `kind path` per op, with the B path (A for removals). */
  lines: string[];
  warnings: unknown[];
}

async function diff(a: string, b: string, options: UiOptions): Promise<DiffResult> {
  const { createEngine, detectEncoding } = await loadEngine();
  const messages: WorkerMessage[] = [];
  let wake: (() => void) | null = null;
  const host = createWorkerHost({
    engine: createEngine(),
    detectEncoding,
    post: (m) => {
      messages.push(m);
      wake?.();
    },
    fatal: (e) => {
      throw e as Error;
    },
  });
  const waitFor = async <T extends WorkerMessage>(pred: (m: WorkerMessage) => m is T): Promise<T> => {
    for (;;) {
      const found = messages.find(pred);
      if (found) return found;
      await new Promise<void>((resolve) => (wake = resolve));
    }
  };
  const enc = new TextEncoder();
  host.handle({ type: 'options', json: toWire(options) });
  host.handle({ type: 'text', doc: 'A', bytes: enc.encode(a).buffer });
  host.handle({ type: 'text', doc: 'B', bytes: enc.encode(b).buffer });
  host.handle({ type: 'compare' });
  const done = await waitFor((m): m is DiffDoneMsg => m.type === 'diffDone');
  host.handle({ type: 'ops', req: 1, start: 0, count: 1000 });
  const result = await waitFor((m): m is JsonResultMsg<'opsResult'> => m.type === 'opsResult' && m.req === 1);
  const ops = JSON.parse(result.json) as Op[];
  const lines = ops.map((op) => `${op.kind} ${(op.b ?? op.a)!.path}`);
  return { counts: done.summary.counts, ops, lines, warnings: done.summary.warnings };
}

const run = (id: SampleId, override?: Partial<UiOptions>) => {
  const s = sampleById(id);
  return diff(s.a, s.b, { ...s.options, ...override });
};

const OFF: Partial<UiOptions> = { tolerance: { mode: 'off', epsilon: '1e-9' } };

/** The ops that appear only with tolerance off: the ones it hides. */
const withoutTolerance = (on: DiffResult, off: DiffResult) => off.lines.filter((l) => !on.lines.includes(l));

describe('built-in samples', () => {
  it('has three samples with valid, distinct options', () => {
    expect(SAMPLES.map((s) => s.id)).toEqual(['store', 'inventory', 'telemetry']);
    for (const s of SAMPLES) expect(toWire(s.options)).not.toBe('');
    expect(new Set(SAMPLES.map((s) => s.options.tolerance.mode))).toEqual(new Set(['abs', 'rel']));
  });

  it('Store settings: keyed users, a move, a replace; Abs 0.001 hides the rating', async () => {
    const r = await run('store');
    expect(r.counts).toEqual({ add: 2, remove: 0, change: 1, replace: 1, move: 1 });
    expect(r.lines).toEqual([
      'replace $.version',
      'add $.tags[2]',
      'move $.users[id=3]',
      'change $.users[id=1].role',
      'add $.users[id=4]',
    ]);
    expect(withoutTolerance(r, await run('store', OFF))).toEqual(['change $.rating']);
  });

  it('Inventory / orders: Composite, FirstOf and $..lineItems keys; Rel 0.001', async () => {
    const r = await run('inventory');
    expect(r.counts).toEqual({ add: 2, remove: 2, change: 5, replace: 1, move: 3 });
    expect(r.lines).toEqual([
      'change $.snapshot',
      'move $.stock[warehouse="BER",sku="KB-101"]',
      'remove $.stock[warehouse="BER",sku="HD-310"]',
      'change $.stock[warehouse="AMS",sku="KB-101"].qty',
      'add $.stock[warehouse="BER",sku="MS-220"]',
      // FirstOf shows the field each item carries.
      'change $.customers[_id="6f1e2a"].tier',
      'add $.customers[id="c-1002"]',
      'move $.orders[orderId="SO-5002"]',
      'replace $.orders[orderId="SO-5002"].shipping',
      'change $.orders[orderId="SO-5001"].status',
      'move $.orders[orderId="SO-5001"].lineItems[sku="MS-220"]',
      // 8.5 → 8.55 is 0.6%: outside the 0.1% tolerance.
      'change $.orders[orderId="SO-5001"].lineItems[sku="MS-220"].price',
      'remove $.orders[orderId="SO-5001"].lineItems[sku="HD-310"]',
    ]);
    // 19.99 → 19.999 (0.05%) and 1249.5 → 1249.9 (0.03%) are within 0.1%.
    expect(withoutTolerance(r, await run('inventory', OFF))).toEqual([
      'change $.stock[warehouse="AMS",sku="KB-101"].unitCost',
      'change $.orders[orderId="SO-5001"].total',
    ]);
    expect(r.warnings).toEqual([]);
  });

  it('Inventory / orders: without the rules, items pair by position instead', async () => {
    const r = await run('inventory', { rules: [] });
    expect(r.lines.some((l) => l.includes('='))).toBe(false);
  });

  it('Telemetry: keyed sensors, a mixed array; Abs 0.05 hides the float noise', async () => {
    const r = await run('telemetry');
    expect(r.counts).toEqual({ add: 2, remove: 2, change: 5, replace: 0, move: 1 });
    expect(r.lines).toEqual([
      'change $.firmware',
      'change $.sampledAt',
      'move $.sensors[id="h-01"]',
      'change $.sensors[id="h-01"].value',
      'change $.sensors[id="co2-01"].value',
      'remove $.sensors[id="l-01"]',
      'add $.sensors[id="p-01"]',
      // The unkeyed mixed array: aligned by content (the reordered object
      // keys of the event are equal).
      'change $.events[1]',
      'remove $.events[3]',
      'add $.events[4]',
    ]);
    expect(withoutTolerance(r, await run('telemetry', OFF))).toEqual([
      'change $.battery',
      'change $.sensors[id="t-01"].value',
      'change $.sensors[id="t-02"].value',
      'change $.calibration.offset',
      'change $.calibration.gain',
    ]);
    expect(r.warnings).toEqual([]);
    expect(sampleById('telemetry').options.sortKeys).toBe(true);
  });
});
