// The diagnostic report (SPEC §15.8): the builder's exact text, the
// collector's privacy guarantee (sentinels in every event field never
// reach the report) and the feature checks it lists.

import { describe, expect, it } from 'vitest';
import type { Diagnostic, ReadyMsg, Summary } from '../worker/protocol';
import { FEATURE_NAMES, featureChecks, featuresOk } from './features';
import { DEFAULT_OPTIONS, type UiOptions } from './options';
import { buildReport, CODE_RE, CSP_DIRECTIVES, type ReportInput } from './report';
import { SessionStats, type ReportEnvironment } from './sessionStats';

const allFeatures = Object.fromEntries(FEATURE_NAMES.map((f) => [f, true])) as ReportInput['features'];

const INPUT: ReportInput = {
  build: '0.2.0+3f9c1a2b7d4e',
  offlineCache: 'jsonparity-0123456789abcdef',
  theme: { choice: 'system', dark: true },
  userAgent: 'Mozilla/5.0 (Macintosh) Test/1.0',
  viewport: { width: 1440, height: 900, dpr: 2 },
  cores: 8,
  deviceMemoryGb: 8,
  swControlling: true,
  features: { ...allFeatures, ClipboardItem: false },
  session: { minutes: 12, restarts: 0, csp: [] },
  docs: [
    {
      source: 'file',
      state: 'valid',
      bytes: 1_234_567,
      nodes: 61_002,
      parseMs: 48.4,
      hashMs: 3.2,
      codes: [['W002', 3]],
    },
    { source: 'editor', state: 'valid', bytes: 1_230_001, nodes: 60_880, parseMs: 47, hashMs: 3, codes: [] },
  ],
  options: { rules: 2, ruleTypes: ['composite', 'field'], tolerance: 'abs', ignore: 1, sortKeys: false },
  diffState: 'done',
  diff: {
    ms: 41,
    units: 52_310,
    myersSteps: 1_234_567,
    patienceFallbacks: 0,
    counts: { add: 2, remove: 1, change: 5, replace: 0, move: 1 },
    truncated: false,
    rows: 1_240,
    ignoredA: 3,
    ignoredB: 3,
  },
  exports: { patches: 1, lastBytes: 12_345, lastMs: 9 },
  memoryBytes: 96 * 1_048_576,
  codes: [
    ['E002', 1],
    ['O001', 1],
    ['W002', 3],
  ],
};

const GOLDEN = `JSON Parity diagnostic report (built locally; contains no document content)
Build: 0.2.0+3f9c1a2b7d4e · Offline cache: jsonparity-0123456789abcdef · Theme: system (dark)
Browser: Mozilla/5.0 (Macintosh) Test/1.0
Viewport: 1440×900 @2x · Cores: 8 · Device memory: 8 GB · Service worker: controlling
Features: wasm-simd ✓ · bulk-memory ✓ · module-workers ✓ · blob-stream ✓ · text-decoder ✓ · message-channel ✓ · clipboard ✓ · ClipboardItem ✗
Session: 12 min since load · engine restarts: 0 · CSP violations: 0
Document A: file · valid · 1,234,567 B · 61,002 nodes · parse 48 ms · rehash 3 ms · codes: W002×3
Document B: editor · valid · 1,230,001 B · 60,880 nodes · parse 47 ms · rehash 3 ms · codes: —
Options: 2 key rules (composite, field) · tolerance abs · 1 ignore pattern · sort keys off
Diff: done 41 ms · 52,310 units · Myers steps 1.2 M · patience fallbacks 0 · +2 −1 ~5 ⇄0 ↕1 · truncated no · rows 1,240 · ignored A 3 / B 3
Export: patch 1× (12,345 B, 9 ms) · WASM memory: 96 MiB
Codes seen: E002×1 O001×1 W002×3
`;

/** Every string in a value, with its path. */
function strings(value: unknown, path = '$'): [string, string][] {
  if (typeof value === 'string') return [[path, value]];
  if (Array.isArray(value)) return value.flatMap((v, i) => strings(v, `${path}[${i}]`));
  if (typeof value === 'object' && value !== null) {
    return Object.entries(value).flatMap(([k, v]) => strings(v, `${path}.${k}`));
  }
  return [];
}

/** The enum values a report input may hold besides the free-form fields. */
const ENUMS = new Set<string>([
  'system', 'light', 'dark',
  'empty', 'editor', 'file', 'pasted', 'parsing', 'valid', 'invalid',
  'field', 'composite', 'firstOf', 'off', 'abs', 'rel',
  'none', 'running', 'done', 'stale',
  ...CSP_DIRECTIVES,
]);
/** The only free-form strings: build id, cache name, user agent. */
const FREE = new Set(['$.build', '$.offlineCache', '$.userAgent']);

function expectOnlyAllowedStrings(input: ReportInput): void {
  for (const [path, s] of strings(input)) {
    if (FREE.has(path)) continue;
    expect(ENUMS.has(s) || CODE_RE.test(s), `${path} = ${s}`).toBe(true);
  }
}

describe('buildReport', () => {
  it('renders the golden report', () => {
    expect(buildReport(INPUT)).toBe(GOLDEN);
  });

  it('holds no free-form strings but the build id, cache name and user agent', () => {
    expectOnlyAllowedStrings(INPUT);
  });

  it('renders an empty session before any input', () => {
    const text = buildReport({
      ...INPUT,
      offlineCache: null,
      cores: null,
      deviceMemoryGb: null,
      swControlling: false,
      docs: [
        { source: 'empty', state: 'empty', bytes: null, nodes: null, parseMs: null, hashMs: null, codes: [] },
        { source: 'empty', state: 'empty', bytes: null, nodes: null, parseMs: null, hashMs: null, codes: [] },
      ],
      diffState: 'none',
      diff: null,
      exports: { patches: 0, lastBytes: null, lastMs: null },
      memoryBytes: null,
      codes: [],
      session: { minutes: 0, restarts: 1, csp: [{ directive: 'connect-src', count: 2 }] },
    });
    expect(text).toContain('Offline cache: none');
    expect(text).toContain('Viewport: 1440×900 @2x · Service worker: not\n');
    expect(text).toContain('engine restarts: 1 · CSP violations: 2 (connect-src×2)');
    expect(text).toContain('Document A: empty · empty · codes: —\n');
    expect(text).toContain('Diff: none\n');
    expect(text).toContain('Export: patch 0× · WASM memory: unknown\n');
    expect(text).toContain('Codes seen: —\n');
  });
});

describe('SessionStats', () => {
  const SENTINEL = 'jp-sentinel-7c1f';
  const diag = (code: string): Diagnostic => ({
    code,
    severity: 'warning',
    message: `Duplicate key "${SENTINEL}" at ${SENTINEL}`,
    offset: 1,
    line: 1,
    col: 2,
    related: null,
    hint: SENTINEL,
  });
  const ready = (doc: 'A' | 'B', ok: boolean): ReadyMsg => ({
    type: 'ready',
    doc,
    gen: 1,
    ok,
    diagnostics: [diag('W002'), diag(SENTINEL), diag(ok ? 'W002' : 'E002')],
    nodes: 12,
    bytes: 345,
    rootHash: SENTINEL,
    suggestions: [{ path: `$.${SENTINEL}`, field: SENTINEL }],
    parseMs: 4,
    hashMs: 1,
  });
  const summary: Summary = {
    counts: { add: 1, remove: 0, change: 2, replace: 0, move: 0 },
    total: 3,
    truncated: false,
    totalRows: 40,
    identical: false,
    equivalent: false,
    warnings: [diag('W004')],
    ignored: { A: 1, B: 2 },
    stats: { units: 100, myersSteps: 7, patienceFallbacks: 0 },
  };
  const options: UiOptions = {
    rules: [{ path: `$.${SENTINEL}`, type: 'composite', fields: `${SENTINEL}, b` }],
    tolerance: { mode: 'rel', epsilon: SENTINEL },
    sortKeys: true,
    ignore: [`$..${SENTINEL}`],
  };
  const env: ReportEnvironment = {
    build: 'dev',
    offlineCache: `jsonparity-${SENTINEL}`,
    theme: { choice: 'dark', dark: true },
    userAgent: 'UA/1.0\nsecond line',
    viewport: { width: 800, height: 600, dpr: 1 },
    cores: 4,
    deviceMemoryGb: null,
    swControlling: false,
    features: allFeatures,
    memoryBytes: 2 * 1_048_576,
  };

  it('keeps sentinels in names, paths, messages and patterns out of the report', () => {
    let t = 0;
    const stats = new SessionStats(() => t);
    // A picked file: the store passes its source; the name is never given.
    stats.input('A', 'file');
    stats.input('B', SENTINEL);
    stats.ready('A', ready('A', true));
    stats.ready('B', ready('B', false));
    stats.diffDone(summary, 12);
    stats.error(SENTINEL);
    stats.error('O001');
    stats.csp(SENTINEL);
    stats.csp('connect-src');
    stats.patch(99, 5);
    t = 125_000;
    const input = stats.snapshot(env, options, 'done');
    const text = buildReport(input);
    expect(text).not.toContain(SENTINEL);
    expect(text).toContain('Browser: UA/1.0 second line\n');
    expectOnlyAllowedStrings(input);
    expect(input.offlineCache).toBeNull();
    expect(text).toContain('Session: 2 min since load · engine restarts: 0 · CSP violations: 2 (other×1 connect-src×1)');
    expect(text).toContain('Document A: file · valid · 345 B · 12 nodes · parse 4 ms · rehash 1 ms · codes: W002×2\n');
    expect(text).toContain('Document B: empty · invalid · 345 B · 12 nodes · parse 4 ms · rehash 1 ms · codes: E002×1 W002×1\n');
    expect(text).toContain('Options: 1 key rule (composite) · tolerance rel · 1 ignore pattern · sort keys on\n');
    expect(text).toContain('Export: patch 1× (99 B, 5 ms) · WASM memory: 2 MiB\n');
    expect(text).toContain('Codes seen: E002×1 O001×1 W002×3 W004×1\n');
  });

  it('follows swaps and restarts, keeping only counters', () => {
    const stats = new SessionStats(() => 0);
    stats.input('A', 'pasted');
    stats.ready('A', ready('A', true));
    stats.swap();
    let input = stats.snapshot(env, DEFAULT_OPTIONS, 'none');
    expect(input.docs[1]).toMatchObject({ source: 'pasted', state: 'valid' });
    expect(input.docs[0]).toMatchObject({ source: 'empty', state: 'empty' });
    stats.restart();
    input = stats.snapshot(env, DEFAULT_OPTIONS, 'running');
    expect(input.session.restarts).toBe(1);
    expect(input.docs[1]).toMatchObject({ source: 'pasted', state: 'parsing', bytes: null });
    expect(buildReport(input)).toContain('Options: 0 key rules · tolerance off · 0 ignore patterns · sort keys off\n');
  });
});

describe('featureChecks', () => {
  it('lists every feature as a boolean, in report order', () => {
    const checks = featureChecks();
    expect(Object.keys(checks)).toEqual([...FEATURE_NAMES]);
    for (const v of Object.values(checks)) expect(typeof v).toBe('boolean');
    expect(checks['wasm-simd']).toBe(true);
    expect(checks['message-channel']).toBe(true);
    // Node has no Worker: the boot check fails there.
    expect(featuresOk(checks)).toBe(false);
  });
});
