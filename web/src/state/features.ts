// Browser feature checks (SPEC §22), shared by the boot check in main.tsx
// and the diagnostic report (SPEC §15.8).

export type FeatureName =
  | 'wasm-simd'
  | 'bulk-memory'
  | 'module-workers'
  | 'blob-stream'
  | 'text-decoder'
  | 'message-channel'
  | 'clipboard'
  | 'ClipboardItem';

/** In report order. */
export const FEATURE_NAMES: readonly FeatureName[] = [
  'wasm-simd',
  'bulk-memory',
  'module-workers',
  'blob-stream',
  'text-decoder',
  'message-channel',
  'clipboard',
  'ClipboardItem',
];

/** Not needed to boot: module workers are probed when the worker starts,
 *  and copying falls back to `writeText` without `ClipboardItem`. */
const NOT_REQUIRED_AT_BOOT: ReadonlySet<FeatureName> = new Set(['module-workers', 'ClipboardItem']);

// Minimal modules using a SIMD instruction and `memory.copy` (bulk memory).
const SIMD_WASM = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 5, 1, 96, 0, 1, 123, 3, 2, 1, 0, 10, 10, 1, 8, 0, 65, 0, 253, 15, 253, 98, 11,
]);
const BULK_WASM = new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0, 1, 4, 1, 96, 0, 0, 3, 2, 1, 0, 5, 3, 1, 0, 1, 10, 14, 1, 12, 0, 65, 0, 65, 0, 65,
  0, 252, 10, 0, 0, 11,
]);

function wasmOk(bytes: Uint8Array<ArrayBuffer>): boolean {
  try {
    return typeof WebAssembly === 'object' && WebAssembly.validate(bytes);
  } catch {
    return false;
  }
}

/** Set once a `Worker` constructor has read `type` (see `moduleWorkerOptions`). */
let moduleWorkers = false;

/** Worker options that record whether the browser supports module
 *  workers: browsers without them never read `type`. */
export function moduleWorkerOptions(): WorkerOptions {
  return {
    get type(): 'module' {
      moduleWorkers = true;
      return 'module';
    },
  };
}

const hasClipboard = (): boolean => typeof navigator === 'object' && typeof navigator.clipboard === 'object';

const CHECKS: Record<FeatureName, () => boolean> = {
  'wasm-simd': () => wasmOk(SIMD_WASM),
  'bulk-memory': () => wasmOk(BULK_WASM),
  'module-workers': () => typeof Worker === 'function' && moduleWorkers,
  'blob-stream': () => typeof Blob === 'function' && typeof Blob.prototype.stream === 'function',
  'text-decoder': () => typeof TextDecoder === 'function',
  'message-channel': () => typeof MessageChannel === 'function',
  clipboard: hasClipboard,
  ClipboardItem: () => typeof ClipboardItem === 'function',
};

export function featureChecks(): Record<FeatureName, boolean> {
  const out = {} as Record<FeatureName, boolean>;
  for (const name of FEATURE_NAMES) out[name] = CHECKS[name]();
  return out;
}

/** Everything the app needs before it starts the worker. */
export function featuresOk(checks: Record<FeatureName, boolean> = featureChecks()): boolean {
  return (
    typeof Worker === 'function' &&
    FEATURE_NAMES.every((name) => NOT_REQUIRED_AT_BOOT.has(name) || checks[name])
  );
}

/** Whether the worker constructor read the module type. */
export function moduleWorkersOk(): boolean {
  return moduleWorkers;
}
