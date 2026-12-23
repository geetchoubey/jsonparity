// Application state (signals) and actions. Talks to the engine through
// `EngineClient`; components read the signals and call the actions.

import { batch, computed, signal } from '@preact/signals';
import type {
  DocId,
  FullTextPiece,
  LocateResult,
  Op,
  OpKind,
  ReadyMsg,
  Summary,
  WorkerMessage,
} from '../worker/protocol';
import { OPS_PAGE } from '../worker/protocol';
import { EngineClient, type RetainedInput, type WorkerLike } from './engineClient';
import { firstError, errorText, formatInt, type DocStatus } from './format';
import { HASH_TOAST, parseHashInputs } from './hash';
import {
  COPY_PATCH_MAX_BYTES,
  EDITOR_MAX_BYTES,
  HIGHLIGHT_MS,
  LIVE_DIFF_DELAY_MS,
  TYPING_DEBOUNCE_MS,
  knownUtf8Bytes,
  liveDiffApplies,
  memoryWarning,
  patchFileName,
  utf8Length,
} from './limits';
import { emptyBaseline, isDirty, type Baseline } from './dirty';
import { DEFAULT_OPTIONS, loadOptions, optionsEqual, removeOptions, saveOptions, toWire, type UiOptions } from './options';
import { RowCache } from './rowCache';
import type { DiffState } from './report';
import { sampleById, type SampleId } from './sample';
import { SessionStats } from './sessionStats';
import { Dismissals } from './suggestions';

export interface DocView {
  source: 'empty' | 'editor' | 'file' | 'pasted';
  /** File name, or "Pasted data". */
  name: string | null;
  /** Input size in bytes (file size or UTF-8 length). */
  size: number;
  status: DocStatus;
  progress: number;
  ready: ReadyMsg | null;
  file: Blob | null;
  pasted: ArrayBuffer | null;
}

/** What the panel's editor offers the store. */
export interface EditorHandle {
  getText(): string;
  /** Replaces the text without sending it to the engine. */
  setText(text: string): void;
  /** Focuses and moves the cursor to a 1-based line and code-point column. */
  focusAt(line: number, col: number): void;
  focus(): void;
}

export interface Toast {
  id: number;
  text: string;
  /** A button in the toast; such a toast stays until used or dismissed. */
  action?: { label: string; run: () => void };
}

/** A question the confirm dialog asks before something is replaced. */
export interface ConfirmRequest {
  title: string;
  message: string;
  confirmLabel: string;
  run: () => void;
}

/** The update toast (SPEC §15.7). */
export const UPDATE_TOAST = 'New version available';
/** The engine restart toast (SPEC §16.3). */
export const RESTART_TOAST = 'The engine restarted after an internal error (E900).';
/** How long the report waits for the engine's figures. */
const STATS_TIMEOUT_MS = 1_000;

export const KIND_ORDER: readonly OpKind[] = ['add', 'remove', 'change', 'replace', 'move'];
export const KIND_SYMBOL: Record<OpKind, string> = {
  add: '+',
  remove: '−',
  change: '~',
  replace: '⇄',
  move: '↕',
};
export const KIND_LABEL: Record<OpKind, string> = {
  add: 'added',
  remove: 'removed',
  change: 'changed',
  replace: 'replaced',
  move: 'moved',
};

/** The UI receives at most this many ops (SPEC §12.3). */
const OPS_CAP = 100_000;
const TOAST_MS = 6_000;
const DOCS: readonly DocId[] = ['A', 'B'];

const emptyDoc = (): DocView => ({
  source: 'empty',
  name: null,
  size: 0,
  status: 'empty',
  progress: 0,
  ready: null,
  file: null,
  pasted: null,
});

const idx = (doc: DocId): 0 | 1 => (doc === 'A' ? 0 : 1);
export const docLabel = (doc: DocId): string => (doc === 'A' ? 'Original' : 'Modified');

type PatchMode = 'download' | 'copy';
interface PatchJob {
  req: number;
  chunks: string[];
  size: number;
  mode: PatchMode;
  resolve: (blob: Blob) => void;
  reject: (e: Error) => void;
  /** `performance.now()` at the request, for the report. */
  start: number;
}

interface TextJob {
  key: string;
  doc: DocId;
  node: number;
  parts: string[];
}

function storage(): Storage | null {
  try {
    return globalThis.localStorage;
  } catch {
    return null;
  }
}

/** Reading a signal's `.value` during render subscribes the component;
 *  this names reads whose value isn't otherwise used. */
export function track(...values: unknown[]): number {
  return values.length;
}

export class AppStore {
  readonly docs = [signal(emptyDoc()), signal(emptyDoc())] as const;
  readonly options = signal<UiOptions>(loadOptions(storage()));
  readonly optionsError = signal<string | null>(null);
  /** The open confirmation (reset or sample), or `null`. */
  readonly confirm = signal<ConfirmRequest | null>(null);
  /** What "changed" is measured against: the last loaded sample, or the
   *  empty default. */
  private baseline: Baseline = emptyBaseline();
  /** Root hashes equal; `exceptIgnored` when only ignore rules make them
   *  so (SPEC §14.6). `null` until both documents are ready. */
  readonly identical = signal<{ equal: boolean; exceptIgnored: boolean } | null>(null);
  readonly running = signal<{ units: number } | null>(null);
  readonly summary = signal<Summary | null>(null);
  readonly stale = signal(false);
  readonly totalRows = signal(0);
  readonly ops = signal<Op[]>([]);
  readonly hidden = signal<ReadonlySet<OpKind>>(new Set());
  readonly current = signal<number | null>(null);
  readonly highlight = signal<number | null>(null);
  readonly fullTexts = signal<ReadonlyMap<string, string>>(new Map());
  readonly toasts = signal<Toast[]>([]);
  readonly fatal = signal(false);
  readonly paneDoc = signal<DocId | null>(null);
  readonly helpOpen = signal(false);
  /** The diagnostic report dialog (SPEC §15.8). */
  readonly reportOpen = signal(false);
  /** Counters for the diagnostic report: numbers, enums and codes only. */
  readonly stats = new SessionStats();
  readonly exporting = signal(false);
  readonly dismissTick = signal(0);
  readonly dismissals = new Dismissals();

  readonly rows: RowCache;
  readonly paneRows: RowCache;

  readonly diffState = computed((): DiffState => {
    if (this.running.value) return 'running';
    if (!this.summary.value) return 'none';
    return this.stale.value ? 'stale' : 'done';
  });
  readonly visibleOps = computed(() => {
    const hidden = this.hidden.value;
    return this.ops.value.filter((o) => !hidden.has(o.kind));
  });
  readonly bothReady = computed(
    () => this.docs[0].value.status === 'ready' && this.docs[1].value.status === 'ready',
  );
  readonly liveDiff = computed(() => {
    const [a, b] = [this.docs[0].value, this.docs[1].value];
    return liveDiffApplies(knownUtf8Bytes(a), knownUtf8Bytes(b));
  });
  readonly memoryWarning = computed(() =>
    memoryWarning(this.docs[0].value.size, this.docs[1].value.size),
  );
  /** Why Compare is disabled (tooltip), or `null` when it's enabled. */
  readonly compareBlocker = computed(() => {
    for (const doc of DOCS) {
      const d = this.docs[idx(doc)].value;
      if (d.status === 'empty') return 'Add JSON on both sides to compare.';
      if (d.status === 'invalid') {
        const err = firstError(d.ready);
        return `${docLabel(doc)}: ${err ? errorText(err) : 'invalid JSON'}`;
      }
      if (d.status === 'parsing') return `${docLabel(doc)} is still being parsed.`;
    }
    return null;
  });

  readonly editors: [EditorHandle | null, EditorHandle | null] = [null, null];
  readonly fileInputs: [HTMLInputElement | null, HTMLInputElement | null] = [null, null];
  readonly panels: [HTMLElement | null, HTMLElement | null] = [null, null];
  /** Set by the results view: scrolls both panes to a row. */
  scrollToRow: ((row: number) => void) | null = null;

  private client: EngineClient | null = null;
  private readonly typing: [number | undefined, number | undefined] = [undefined, undefined];
  private liveTimer: number | undefined;
  private highlightTimer: number | undefined;
  /** A `diffDone` is expected (a compare, or an options/swap re-run). */
  private expectDiff = false;
  /** A compare or sample load is awaiting its results (jump-to-results). */
  private jumpArmed = false;
  /** Bumped when the results of a compare or sample load arrive; the
   *  jump-to-results arrow offers itself on each change, not on re-renders. */
  readonly resultsArrived = signal(0);
  private sentWire = '';
  private sortPending = false;
  private opsVersion = 0;
  private readonly opsReqs = new Map<number, number>();
  private readonly locateReqs = new Set<number>();
  private readonly textJobs = new Map<number, TextJob>();
  private readonly formatReqs = new Map<number, DocId>();
  private readonly statsReqs = new Map<number, (memoryBytes: number) => void>();
  private patch: PatchJob | null = null;
  private nextToast = 1;

  constructor() {
    this.rows = new RowCache((start, count) => this.engine.request({ type: 'rows', start, count }));
    this.paneRows = new RowCache((start, count) =>
      this.engine.request({ type: 'paneRows', doc: this.paneDoc.value ?? 'A', start, count }),
    );
  }

  private get engine(): EngineClient {
    if (!this.client) throw new Error('engine not started');
    return this.client;
  }

  start(createWorker: () => WorkerLike): void {
    this.client = new EngineClient({
      createWorker,
      onMessage: (m) => {
        this.onMessage(m);
      },
      onRestart: () => {
        this.onRestart();
      },
      onFatal: () => {
        this.stats.error('E900');
        this.fatal.value = true;
      },
    });
    this.sentWire = toWire(this.options.value);
    if (this.sentWire !== '') this.client.setOptions(this.sentWire);
    if (this.options.value.sortKeys) this.client.setSortKeys(true);
  }

  // ----- toasts ---------------------------------------------------------------------

  toast(text: string): void {
    const id = this.nextToast++;
    this.toasts.value = [...this.toasts.value, { id, text }];
    setTimeout(() => {
      this.dismissToast(id);
    }, TOAST_MS);
  }

  dismissToast(id: number): void {
    this.toasts.value = this.toasts.value.filter((t) => t.id !== id);
  }

  /** A new version of the app is installed and waiting (SPEC §15.7):
   *  offers "Reload", which runs `apply`. Never applied automatically. */
  offerUpdate(apply: () => void): void {
    if (this.toasts.value.some((t) => t.text === UPDATE_TOAST)) return;
    this.actionToast(UPDATE_TOAST, 'Reload', apply);
  }

  /** A toast with a button; it stays until used or dismissed. */
  private actionToast(text: string, label: string, action: () => void): void {
    const id = this.nextToast++;
    const run = (): void => {
      this.dismissToast(id);
      action();
    };
    this.toasts.value = [...this.toasts.value, { id, text, action: { label, run } }];
  }

  // ----- inputs ---------------------------------------------------------------------

  doc(doc: DocId): DocView {
    return this.docs[idx(doc)].value;
  }

  private setDoc(doc: DocId, view: DocView): void {
    this.docs[idx(doc)].value = view;
  }

  /** The editor changed (typing, or a paste when `immediate`). */
  editorChanged(doc: DocId, immediate: boolean): void {
    clearTimeout(this.typing[idx(doc)]);
    this.typing[idx(doc)] = undefined;
    if (immediate) {
      this.sendEditor(doc);
      return;
    }
    this.typing[idx(doc)] = window.setTimeout(() => {
      this.typing[idx(doc)] = undefined;
      this.sendEditor(doc);
    }, TYPING_DEBOUNCE_MS);
  }

  private flushTyping(): void {
    for (const doc of DOCS) {
      if (this.typing[idx(doc)] !== undefined) this.editorChanged(doc, true);
    }
  }

  private editorText(doc: DocId): string {
    return this.editors[idx(doc)]?.getText() ?? '';
  }

  private sendEditor(doc: DocId): void {
    const text = this.editorText(doc);
    if (text.trim() === '') {
      this.setDoc(doc, emptyDoc());
      this.engine.setInput(doc, { kind: 'empty' });
    } else {
      this.setDoc(doc, { ...emptyDoc(), source: 'editor', size: utf8Length(text), status: 'parsing' });
      this.engine.setInput(doc, this.retainedFor(doc));
    }
    this.stats.input(doc, this.doc(doc).source);
    this.inputChanged();
  }

  private retainedFor(doc: DocId): RetainedInput {
    const d = this.doc(doc);
    if (d.source === 'file' && d.file) return { kind: 'file', file: d.file };
    if (d.source === 'pasted' && d.pasted) return { kind: 'pasted', bytes: d.pasted };
    if (d.source === 'editor') return { kind: 'editor', getText: () => this.editorText(doc) };
    return { kind: 'empty' };
  }

  /** Replaces a side's input with text (sample, URL hash, format). Text over
   *  5 MiB becomes a pasted-data card. */
  setText(doc: DocId, text: string): void {
    if (utf8Length(text) > EDITOR_MAX_BYTES) {
      this.setPasted(doc, new TextEncoder().encode(text));
      return;
    }
    clearTimeout(this.typing[idx(doc)]);
    this.typing[idx(doc)] = undefined;
    this.editors[idx(doc)]?.setText(text);
    this.sendEditor(doc);
  }

  setPasted(doc: DocId, bytes: Uint8Array): void {
    const copy = bytes.slice().buffer;
    this.replaceWithCard(doc, {
      ...emptyDoc(),
      source: 'pasted',
      name: 'Pasted data',
      size: copy.byteLength,
      status: 'parsing',
      pasted: copy,
    });
    this.engine.setInput(doc, { kind: 'pasted', bytes: copy });
    this.inputChanged();
  }

  setFile(doc: DocId, file: File): void {
    this.replaceWithCard(doc, {
      ...emptyDoc(),
      source: 'file',
      name: file.name,
      size: file.size,
      status: 'parsing',
      file,
    });
    this.engine.setInput(doc, { kind: 'file', file });
    this.inputChanged();
  }

  private replaceWithCard(doc: DocId, view: DocView): void {
    clearTimeout(this.typing[idx(doc)]);
    this.typing[idx(doc)] = undefined;
    this.editors[idx(doc)]?.setText('');
    if (this.paneDoc.value === doc) this.paneDoc.value = null;
    this.setDoc(doc, view);
    this.stats.input(doc, view.source);
  }

  clear(doc: DocId): void {
    this.replaceWithCard(doc, emptyDoc());
    this.engine.setInput(doc, { kind: 'empty' });
    this.inputChanged();
  }

  /** Files dropped on a panel (`target`) or anywhere (`null`). */
  dropFiles(files: readonly File[], target: DocId | null): void {
    if (files.length > 2) {
      this.toast('Drop one file per side, or two files at once.');
      return;
    }
    const [first, second] = [...files].sort((x, y) => x.name.localeCompare(y.name));
    if (first && second) {
      this.setFile('A', first);
      this.setFile('B', second);
      return;
    }
    if (!first) return;
    if (target) this.setFile(target, first);
    else this.toast('Drop the file onto the Original or Modified panel.');
  }

  swap(): void {
    if (this.fatal.value) return;
    this.flushTyping();
    this.engine.swap();
    this.stats.swap();
    const [a, b] = [this.doc('A'), this.doc('B')];
    const [ta, tb] = [this.editorText('A'), this.editorText('B')];
    batch(() => {
      this.setDoc('A', b);
      this.setDoc('B', a);
    });
    this.editors[0]?.setText(tb);
    this.editors[1]?.setText(ta);
    this.engine.retain('A', this.retainedFor('A'));
    this.engine.retain('B', this.retainedFor('B'));
    if (this.paneDoc.value) this.paneDoc.value = null;
    if (this.engine.compareRequested) this.rerunExpected();
  }

  /** The inputs changed: results are stale until the next diff. */
  private inputChanged(): void {
    clearTimeout(this.liveTimer);
    this.expectDiff = false;
    this.patch?.reject(new Error('Export cancelled: inputs changed'));
    this.patch = null;
    batch(() => {
      this.identical.value = null;
      this.running.value = null;
      this.exporting.value = false;
      if (this.summary.value) this.stale.value = true;
    });
    this.rows.frozen = true;
  }

  /** The worker re-runs a requested diff by itself (options, swap). */
  private rerunExpected(): void {
    this.expectDiff = true;
    this.running.value = { units: 0 };
    if (this.summary.value) this.stale.value = true;
    this.rows.frozen = true;
  }

  openFile(doc: DocId): void {
    this.fileInputs[idx(doc)]?.click();
  }

  format(doc: DocId): void {
    const req = this.engine.request({ type: 'format', doc });
    this.formatReqs.set(req, doc);
  }

  /** Loads a built-in sample: both editors and its options (SPEC §15.4).
   *  The sample's options are not saved: a reload brings back the user's. */
  loadSample(id: SampleId = 'store'): void {
    const sample = sampleById(id);
    this.setOptions(structuredClone(sample.options), false);
    this.setText('A', sample.a);
    this.setText('B', sample.b);
    this.baseline = { a: sample.a, b: sample.b, options: structuredClone(sample.options) };
    this.jumpArmed = true;
  }

  /** Whether the inputs or options differ from the last loaded sample, or
   *  from the empty default when none was loaded. */
  isDirty(base: Baseline = this.baseline): boolean {
    this.flushTyping();
    const text = (doc: DocId): string | null => {
      const d = this.doc(doc);
      if (d.source === 'empty') return '';
      return d.source === 'editor' ? this.editorText(doc) : null;
    };
    return isDirty(text('A'), text('B'), this.options.value, base);
  }

  /** Picks a sample; asks first when that would drop changes. */
  requestSample(id: SampleId): void {
    if (!this.isDirty()) {
      this.loadSample(id);
      return;
    }
    this.confirm.value = {
      title: 'Load example?',
      message: 'Replace your documents and options with the example?',
      confirmLabel: 'Load example',
      run: () => { this.loadSample(id); },
    };
  }

  /** The Reset button: asks first, and does nothing when the options are
   *  already the defaults. Documents are never touched. */
  requestReset(): void {
    if (optionsEqual(this.options.value, DEFAULT_OPTIONS)) return;
    this.confirm.value = {
      title: 'Reset?',
      message: 'Restore the default diff options? Your documents are kept.',
      confirmLabel: 'Reset',
      run: () => { this.reset(); },
    };
  }

  /** Restores the default options and forgets the saved ones. The
   *  documents stay. */
  reset(): void {
    this.setOptions(structuredClone(DEFAULT_OPTIONS), false);
    removeOptions(storage());
  }

  /** Closes the confirm dialog; `yes` runs what it asked about. */
  answerConfirm(yes: boolean): void {
    const req = this.confirm.value;
    this.confirm.value = null;
    if (yes) req?.run();
  }

  /** `#left=…&right=…` (SPEC §6.4). */
  loadHash(hash: string): void {
    const { left, right, unsupported } = parseHashInputs(hash);
    if (unsupported) this.toast(HASH_TOAST);
    const decoder = new TextDecoder();
    if (left) this.setText('A', decoder.decode(left));
    if (right) this.setText('B', decoder.decode(right));
  }

  /** The panel that contains the focused element, if any. */
  focusedPanel(): DocId | null {
    const active = document.activeElement;
    if (!active) return null;
    if (this.panels[1]?.contains(active)) return 'B';
    if (this.panels[0]?.contains(active)) return 'A';
    return null;
  }

  // ----- options --------------------------------------------------------------------

  setOptions(o: UiOptions, persist = true): void {
    const prevSort = this.options.value.sortKeys;
    this.options.value = o;
    if (persist) saveOptions(storage(), o);
    const wire = toWire(o);
    if (wire !== this.sentWire) {
      this.sentWire = wire;
      this.optionsError.value = null;
      this.engine.setOptions(wire);
      if (this.engine.compareRequested) this.rerunExpected();
    }
    if (o.sortKeys !== prevSort) {
      this.sortPending = true;
      this.engine.setSortKeys(o.sortKeys);
    }
  }

  dismissSuggestion(path: string): void {
    this.dismissals.dismiss(path);
    this.dismissTick.value += 1;
  }

  // ----- compare --------------------------------------------------------------------

  compare(): void {
    if (this.fatal.value) return;
    this.flushTyping();
    const statuses = [this.doc('A').status, this.doc('B').status];
    if (statuses.some((s) => s === 'empty' || s === 'invalid')) return;
    if (this.identical.value?.equal === true) return;
    this.engine.compare();
    this.expectDiff = true;
    this.jumpArmed = true;
    this.running.value = { units: 0 };
  }

  private maybeLiveDiff(): void {
    clearTimeout(this.liveTimer);
    if (!this.bothReady.value && !this.engine.compareRequested) this.jumpArmed = false;
    if (!this.bothReady.value || !this.liveDiff.value) return;
    this.liveTimer = window.setTimeout(() => {
      if (!this.bothReady.value || this.engine.compareRequested) return;
      this.compare();
    }, LIVE_DIFF_DELAY_MS);
  }

  // ----- results --------------------------------------------------------------------

  toggleKind(kind: OpKind): void {
    const next = new Set(this.hidden.value);
    if (next.has(kind)) next.delete(kind);
    else next.add(kind);
    this.hidden.value = next;
  }

  /** Position of the current op among the visible ones (-1 if none). */
  currentPos(): number {
    const cur = this.current.value;
    return cur === null ? -1 : this.visibleOps.value.findIndex((o) => o.i === cur);
  }

  step(delta: 1 | -1): void {
    const list = this.visibleOps.value;
    if (list.length === 0 || this.stale.value) return;
    const pos = this.currentPos();
    const nextPos = pos < 0 ? (delta > 0 ? 0 : list.length - 1) : pos + delta;
    const op = list[Math.max(0, Math.min(list.length - 1, nextPos))];
    if (op) this.jumpTo(op.i);
  }

  jumpTo(op: number): void {
    if (this.stale.value) return;
    this.current.value = op;
    this.locateReqs.add(this.engine.request({ type: 'locate', op }));
  }

  expand(foldId: number | 'all'): void {
    if (!this.stale.value) this.engine.send({ type: 'expand', foldId });
  }

  collapse(foldId: number | 'unchanged'): void {
    if (!this.stale.value) this.engine.send({ type: 'collapse', foldId });
  }

  setHighlight(row: number | null): void {
    clearTimeout(this.highlightTimer);
    this.highlight.value = row;
    if (row === null) return;
    this.highlightTimer = window.setTimeout(() => {
      this.highlight.value = null;
    }, HIGHLIGHT_MS);
  }

  /** Fetches the full text of a cut value (SPEC §14.1). */
  fullText(doc: DocId, node: number): void {
    const key = `${doc}:${node}`;
    if (this.fullTexts.value.has(key)) return;
    for (const job of this.textJobs.values()) if (job.key === key) return;
    this.requestText({ key, doc, node, parts: [] }, 0);
  }

  private requestText(job: TextJob, offset: number): void {
    const req = this.engine.request({ type: 'fullText', doc: job.doc, node: job.node, offset });
    this.textJobs.set(req, job);
  }

  openPane(doc: DocId): void {
    this.paneDoc.value = doc;
    this.paneRows.frozen = false;
    this.paneRows.reset(-1);
  }

  // ----- export ---------------------------------------------------------------------

  /** Starts a patch export; the returned promise resolves with the patch. */
  exportPatch(mode: PatchMode): Promise<Blob> {
    this.patch?.reject(new Error('Export replaced'));
    return new Promise<Blob>((resolve, reject) => {
      if (!this.summary.value || this.stale.value) {
        reject(new Error('Nothing to export'));
        return;
      }
      const req = this.engine.request({ type: 'exportPatch' });
      this.patch = { req, chunks: [], size: 0, mode, resolve, reject, start: performance.now() };
      this.exporting.value = true;
    });
  }

  downloadPatch(): void {
    const name = patchFileName(this.doc('A').source === 'file' ? this.doc('A').name : null);
    this.exportPatch('download').then(
      (blob) => {
        const url = URL.createObjectURL(blob);
        const a = document.createElement('a');
        a.href = url;
        a.download = name;
        document.body.append(a);
        a.click();
        a.remove();
        setTimeout(() => {
          URL.revokeObjectURL(url);
        }, 10_000);
      },
      (e: unknown) => {
        this.toast(e instanceof Error ? e.message : String(e));
      },
    );
  }

  copyPatch(): void {
    const blob = this.exportPatch('copy').then((b) => {
      if (b.size > COPY_PATCH_MAX_BYTES) {
        throw new Error('The patch is larger than 10 MiB; use Download JSON Patch.');
      }
      return b;
    });
    this.writeClipboard(blob, 'JSON Patch copied.');
  }

  copySummary(): void {
    this.writeClipboard(Promise.resolve(new Blob([this.summaryText()])), 'Summary copied.');
  }

  /** Copies the diagnostic report exactly as the dialog shows it. */
  copyReport(text: string): void {
    this.writeClipboard(Promise.resolve(new Blob([text])), 'Diagnostic report copied.');
  }

  /** The engine's WASM memory size, or `null` without a reply in time
   *  (e.g. after a fatal E900). */
  engineMemory(): Promise<number | null> {
    if (!this.client || this.client.failed) return Promise.resolve(null);
    const req = this.engine.request({ type: 'stats' });
    return new Promise((resolve) => {
      const timer = setTimeout(() => {
        this.statsReqs.delete(req);
        resolve(null);
      }, STATS_TIMEOUT_MS);
      this.statsReqs.set(req, (bytes) => {
        clearTimeout(timer);
        resolve(bytes);
      });
    });
  }

  /** Clipboard write that keeps the click's user activation (Safari): a
   *  `ClipboardItem` with a promised blob where supported. */
  private writeClipboard(blob: Promise<Blob>, done: string): void {
    const fail = (e: unknown) => {
      this.toast(e instanceof Error ? e.message : 'Copy failed.');
    };
    const ok = () => {
      this.toast(done);
    };
    const typed = blob.then((b) => new Blob([b], { type: 'text/plain' }));
    if (typeof ClipboardItem === 'function') {
      navigator.clipboard.write([new ClipboardItem({ 'text/plain': typed })]).then(ok, fail);
      return;
    }
    typed
      .then((b) => b.text())
      .then((t) => navigator.clipboard.writeText(t))
      .then(ok, fail);
  }

  summaryText(): string {
    const s = this.summary.value;
    if (!s) return '';
    const lines = ['JSON Parity summary'];
    for (const k of KIND_ORDER) lines.push(`${KIND_SYMBOL[k]} ${KIND_LABEL[k]}: ${formatInt(s.counts[k])}`);
    if (s.truncated) lines.push('(The list of changes is capped at 100,000.)');
    lines.push('');
    for (const op of this.ops.value.slice(0, 100)) {
      lines.push(`${KIND_SYMBOL[op.kind]} ${op.a?.path ?? op.b?.path ?? '$'}`);
    }
    return lines.join('\n') + '\n';
  }

  // ----- worker messages ------------------------------------------------------------

  private onMessage(m: WorkerMessage): void {
    switch (m.type) {
      case 'progress':
        this.onProgress(m.doc, m.gen, m.bytesTotal > 0 ? m.bytesDone / m.bytesTotal : 0);
        return;
      case 'ready':
        this.onReady(m);
        return;
      case 'identical':
        if (this.bothReady.value) {
          this.identical.value = { equal: m.equal, exceptIgnored: m.exceptIgnored };
        }
        return;
      case 'diffProgress':
        if (this.expectDiff) this.running.value = { units: m.units };
        return;
      case 'diffDone':
        this.onDiffDone(m.summary, m.ms);
        return;
      default:
        this.onReply(m);
    }
  }

  private onReply(m: WorkerMessage): void {
    switch (m.type) {
      case 'viewChanged':
        this.onViewChanged(m.totalRows);
        return;
      case 'rowsResult':
        if (!this.rows.receive(m.req, m.json, m.total)) this.paneRows.receive(m.req, m.json, m.total);
        return;
      case 'opsResult':
        this.onOps(m.req, m.json);
        return;
      case 'locateResult':
        this.onLocate(m.req, m.json);
        return;
      case 'fullTextResult':
        this.onFullText(m.req, m.json);
        return;
      default:
        this.onOther(m);
    }
  }

  private onOther(m: WorkerMessage): void {
    switch (m.type) {
      case 'formatResult': {
        const doc = this.formatReqs.get(m.req);
        this.formatReqs.delete(m.req);
        if (doc && m.text !== '') this.setText(doc, m.text);
        return;
      }
      case 'patchChunk':
        this.onPatchChunk(m.req, m.text, m.done);
        return;
      case 'statsResult':
        this.statsReqs.get(m.req)?.(m.memoryBytes);
        this.statsReqs.delete(m.req);
        return;
      case 'error':
        this.onError(m.code, m.message, m.req);
        return;
      default:
        return;
    }
  }

  private onProgress(doc: DocId, gen: number, fraction: number): void {
    if (gen !== this.engine.genOf(doc)) return;
    const d = this.doc(doc);
    if (d.status === 'parsing') this.setDoc(doc, { ...d, progress: fraction });
  }

  private onReady(m: ReadyMsg): void {
    if (m.gen !== this.engine.genOf(m.doc)) return;
    this.stats.ready(m.doc, m);
    const d = this.doc(m.doc);
    this.setDoc(m.doc, { ...d, status: m.ok ? 'ready' : 'invalid', progress: 1, ready: m });
    this.maybeLiveDiff();
  }

  private onDiffDone(summary: Summary, ms: number): void {
    if (!this.expectDiff) return;
    this.expectDiff = false;
    this.stats.diffDone(summary, ms);
    this.rows.frozen = false;
    batch(() => {
      this.running.value = null;
      this.summary.value = summary;
      this.stale.value = false;
      this.totalRows.value = summary.totalRows;
      this.current.value = null;
      this.highlight.value = null;
      this.fullTexts.value = new Map();
      this.rows.reset(summary.totalRows);
      if (this.jumpArmed) this.resultsArrived.value++;
      this.jumpArmed = false;
    });
    this.loadOps();
  }

  private onViewChanged(total: number): void {
    const reloadOps = this.sortPending;
    this.sortPending = false;
    if (!this.summary.value || this.stale.value || this.running.value) return;
    batch(() => {
      this.totalRows.value = total;
      this.rows.reset(total);
    });
    if (reloadOps) {
      this.current.value = null;
      this.loadOps();
    }
  }

  private loadOps(): void {
    this.opsVersion += 1;
    this.opsReqs.clear();
    this.ops.value = [];
    if ((this.summary.value?.total ?? 0) > 0) this.requestOps(0);
  }

  private requestOps(start: number): void {
    const req = this.engine.request({ type: 'ops', start, count: OPS_PAGE });
    this.opsReqs.set(req, this.opsVersion);
  }

  private onOps(req: number, json: string): void {
    const version = this.opsReqs.get(req);
    this.opsReqs.delete(req);
    if (version !== this.opsVersion || this.stale.value) return;
    const page = JSON.parse(json) as Op[];
    const all = this.ops.value.concat(page);
    this.ops.value = all;
    const limit = Math.min(this.summary.value?.total ?? 0, OPS_CAP);
    if (page.length === OPS_PAGE && all.length < limit) this.requestOps(all.length);
  }

  private onLocate(req: number, json: string): void {
    if (!this.locateReqs.delete(req) || this.stale.value) return;
    const res = JSON.parse(json) as LocateResult;
    if (res.totalRows !== this.rows.total) {
      batch(() => {
        this.totalRows.value = res.totalRows;
        this.rows.reset(res.totalRows);
      });
    }
    if (res.row === null) return;
    this.scrollToRow?.(res.row);
    this.setHighlight(res.row);
  }

  private onFullText(req: number, json: string): void {
    const job = this.textJobs.get(req);
    if (!job) return;
    this.textJobs.delete(req);
    const piece = JSON.parse(json) as FullTextPiece;
    job.parts.push(piece.text);
    if (piece.next !== null) {
      this.requestText(job, piece.next);
      return;
    }
    const next = new Map(this.fullTexts.value);
    next.set(job.key, job.parts.join(''));
    this.fullTexts.value = next;
  }

  private onPatchChunk(req: number, text: string, done: boolean): void {
    const job = this.patch;
    if (job?.req !== req) return;
    job.chunks.push(text);
    job.size += text.length;
    if (!done) return;
    this.patch = null;
    this.exporting.value = false;
    const blob = new Blob(job.chunks, { type: 'application/json' });
    this.stats.patch(blob.size, performance.now() - job.start);
    job.resolve(blob);
  }

  private onError(code: string, message: string, req: number | undefined): void {
    this.stats.error(code);
    if (code === 'E030') {
      if (this.patch && this.patch.req === req) {
        this.patch.reject(new Error('Export cancelled: inputs changed (E030).'));
        this.patch = null;
        this.exporting.value = false;
      }
      return;
    }
    if (code.startsWith('O')) {
      this.optionsError.value = `${code}: ${message}`;
      return;
    }
    this.toast(`${code}: ${message}`);
  }

  private onRestart(): void {
    this.stats.restart();
    this.stats.error('E900');
    this.actionToast(RESTART_TOAST, 'Copy diagnostic report…', () => {
      this.reportOpen.value = true;
    });
    for (const doc of DOCS) {
      const d = this.doc(doc);
      if (d.status !== 'empty') this.setDoc(doc, { ...d, status: 'parsing', progress: 0, ready: null });
    }
    this.patch?.reject(new Error('Export cancelled by an engine restart.'));
    this.patch = null;
    batch(() => {
      this.summary.value = null;
      this.stale.value = false;
      this.identical.value = null;
      this.exporting.value = false;
      this.ops.value = [];
      this.running.value = this.engine.compareRequested ? { units: 0 } : null;
    });
    this.expectDiff = this.engine.compareRequested;
    this.rows.reset(0);
  }
}

export const app = new AppStore();
