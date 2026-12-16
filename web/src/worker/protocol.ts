// Worker protocol (SPEC §16), shared by the page and the worker.
// Messages are structured-cloned; `ArrayBuffer`s are transferred.

export type DocId = 'A' | 'B';

export const DOC_INDEX: Record<DocId, 0 | 1> = { A: 0, B: 1 };
export const DOC_IDS: readonly [DocId, DocId] = ['A', 'B'];

// ----- page → worker ------------------------------------------------------------------

export interface TextMsg {
  type: 'text';
  doc: DocId;
  bytes: ArrayBuffer;
}
export interface FileMsg {
  type: 'file';
  doc: DocId;
  file: Blob;
}
export interface ClearMsg {
  type: 'clear';
  doc: DocId;
}
export interface SwapMsg {
  type: 'swap';
}
export interface OptionsMsg {
  type: 'options';
  /** DiffOptions wire format (SPEC §11.1); `""` means defaults. */
  json: string;
}
export interface SortKeysMsg {
  type: 'sortKeys';
  on: boolean;
}
export interface CompareMsg {
  type: 'compare';
}
export interface RowsMsg {
  type: 'rows';
  req: number;
  start: number;
  count: number;
}
/** One-pane rows of a single document (file card "View", SPEC §14.7). */
export interface PaneRowsMsg {
  type: 'paneRows';
  req: number;
  doc: DocId;
  start: number;
  count: number;
}
export interface ExpandMsg {
  type: 'expand';
  foldId: number | 'all';
}
export interface CollapseMsg {
  type: 'collapse';
  /** A fold id (the `open` field of an expanded fold's opening row). */
  foldId: number | 'unchanged';
}
export interface LocateMsg {
  type: 'locate';
  req: number;
  op: number;
}
export interface OpsMsg {
  type: 'ops';
  req: number;
  start: number;
  count: number;
}
export interface FullTextMsg {
  type: 'fullText';
  req: number;
  doc: DocId;
  node: number;
  offset: number;
}
export interface ExportPatchMsg {
  type: 'exportPatch';
  req: number;
}
export interface FormatMsg {
  type: 'format';
  req: number;
  doc: DocId;
}
/** Engine figures for the diagnostic report (SPEC §15.8). */
export interface StatsMsg {
  type: 'stats';
  req: number;
}

export type PageMessage =
  | TextMsg
  | FileMsg
  | ClearMsg
  | SwapMsg
  | OptionsMsg
  | SortKeysMsg
  | CompareMsg
  | RowsMsg
  | PaneRowsMsg
  | ExpandMsg
  | CollapseMsg
  | LocateMsg
  | OpsMsg
  | FullTextMsg
  | ExportPatchMsg
  | FormatMsg
  | StatsMsg;

// ----- worker → page ------------------------------------------------------------------

export interface Position {
  offset: number;
  line: number;
  col: number;
}

export interface Diagnostic extends Position {
  code: string;
  severity: 'error' | 'warning' | 'options';
  message: string;
  related: Position | null;
  hint?: string;
  doc?: DocId;
}

export interface Suggestion {
  /** Generalized path pattern, e.g. `$.items[*].tags`. */
  path: string;
  field: string;
}

export interface ReadyPayload {
  ok: boolean;
  diagnostics: Diagnostic[];
  nodes: number;
  bytes: number;
  rootHash: string | null;
  suggestions: Suggestion[];
}

export type OpKind = 'add' | 'remove' | 'change' | 'replace' | 'move';

export interface Summary {
  counts: Record<OpKind, number>;
  total: number;
  truncated: boolean;
  totalRows: number;
  identical: boolean;
  equivalent: boolean;
  warnings: Diagnostic[];
  /** Members left out by ignore rules, per document (SPEC §8.5). */
  ignored: { A: number; B: number };
  /** Work counters of the diff. */
  stats: { units: number; myersSteps: number; patienceFallbacks: number };
}

export interface ProgressMsg {
  type: 'progress';
  doc: DocId;
  gen: number;
  bytesDone: number;
  bytesTotal: number;
}
export interface ReadyMsg extends ReadyPayload {
  type: 'ready';
  doc: DocId;
  gen: number;
  /** Time from the input's arrival to the end of the parse. */
  parseMs: number;
  /** Time spent re-hashing under ignore rules before `ready` (§8.5). */
  hashMs: number;
}
export interface IdenticalMsg {
  type: 'identical';
  equal: boolean;
  /** Equal only because of ignore rules (the raw documents differ). */
  exceptIgnored: boolean;
}
export interface DiffProgressMsg {
  type: 'diffProgress';
  units: number;
}
export interface DiffDoneMsg {
  type: 'diffDone';
  summary: Summary;
  /** Time from the diff's start to its end, yields included. */
  ms: number;
}
/** The row count changed (expand, collapse, sort keys); fetched rows are stale. */
export interface ViewChangedMsg {
  type: 'viewChanged';
  totalRows: number;
}
export interface RowsResultMsg {
  type: 'rowsResult';
  req: number;
  json: string;
  /** Total rows of the requested view (two-pane or one-pane). */
  total: number;
}
export interface JsonResultMsg<K extends 'opsResult' | 'locateResult' | 'fullTextResult'> {
  type: K;
  req: number;
  json: string;
}
export interface FormatResultMsg {
  type: 'formatResult';
  req: number;
  /** Pretty text, or `""` if the document isn't ready or exceeds 5 MiB. */
  text: string;
}
export interface PatchChunkMsg {
  type: 'patchChunk';
  req: number;
  text: string;
  done: boolean;
}
export interface StatsResultMsg {
  type: 'statsResult';
  req: number;
  /** Size of the engine's WASM linear memory. */
  memoryBytes: number;
}
export interface ErrorMsg {
  type: 'error';
  code: string;
  message: string;
  doc?: DocId;
  req?: number;
  diagnostics?: Diagnostic[];
}

export type WorkerMessage =
  | ProgressMsg
  | ReadyMsg
  | IdenticalMsg
  | DiffProgressMsg
  | DiffDoneMsg
  | ViewChangedMsg
  | RowsResultMsg
  | JsonResultMsg<'opsResult'>
  | JsonResultMsg<'locateResult'>
  | JsonResultMsg<'fullTextResult'>
  | FormatResultMsg
  | PatchChunkMsg
  | StatsResultMsg
  | ErrorMsg;

// ----- row model (SPEC §14.3), parsed from `rowsResult.json` ----------------------------

export type LineKind =
  | 'same'
  | 'add'
  | 'remove'
  | 'change'
  | 'replace'
  | 'move'
  | 'shadowed'
  | 'ignored';

export interface Line {
  n: number;
  depth: number;
  text: string;
  kind: LineKind;
  cut: number | null;
}

export interface FoldInfo {
  id: number;
  linesA: number;
  linesB: number;
  text: string;
}

export interface Row {
  l: Line | null;
  r: Line | null;
  op: number | null;
  fold: FoldInfo | null;
  /** On the opening row of an expanded fold: its id, for `collapse`. */
  open: number | null;
  badge: { l: string; r: string } | null;
}

/** One side of an op (SPEC §12.2). */
export interface OpSide {
  ptr: string;
  path: string;
  node: number;
  row: number;
}

/** One op of `opsResult.json` (SPEC §12.2). */
export interface Op {
  i: number;
  kind: OpKind;
  a: OpSide | null;
  b: OpSide | null;
  from: number | null;
  to: number | null;
  kindA: string | null;
  kindB: string | null;
  preview: { a: string | null; b: string | null };
  size: { a: number | null; b: number | null };
}

/** `fullTextResult.json` (SPEC §14.1). */
export interface FullTextPiece {
  text: string;
  offset: number;
  next: number | null;
  total: number;
}

/** `locateResult.json`. */
export interface LocateResult {
  row: number | null;
  totalRows: number;
}

// ----- constants ----------------------------------------------------------------------

/** Parse slices and file batches (SPEC §16.2). */
export const SLICE_BYTES = 1 << 20;
/** Units per `diff_step` call (SPEC §16.2). */
export const DIFF_BUDGET = 50_000;
/** Re-hash work units per step under ignore rules (SPEC §8.5). */
export const REHASH_BUDGET = 1 << 18;
/** Patch export chunk size. */
export const PATCH_CHUNK_BYTES = 1 << 20;
/** Minimum interval between progress messages. */
export const PROGRESS_INTERVAL_MS = 100;
/** Ops per `ops` page (SPEC §16.1). */
export const OPS_PAGE = 1_000;
/** Largest accepted UTF-8 size is below 2³² − 1 bytes (SPEC §6.3). */
export const MAX_DOC_BYTES = 2 ** 32 - 1;
