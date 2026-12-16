// Session counters for the diagnostic report (SPEC §15.8). Every event is
// reduced to numbers, enums and code names before it is stored, so
// nothing a document, a file name, an option or a diagnostic message
// contains can reach the report. Only counters are kept: memory stays
// constant however long the session runs.

import type { DocId, ReadyMsg, Summary } from '../worker/protocol';
import type { FeatureName } from './features';
import type { UiOptions } from './options';
import { isBlankRule } from './options';
import {
  CODE_RE,
  CSP_DIRECTIVES,
  type CodeCount,
  type CspDirective,
  type DiffReport,
  type DiffState,
  type DocReport,
  type DocSource,
  type ReportInput,
} from './report';
import type { ThemeChoice } from './theme';

/** What the page reads from the browser when the report is opened. */
export interface ReportEnvironment {
  build: string;
  offlineCache: string | null;
  theme: { choice: ThemeChoice; dark: boolean };
  userAgent: string;
  viewport: { width: number; height: number; dpr: number };
  cores: number | null;
  deviceMemoryGb: number | null;
  swControlling: boolean;
  features: Record<FeatureName, boolean>;
  memoryBytes: number | null;
}

const CACHE_RE = /^jsonparity-[0-9a-f]{16}$/;
const SOURCES: readonly DocSource[] = ['empty', 'editor', 'file', 'pasted'];
const MAX_CODES = 64;

const emptyDoc = (source: DocSource): DocReport => ({
  source,
  state: source === 'empty' ? 'empty' : 'parsing',
  bytes: null,
  nodes: null,
  parseMs: null,
  hashMs: null,
  codes: [],
});

/** A finite, non-negative number, or 0. */
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : 0);

/** One line of printable ASCII: no line breaks, no control characters. */
function oneLine(s: string, max: number): string {
  return s.replace(/[^\x20-\x7e]+/g, ' ').trim().slice(0, max);
}

/** Codes of a list of diagnostics; anything that isn't a code is dropped. */
function countCodes(items: readonly { code?: unknown }[]): CodeCount[] {
  const counts = new Map<string, number>();
  for (const item of items) {
    const code = item.code;
    if (typeof code === 'string' && CODE_RE.test(code)) counts.set(code, (counts.get(code) ?? 0) + 1);
  }
  return [...counts].sort(([a], [b]) => a.localeCompare(b));
}

function diffReport(s: Summary, ms: number): DiffReport {
  return {
    ms: num(ms),
    units: num(s.stats.units),
    myersSteps: num(s.stats.myersSteps),
    patienceFallbacks: num(s.stats.patienceFallbacks),
    counts: {
      add: num(s.counts.add),
      remove: num(s.counts.remove),
      change: num(s.counts.change),
      replace: num(s.counts.replace),
      move: num(s.counts.move),
    },
    truncated: s.truncated,
    rows: num(s.totalRows),
    ignoredA: num(s.ignored.A),
    ignoredB: num(s.ignored.B),
  };
}

/** The options as counts and enums: never a path, a field or an ε. */
export function optionStats(o: UiOptions): ReportInput['options'] {
  const rules = o.rules.filter((r) => !isBlankRule(r));
  return {
    rules: rules.length,
    ruleTypes: [...new Set(rules.map((r) => r.type))].sort(),
    tolerance: o.tolerance.mode,
    ignore: o.ignore.filter((p) => p.trim() !== '').length,
    sortKeys: o.sortKeys,
  };
}

export class SessionStats {
  private readonly started: number;
  private readonly docs: [DocReport, DocReport] = [emptyDoc('empty'), emptyDoc('empty')];
  private diff: DiffReport | null = null;
  private restarts = 0;
  private readonly cspCounts = new Map<CspDirective, number>();
  private readonly codes = new Map<string, number>();
  private patches = 0;
  private lastPatch: { bytes: number; ms: number } | null = null;

  constructor(private readonly now: () => number = () => performance.now()) {
    this.started = now();
  }

  /** A new input for `doc`: only its kind is kept (never a file name). */
  input(doc: DocId, source: string): void {
    const kind = SOURCES.find((s) => s === source) ?? 'empty';
    this.docs[doc === 'A' ? 0 : 1] = emptyDoc(kind);
  }

  ready(doc: DocId, m: ReadyMsg): void {
    const i = doc === 'A' ? 0 : 1;
    const codes = countCodes(m.diagnostics);
    this.docs[i] = {
      source: this.docs[i].source,
      state: m.ok ? 'valid' : 'invalid',
      bytes: num(m.bytes),
      nodes: num(m.nodes),
      parseMs: num(m.parseMs),
      hashMs: num(m.hashMs),
      codes,
    };
    for (const [code, n] of codes) this.seen(code, n);
  }

  swap(): void {
    this.docs.reverse();
  }

  diffDone(summary: Summary, ms: number): void {
    this.diff = diffReport(summary, ms);
    for (const [code, n] of countCodes(summary.warnings)) this.seen(code, n);
  }

  /** An `error` message, an invalid option or a toast: its code only. */
  error(code: string): void {
    if (CODE_RE.test(code)) this.seen(code, 1);
  }

  restart(): void {
    this.restarts += 1;
    for (const d of this.docs) if (d.state !== 'empty') Object.assign(d, emptyDoc(d.source));
  }

  patch(bytes: number, ms: number): void {
    this.patches += 1;
    this.lastPatch = { bytes: num(bytes), ms: num(ms) };
  }

  /** A CSP violation, counted under its directive (unknown ones as `other`). */
  csp(directive: string): void {
    const key = CSP_DIRECTIVES.find((d) => d === directive) ?? 'other';
    this.cspCounts.set(key, (this.cspCounts.get(key) ?? 0) + 1);
  }

  private seen(code: string, n: number): void {
    if (!this.codes.has(code) && this.codes.size >= MAX_CODES) return;
    this.codes.set(code, (this.codes.get(code) ?? 0) + n);
  }

  /** The report input from the counters, the browser environment and the
   *  current options and diff state. */
  snapshot(env: ReportEnvironment, options: UiOptions, diffState: DiffState): ReportInput {
    return {
      build: oneLine(env.build, 40),
      offlineCache: env.offlineCache !== null && CACHE_RE.test(env.offlineCache) ? env.offlineCache : null,
      theme: env.theme,
      userAgent: oneLine(env.userAgent, 400),
      viewport: env.viewport,
      cores: env.cores,
      deviceMemoryGb: env.deviceMemoryGb,
      swControlling: env.swControlling,
      features: env.features,
      session: {
        minutes: Math.floor((this.now() - this.started) / 60_000),
        restarts: this.restarts,
        csp: [...this.cspCounts].map(([directive, count]) => ({ directive, count })),
      },
      docs: [{ ...this.docs[0] }, { ...this.docs[1] }],
      options: optionStats(options),
      diffState,
      diff: this.diff,
      exports: { patches: this.patches, lastBytes: this.lastPatch?.bytes ?? null, lastMs: this.lastPatch?.ms ?? null },
      memoryBytes: env.memoryBytes,
      codes: [...this.codes].sort(([a], [b]) => a.localeCompare(b)),
    };
  }
}
