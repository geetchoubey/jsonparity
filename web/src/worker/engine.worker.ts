// The engine worker (SPEC §4, §16): owns the WASM engine and both documents.
// Messages that arrive while WASM compiles are queued.

import { createWorkerHost, type WorkerHost } from './host';
import type { PageMessage, WorkerMessage } from './protocol';
import { loadEngine } from './wasm';

declare const self: DedicatedWorkerGlobalScope;

let host: WorkerHost | null = null;
const queue: PageMessage[] = [];

/** Rethrown outside any promise so the page's `worker.onerror` fires and
 *  restarts the worker (SPEC §16.3). */
function fatal(error: unknown): void {
  setTimeout(() => {
    throw error instanceof Error ? error : new Error(String(error));
  });
}

self.onmessage = (event: MessageEvent<PageMessage>) => {
  if (host) host.handle(event.data);
  else queue.push(event.data);
};

loadEngine().then(
  ({ createEngine, detectEncoding }) => {
    const h = createWorkerHost({
      engine: createEngine(),
      detectEncoding,
      post: (msg: WorkerMessage) => {
        self.postMessage(msg);
      },
      fatal,
    });
    host = h;
    for (const msg of queue.splice(0)) h.handle(msg);
  },
  fatal,
);
