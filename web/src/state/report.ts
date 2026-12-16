// The diagnostic report (SPEC §15.8): plain text built on the page from
// numbers, enums and code names, shown before copying, never sent or
// stored. The only free-form strings in `ReportInput` are the build id,
// the offline cache name, the browser's user agent and diagnostic code
// names; everything else is a number, a boolean or a fixed enum.

import type { OpKind } from '../worker/protocol';
import { FEATURE_NAMES, type FeatureName } from './features';
import { formatInt } from './format';
import type { KeyType, ToleranceMode } from './options';
import type { ThemeChoice } from './theme';

/** A diagnostic code (`E002`, `W004`, `O001`) and how often it was seen. */
export type CodeCount = readonly [code: string, count: number];

/** The only codes a report may name. */
export const CODE_RE = /^[EWO]\d{3}$/;

export type DocSource = 'empty' | 'editor' | 'file' | 'pasted';
export type DocState = 'empty' | 'parsing' | 'valid' | 'invalid';
export type DiffState = 'none' | 'running' | 'done' | 'stale';

/** CSP directives a violation may be counted under; anything else is `other`. */
export const CSP_DIRECTIVES = [
  'connect-src',
  'script-src',
  'script-src-elem',
  'script-src-attr',
  'style-src',
  'style-src-elem',
  'style-src-attr',
  'img-src',
  'font-src',
  'worker-src',
  'manifest-src',
  'frame-src',
  'object-src',
  'base-uri',
  'form-action',
  'default-src',
  'other',
] as const;
export type CspDirective = (typeof CSP_DIRECTIVES)[number];

export interface DocReport {
  source: DocSource;
  state: DocState;
  /** From the last `ready`; `null` before one. */
  bytes: number | null;
  nodes: number | null;
  parseMs: number | null;
  hashMs: number | null;
  /** Codes of the current document's diagnostics. */
  codes: CodeCount[];
}

export interface DiffReport {
  ms: number;
  units: number;
  myersSteps: number;
  patienceFallbacks: number;
  counts: Record<OpKind, number>;
  truncated: boolean;
  rows: number;
  ignoredA: number;
  ignoredB: number;
}

export interface ReportInput {
  build: string;
  /** `jsonparity-<16 hex>` or `null`. */
  offlineCache: string | null;
  theme: { choice: ThemeChoice; dark: boolean };
  /** `navigator.userAgent`, with the low-entropy `userAgentData` if present. */
  userAgent: string;
  viewport: { width: number; height: number; dpr: number };
  cores: number | null;
  deviceMemoryGb: number | null;
  swControlling: boolean;
  features: Record<FeatureName, boolean>;
  session: {
    minutes: number;
    restarts: number;
    csp: { directive: CspDirective; count: number }[];
  };
  docs: readonly [DocReport, DocReport];
  options: {
    rules: number;
    ruleTypes: KeyType[];
    tolerance: ToleranceMode;
    ignore: number;
    sortKeys: boolean;
  };
  diffState: DiffState;
  /** The last finished diff, if any. */
  diff: DiffReport | null;
  exports: { patches: number; lastBytes: number | null; lastMs: number | null };
  memoryBytes: number | null;
  /** Every code seen this session, with counts. */
  codes: CodeCount[];
}

export const REPORT_TITLE = 'JSON Parity diagnostic report (built locally; contains no document content)';

const SEP = ' · ';
const NONE = '—';

const ms = (n: number): string => `${formatInt(Math.round(n))} ms`;
const yesNo = (b: boolean): string => (b ? 'yes' : 'no');

/** `1234567` → `1.2 M`; smaller numbers in full. */
function compact(n: number): string {
  return n >= 1_000_000 ? `${(n / 1_000_000).toFixed(1)} M` : formatInt(n);
}

function codes(list: readonly CodeCount[]): string {
  const valid = list.filter(([code]) => CODE_RE.test(code));
  return valid.length === 0 ? NONE : valid.map(([code, n]) => `${code}×${n}`).join(' ');
}

function plural(n: number, word: string): string {
  return `${formatInt(n)} ${word}${n === 1 ? '' : 's'}`;
}

function buildLine(r: ReportInput): string {
  const theme = r.theme.choice === 'system' ? `system (${r.theme.dark ? 'dark' : 'light'})` : r.theme.choice;
  return `Build: ${r.build}${SEP}Offline cache: ${r.offlineCache ?? 'none'}${SEP}Theme: ${theme}`;
}

function deviceLine(r: ReportInput): string {
  const v = r.viewport;
  const parts = [`Viewport: ${v.width}×${v.height} @${v.dpr}x`];
  if (r.cores !== null) parts.push(`Cores: ${r.cores}`);
  if (r.deviceMemoryGb !== null) parts.push(`Device memory: ${r.deviceMemoryGb} GB`);
  parts.push(`Service worker: ${r.swControlling ? 'controlling' : 'not'}`);
  return parts.join(SEP);
}

function featuresLine(r: ReportInput): string {
  return `Features: ${FEATURE_NAMES.map((f) => `${f} ${r.features[f] ? '✓' : '✗'}`).join(SEP)}`;
}

function sessionLine(r: ReportInput): string {
  const s = r.session;
  const total = s.csp.reduce((sum, c) => sum + c.count, 0);
  const detail = s.csp.length === 0 ? '' : ` (${s.csp.map((c) => `${c.directive}×${c.count}`).join(' ')})`;
  return `Session: ${formatInt(s.minutes)} min since load${SEP}engine restarts: ${s.restarts}${SEP}CSP violations: ${total}${detail}`;
}

function docLine(label: string, d: DocReport): string {
  const parts: string[] = [d.source, d.state];
  if (d.bytes !== null) parts.push(`${formatInt(d.bytes)} B`);
  if (d.nodes !== null) parts.push(`${formatInt(d.nodes)} nodes`);
  if (d.parseMs !== null) parts.push(`parse ${ms(d.parseMs)}`);
  if (d.hashMs !== null) parts.push(`rehash ${ms(d.hashMs)}`);
  parts.push(`codes: ${codes(d.codes)}`);
  return `Document ${label}: ${parts.join(SEP)}`;
}

function optionsLine(r: ReportInput): string {
  const o = r.options;
  const types = o.ruleTypes.length > 0 ? ` (${o.ruleTypes.join(', ')})` : '';
  return [
    `Options: ${plural(o.rules, 'key rule')}${types}`,
    `tolerance ${o.tolerance}`,
    plural(o.ignore, 'ignore pattern'),
    `sort keys ${o.sortKeys ? 'on' : 'off'}`,
  ].join(SEP);
}

function diffLine(r: ReportInput): string {
  const d = r.diff;
  if (!d) return `Diff: ${r.diffState}`;
  const c = d.counts;
  return [
    `Diff: ${r.diffState} ${ms(d.ms)}`,
    `${formatInt(d.units)} units`,
    `Myers steps ${compact(d.myersSteps)}`,
    `patience fallbacks ${d.patienceFallbacks}`,
    `+${c.add} −${c.remove} ~${c.change} ⇄${c.replace} ↕${c.move}`,
    `truncated ${yesNo(d.truncated)}`,
    `rows ${formatInt(d.rows)}`,
    `ignored A ${formatInt(d.ignoredA)} / B ${formatInt(d.ignoredB)}`,
  ].join(SEP);
}

function exportLine(r: ReportInput): string {
  const e = r.exports;
  const last =
    e.lastBytes !== null && e.lastMs !== null ? ` (${formatInt(e.lastBytes)} B, ${ms(e.lastMs)})` : '';
  const memory = r.memoryBytes === null ? 'unknown' : `${formatInt(Math.round(r.memoryBytes / 1_048_576))} MiB`;
  return `Export: patch ${e.patches}×${last}${SEP}WASM memory: ${memory}`;
}

/** The report text, one fact per segment, ending with a newline. */
export function buildReport(r: ReportInput): string {
  return (
    [
      REPORT_TITLE,
      buildLine(r),
      `Browser: ${r.userAgent}`,
      deviceLine(r),
      featuresLine(r),
      sessionLine(r),
      docLine('A', r.docs[0]),
      docLine('B', r.docs[1]),
      optionsLine(r),
      diffLine(r),
      exportLine(r),
      `Codes seen: ${codes(r.codes)}`,
    ].join('\n') + '\n'
  );
}
