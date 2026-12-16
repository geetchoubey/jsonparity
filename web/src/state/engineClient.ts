// Page-side engine client (SPEC §16.3). Owns the worker, retains every
// input so it can be re-sent, and restarts the worker after a failure.
// Framework-agnostic: the UI subscribes through the callbacks.

import type { DocId, PageMessage, WorkerMessage } from '../worker/protocol';

/** The part of `Worker` the client uses (a fake in tests). */
export interface WorkerLike {
  postMessage(message: unknown, transfer: Transferable[]): void;
  terminate(): void;
  onmessage: ((event: MessageEvent) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
}

/** An input as the page retains it for re-sending. */
export type RetainedInput =
  | { kind: 'empty' }
  /** Editor content, read again from the editor on restart. */
  | { kind: 'editor'; getText: () => string }
  /** A pasted-data card or URL value: a retained copy of the bytes. */
  | { kind: 'pasted'; bytes: ArrayBuffer }
  | { kind: 'file'; file: Blob };

export interface EngineClientOptions {
  createWorker: () => WorkerLike;
  onMessage: (msg: WorkerMessage) => void;
  /** Toast "The engine restarted after an internal error (E900)." */
  onRestart?: () => void;
  /** Second failure within the window: persistent E900 with "Reload page". */
  onFatal?: () => void;
  now?: () => number;
}

/** A second failure within this window is fatal. */
export const RESTART_WINDOW_MS = 10_000;

type RequestMessage = Extract<PageMessage, { req: number }>;
type DistributiveOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;

export class EngineClient {
  private worker: WorkerLike | null;
  private readonly inputs: [RetainedInput, RetainedInput] = [{ kind: 'empty' }, { kind: 'empty' }];
  private options = '';
  private sortKeys = false;
  /** Compare requested since the last input change (re-sent on restart). */
  private compareWanted = false;
  private lastFailure = -Infinity;
  /** Mirror of the worker's generations (SPEC §16.2): one counter shared by
   *  A and B, bumped by every `text`/`file`/`clear`, swapped by `swap`. */
  private readonly gens: [number, number] = [0, 0];
  private lastGen = 0;
  private nextReq = 1;
  private readonly now: () => number;

  constructor(private readonly opts: EngineClientOptions) {
    this.now = opts.now ?? (() => performance.now());
    this.worker = this.spawn();
  }

  /** The generation the worker gives `doc`'s current input; `progress` and
   *  `ready` with another generation are stale. */
  genOf(doc: DocId): number {
    return this.gens[index(doc)];
  }

  /** A compare was requested since the last input change, so `options` and
   *  `swap` re-run the diff in the worker. */
  get compareRequested(): boolean {
    return this.compareWanted;
  }

  /** The engine failed twice within the window and was not restarted. */
  get failed(): boolean {
    return this.worker === null;
  }

  // ----- inputs ---------------------------------------------------------------------

  setInput(doc: DocId, input: RetainedInput): void {
    this.inputs[index(doc)] = input;
    this.compareWanted = false;
    this.sendInput(doc, input);
  }

  swap(): void {
    this.inputs.reverse();
    this.gens.reverse();
    this.send({ type: 'swap' });
  }

  /** Replaces the retained input of `doc` without sending it (e.g. after
   *  `swap`, when the editors exchanged their text). */
  retain(doc: DocId, input: RetainedInput): void {
    this.inputs[index(doc)] = input;
  }

  setOptions(json: string): void {
    this.options = json;
    this.send({ type: 'options', json });
  }

  setSortKeys(on: boolean): void {
    this.sortKeys = on;
    this.send({ type: 'sortKeys', on });
  }

  compare(): void {
    this.compareWanted = true;
    this.send({ type: 'compare' });
  }

  /** Sends a request with a fresh `req` id and returns it. */
  request(msg: DistributiveOmit<RequestMessage, 'req'>): number {
    const req = this.nextReq++;
    this.send({ ...msg, req });
    return req;
  }

  /** Sends any message (dropped once the engine has failed for good). */
  send(msg: PageMessage, transfer: Transferable[] = []): void {
    this.worker?.postMessage(msg, transfer);
  }

  dispose(): void {
    this.worker?.terminate();
    this.worker = null;
  }

  // ----- worker lifecycle -----------------------------------------------------------

  private spawn(): WorkerLike {
    const worker = this.opts.createWorker();
    worker.onmessage = (event: MessageEvent) => {
      this.opts.onMessage(event.data as WorkerMessage);
    };
    worker.onerror = (event: ErrorEvent) => {
      event.preventDefault();
      this.onFailure(worker);
    };
    return worker;
  }

  private onFailure(worker: WorkerLike): void {
    if (worker !== this.worker) return;
    worker.terminate();
    const t = this.now();
    if (t - this.lastFailure < RESTART_WINDOW_MS) {
      this.worker = null;
      this.opts.onFatal?.();
      return;
    }
    this.lastFailure = t;
    this.worker = this.spawn();
    this.lastGen = 0;
    this.gens[0] = 0;
    this.gens[1] = 0;
    this.resend();
    this.opts.onRestart?.();
  }

  /** Re-sends options and both inputs to a new worker. */
  private resend(): void {
    if (this.options !== '') this.send({ type: 'options', json: this.options });
    if (this.sortKeys) this.send({ type: 'sortKeys', on: true });
    this.sendInput('A', this.inputs[0]);
    this.sendInput('B', this.inputs[1]);
    if (this.compareWanted) this.send({ type: 'compare' });
  }

  private sendInput(doc: DocId, input: RetainedInput): void {
    this.gens[index(doc)] = ++this.lastGen;
    switch (input.kind) {
      case 'empty':
        this.send({ type: 'clear', doc });
        return;
      case 'editor': {
        const bytes = new TextEncoder().encode(input.getText()).buffer;
        this.send({ type: 'text', doc, bytes }, [bytes]);
        return;
      }
      case 'pasted': {
        const bytes = input.bytes.slice(0);
        this.send({ type: 'text', doc, bytes }, [bytes]);
        return;
      }
      case 'file':
        this.send({ type: 'file', doc, file: input.file });
        return;
    }
  }
}

function index(doc: DocId): 0 | 1 {
  return doc === 'A' ? 0 : 1;
}
