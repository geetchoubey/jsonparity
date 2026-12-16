// Loads the engine from the WASM bytes inlined into the bundle (SPEC §5):
// base64 → bytes → WebAssembly.compile → wasm-bindgen `initSync` with the
// compiled module. Nothing is fetched, so `connect-src 'none'` holds; using
// `initSync` (not the async default export) also keeps the glue's
// URL/fetch loading path out of the bundle.

import { detect_encoding, Engine, initSync } from '../generated/jsonparity_wasm.js';
import { wasmBase64 } from '../generated/wasm_bytes';

export interface LoadedEngine {
  createEngine: () => Engine;
  detectEncoding: (first: Uint8Array) => number;
}

export function decodeBase64(b64: string): Uint8Array<ArrayBuffer> {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

let loading: Promise<LoadedEngine> | null = null;

/** Compiles and instantiates the engine once per realm. */
export function loadEngine(): Promise<LoadedEngine> {
  loading ??= (async () => {
    const module = await WebAssembly.compile(decodeBase64(wasmBase64));
    initSync({ module });
    return {
      createEngine: () => new Engine(),
      detectEncoding: (first: Uint8Array) => detect_encoding(first),
    };
  })();
  return loading;
}
