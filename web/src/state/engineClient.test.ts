// Failure restart (SPEC §16.3) with a fake worker.

import { describe, expect, it } from 'vitest';
import type { PageMessage } from '../worker/protocol';
import { EngineClient, type WorkerLike } from './engineClient';

class FakeWorker implements WorkerLike {
  sent: PageMessage[] = [];
  terminated = false;
  onmessage: ((event: MessageEvent) => void) | null = null;
  onerror: ((event: ErrorEvent) => void) | null = null;

  postMessage(message: unknown): void {
    this.sent.push(message as PageMessage);
  }
  terminate(): void {
    this.terminated = true;
  }
  crash(): void {
    this.onerror?.({ preventDefault: () => undefined } as ErrorEvent);
  }
}

function setup() {
  const workers: FakeWorker[] = [];
  let t = 0;
  const events: string[] = [];
  const client = new EngineClient({
    createWorker: () => {
      const w = new FakeWorker();
      workers.push(w);
      return w;
    },
    onMessage: () => undefined,
    onRestart: () => events.push('restart'),
    onFatal: () => events.push('fatal'),
    now: () => t,
  });
  return {
    client,
    workers,
    events,
    advance: (ms: number) => {
      t += ms;
    },
  };
}

const decode = (msg: PageMessage) =>
  msg.type === 'text' ? new TextDecoder().decode(msg.bytes) : null;

describe('EngineClient', () => {
  it('restarts the worker and re-sends inputs, options and compare', () => {
    const { client, workers, events, advance } = setup();
    let editor = '{"a":1}';
    const pasted = new TextEncoder().encode('[1,2]').buffer;
    const file = new Blob(['[3]']);
    client.setOptions('{"numberTolerance":{"mode":"abs","epsilon":0.1}}');
    client.setSortKeys(true);
    client.setInput('A', { kind: 'editor', getText: () => editor });
    client.setInput('B', { kind: 'pasted', bytes: pasted });
    client.compare();
    expect(workers[0]!.sent.map((m) => m.type)).toEqual([
      'options',
      'sortKeys',
      'text',
      'text',
      'compare',
    ]);
    // The retained copy is not the transferred buffer.
    expect(pasted.byteLength).toBe(5);

    editor = '{"a":2}';
    advance(60_000);
    workers[0]!.crash();
    expect(workers[0]!.terminated).toBe(true);
    expect(events).toEqual(['restart']);
    const resent = workers[1]!.sent;
    expect(resent.map((m) => m.type)).toEqual(['options', 'sortKeys', 'text', 'text', 'compare']);
    expect(decode(resent[2]!)).toBe('{"a":2}');
    expect(decode(resent[3]!)).toBe('[1,2]');

    // Swapped inputs are re-sent in their new places; files by handle.
    client.setInput('A', { kind: 'file', file });
    client.swap();
    advance(10_001);
    workers[1]!.crash();
    expect(events).toEqual(['restart', 'restart']);
    const third = workers[2]!.sent;
    expect(third.map((m) => m.type)).toEqual(['options', 'sortKeys', 'text', 'file']);
    expect(third[3]).toMatchObject({ type: 'file', doc: 'B', file });
    expect(client.failed).toBe(false);
  });

  it('stops after a second failure within 10 s', () => {
    const { client, workers, events, advance } = setup();
    client.setInput('A', { kind: 'empty' });
    workers[0]!.crash();
    advance(9_999);
    workers[1]!.crash();
    expect(events).toEqual(['restart', 'fatal']);
    expect(workers).toHaveLength(2);
    expect(workers[1]!.terminated).toBe(true);
    expect(client.failed).toBe(true);
    client.compare(); // dropped, no throw
  });

  it('numbers requests and ignores errors from replaced workers', () => {
    const { client, workers, events } = setup();
    expect(client.request({ type: 'rows', start: 0, count: 10 })).toBe(1);
    expect(client.request({ type: 'exportPatch' })).toBe(2);
    expect(workers[0]!.sent[1]).toEqual({ type: 'exportPatch', req: 2 });
    workers[0]!.crash();
    workers[0]!.crash();
    expect(events).toEqual(['restart']);
  });

  it('mirrors the worker generations through inputs, swap and restart', () => {
    const { client, workers } = setup();
    client.setInput('A', { kind: 'pasted', bytes: new ArrayBuffer(1) });
    client.setInput('B', { kind: 'empty' });
    client.setInput('A', { kind: 'pasted', bytes: new ArrayBuffer(2) });
    expect([client.genOf('A'), client.genOf('B')]).toEqual([3, 2]);
    client.swap();
    expect([client.genOf('A'), client.genOf('B')]).toEqual([2, 3]);
    expect(client.compareRequested).toBe(false);
    client.compare();
    expect(client.compareRequested).toBe(true);
    workers[0]!.crash();
    // The new worker counts from zero again: A then B are re-sent.
    expect([client.genOf('A'), client.genOf('B')]).toEqual([1, 2]);
  });

  it('retains a replacement input without sending it', () => {
    const { client, workers } = setup();
    client.setInput('A', { kind: 'editor', getText: () => 'old' });
    const before = workers[0]!.sent.length;
    client.retain('A', { kind: 'editor', getText: () => '"new"' });
    expect(workers[0]!.sent.length).toBe(before);
    workers[0]!.crash();
    expect(workers[1]!.sent.map(decode)).toContain('"new"');
  });
});
