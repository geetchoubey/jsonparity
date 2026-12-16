// Pure UI logic: URL hash parsing, status formatting, options persistence,
// the shortcut focus guard, suggestion dismissals, virtualization, cut lines.

import { describe, expect, it } from 'vitest';
import type { ReadyPayload } from '../worker/protocol';
import { loadEngine } from '../worker/wasm';
import { formatBytes, formatInt, statusText } from './format';
import { decodeBase64Any, hashParams, parseHashInputs } from './hash';
import { knownUtf8Bytes, liveDiffApplies, memoryWarning, patchFileName, utf8Length } from './limits';
import { spliceFull, splitCut } from './lineText';
import {
  DEFAULT_OPTIONS,
  OPTIONS_KEY,
  fieldsError,
  ignoreError,
  loadOptions,
  parseStoredOptions,
  saveOptions,
  toWire,
  toleranceError,
  type UiOptions,
} from './options';
import {
  FIELDS_PLACEHOLDER,
  KEY_TYPE_LABEL,
  IGNORE_PLACEHOLDERS,
  KEY_TYPES,
  PATH_PLACEHOLDERS,
  TOLERANCE_HINT,
  TOLERANCE_MODES,
  pathPlaceholder,
} from './optionsHelp';
import { ignorePatternError, patternError } from './pathPattern';
import { deepActive, isEditable, shortcutFor, type FocusLike } from './shortcuts';
import { Dismissals, ruleFor, visibleSuggestions } from './suggestions';
import { MAX_SCROLL_PX, scrollTopFor, virtualWindow } from './virtual';

const text = (b: Uint8Array | null) => (b ? new TextDecoder().decode(b) : null);

describe('URL hash (SPEC §6.4)', () => {
  it('reads data:, values (percent-encoded JSON)', () => {
    const h = parseHashInputs(`#left=data:,${encodeURIComponent('{"a": "x&y=z"}')}`);
    expect(text(h.left)).toBe('{"a": "x&y=z"}');
    expect(h.right).toBeNull();
    expect(h.unsupported).toBe(false);
  });

  it('reads every base64 form, standard and base64url, padded or not', () => {
    const json = '{"k":"é>?"}';
    const std = Buffer.from(json).toString('base64');
    const url = Buffer.from(json).toString('base64url');
    expect(std).toMatch(/[+/=]/);
    for (const prefix of ['data:application/json;base64,', 'data:text/plain;base64,', 'data:base64,']) {
      expect(text(parseHashInputs(`#right=${prefix}${std}`).right)).toBe(json);
      expect(text(parseHashInputs(`#right=${prefix}${url}`).right)).toBe(json);
    }
  });

  it('keeps + in base64 (no URLSearchParams + → space)', () => {
    expect(hashParams('#left=a+b').get('left')).toBe('a+b');
    expect(text(decodeBase64Any('+/8='))).not.toBeNull();
  });

  it('flags other forms and bad base64 as unsupported', () => {
    expect(parseHashInputs('#left=https://example.com/a.json').unsupported).toBe(true);
    expect(parseHashInputs('#left=data:text/html,<b>').unsupported).toBe(true);
    expect(parseHashInputs('#left=data:base64,@@@').unsupported).toBe(true);
    const none = parseHashInputs('#privacy');
    expect(none).toEqual({ left: null, right: null, unsupported: false });
  });

  it('accepts a media type in any case', () => {
    expect(text(parseHashInputs('#left=DATA:Application/JSON;Base64,WzFd').left)).toBe('[1]');
  });
});

const ready = (over: Partial<ReadyPayload> = {}): ReadyPayload => ({
  ok: true,
  diagnostics: [],
  nodes: 12_430,
  bytes: 1_200_000,
  rootHash: 'x',
  suggestions: [],
  ...over,
});

describe('status line (SPEC §15.1)', () => {
  it('formats every state exactly', () => {
    expect(statusText({ status: 'empty', progress: 0, ready: null })).toBe('Empty');
    expect(statusText({ status: 'parsing', progress: 0.437, ready: null })).toBe('Parsing… 43%');
    expect(statusText({ status: 'ready', progress: 1, ready: ready() })).toBe('Valid · 12,430 nodes · 1.2 MB');
    const err = {
      code: 'E002',
      severity: 'error' as const,
      message: "Unexpected character 'x'",
      offset: 40,
      line: 12,
      col: 5,
      related: null,
    };
    expect(statusText({ status: 'invalid', progress: 1, ready: ready({ ok: false, diagnostics: [err] }) })).toBe(
      "Error E002 at 12:5 — Unexpected character 'x'",
    );
  });

  it('appends a warnings count', () => {
    const w = { code: 'W002', severity: 'warning' as const, message: 'dup', offset: 0, line: 1, col: 1, related: null };
    expect(statusText({ status: 'ready', progress: 1, ready: ready({ diagnostics: [w] }) })).toBe(
      'Valid · 12,430 nodes · 1.2 MB · 1 warning',
    );
    expect(statusText({ status: 'ready', progress: 1, ready: ready({ diagnostics: [w, w] }) })).toMatch(/2 warnings$/);
  });

  it('formats sizes and counts', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(999)).toBe('999 B');
    expect(formatBytes(1_000)).toBe('1.0 KB');
    expect(formatBytes(6_500_003)).toBe('6.5 MB');
    expect(formatBytes(999_960)).toBe('1.0 MB');
    expect(formatBytes(3_200_000_000)).toBe('3.2 GB');
    expect(formatInt(1234567)).toBe('1,234,567');
  });
});

describe('size rules', () => {
  it('live diff, memory warning, UTF-8 length and patch names', () => {
    expect(liveDiffApplies(1 << 20, 1 << 20)).toBe(true);
    expect(liveDiffApplies((1 << 20) + 1, 10)).toBe(false);
    // Only a parsed document's UTF-8 size counts: not while it is read, not
    // after it failed (an invalid 3 MB file never shows Compare).
    const big = { bytes: 3 << 20 };
    expect(knownUtf8Bytes({ status: 'ready', ready: big })).toBe(3 << 20);
    expect(knownUtf8Bytes({ status: 'parsing', ready: null })).toBe(0);
    expect(knownUtf8Bytes({ status: 'invalid', ready: big })).toBe(0);
    expect(knownUtf8Bytes({ status: 'empty', ready: null })).toBe(0);
    expect(memoryWarning(256 << 20, 256 << 20)).toBe(false);
    expect(memoryWarning(256 << 20, (256 << 20) + 1)).toBe(true);
    expect(utf8Length('aé€😀')).toBe(new TextEncoder().encode('aé€😀').length);
    expect(utf8Length('\ud800x')).toBe(new TextEncoder().encode('\ud800x').length);
    expect(patchFileName('orders.v2.json')).toBe('orders.v2.patch.json');
    expect(patchFileName('README')).toBe('README.patch.json');
    expect(patchFileName(null)).toBe('jsonparity.patch.json');
  });
});

describe('options persistence (SPEC §11.1)', () => {
  const memory = () => {
    const data = new Map<string, string>();
    return {
      data,
      getItem: (k: string) => data.get(k) ?? null,
      setItem: (k: string, v: string) => {
        data.set(k, v);
      },
    };
  };

  it('round-trips options under jsonparity:options:v1', () => {
    const s = memory();
    const o: UiOptions = {
      rules: [{ path: '$.items', type: 'composite', fields: 'type, id' }],
      tolerance: { mode: 'rel', epsilon: '1e-6' },
      sortKeys: true,
      ignore: ['$..updatedAt', '$.bad['],
    };
    saveOptions(s, o);
    expect([...s.data.keys()]).toEqual([OPTIONS_KEY]);
    expect(loadOptions(s)).toEqual(o);
  });

  it('falls back to defaults for missing or malformed data', () => {
    expect(loadOptions(null)).toEqual(DEFAULT_OPTIONS);
    expect(parseStoredOptions('{nope')).toEqual(DEFAULT_OPTIONS);
    expect(parseStoredOptions('[1]')).toEqual(DEFAULT_OPTIONS);
    const partial = parseStoredOptions(
      JSON.stringify({ rules: [{ path: '$', type: 'bogus', fields: 'id' }, { path: '$.a', type: 'field', fields: 'id' }], tolerance: { mode: 'x' } }),
    );
    expect(partial.rules).toEqual([{ path: '$.a', type: 'field', fields: 'id' }]);
    expect(partial.tolerance.mode).toBe('off');
    // Blobs stored before ignore paths existed still load.
    expect(partial.ignore).toEqual([]);
    expect(parseStoredOptions(JSON.stringify({ ignore: ['$.a', 3, null] })).ignore).toEqual(['$.a']);
  });

  it('survives a throwing storage', () => {
    const broken = {
      getItem: () => {
        throw new Error('denied');
      },
      setItem: () => {
        throw new Error('full');
      },
    };
    expect(loadOptions(broken)).toEqual(DEFAULT_OPTIONS);
    expect(() => {
      saveOptions(broken, DEFAULT_OPTIONS);
    }).not.toThrow();
  });

  it('builds the wire format from valid parts only', () => {
    expect(toWire(DEFAULT_OPTIONS)).toBe('');
    const wire = toWire({
      rules: [
        { path: '$.users', type: 'field', fields: 'id' },
        { path: '$.bad[', type: 'field', fields: 'id' },
        { path: '', type: 'field', fields: '' },
        { path: '$.x', type: 'firstOf', fields: 'id, _id' },
      ],
      tolerance: { mode: 'abs', epsilon: '0.5' },
      sortKeys: false,
      ignore: [],
    });
    expect(JSON.parse(wire)).toEqual({
      arrayKeys: [
        { path: '$.users', key: { type: 'field', fields: ['id'] } },
        { path: '$.x', key: { type: 'firstOf', fields: ['id', '_id'] } },
      ],
      numberTolerance: { mode: 'abs', epsilon: 0.5 },
    });
    const ignoring = toWire({
      ...DEFAULT_OPTIONS,
      ignore: [' $..ts ', '', '$.a[0]', '$..ts', '$.meta'],
    });
    expect(JSON.parse(ignoring)).toEqual({
      arrayKeys: [],
      numberTolerance: null,
      ignore: ['$..ts', '$.meta'],
    });
  });

  it('validates fields (O002) and tolerance (O003)', () => {
    expect(fieldsError({ path: '$', type: 'field', fields: 'id' })).toBeNull();
    expect(fieldsError({ path: '$', type: 'field', fields: 'a,b' })).toMatch(/^Key spec/);
    expect(fieldsError({ path: '$', type: 'composite', fields: 'a' })).toMatch(/^Key spec/);
    expect(fieldsError({ path: '$', type: 'composite', fields: 'a, ' })).toMatch(/^Key spec/);
    expect(fieldsError({ path: '$', type: 'firstOf', fields: 'a,b,c,d,e,f,g,h,i' })).toMatch(/^Key spec/);
    expect(toleranceError({ mode: 'off', epsilon: 'x' })).toBeNull();
    for (const bad of ['', '0', '-1', 'abc', 'Infinity']) {
      expect(toleranceError({ mode: 'abs', epsilon: bad })).toBe('Tolerance must be a finite number > 0');
    }
    expect(toleranceError({ mode: 'rel', epsilon: ' 1e-9 ' })).toBeNull();
  });
});

describe('options bar help texts (SPEC §15.1)', () => {
  it('labels every key type and gives a valid fields example for it', () => {
    expect(KEY_TYPES.map((t) => KEY_TYPE_LABEL[t])).toEqual([
      'Single field',
      'All of (composite)',
      'First present of',
    ]);
    for (const type of KEY_TYPES) {
      expect(fieldsError({ path: '$.items', type, fields: FIELDS_PLACEHOLDER[type] })).toBeNull();
    }
  });

  it('cycles through valid path pattern examples', () => {
    for (const p of PATH_PLACEHOLDERS) expect(patternError(p)).toBeNull();
    expect([0, 1, 2, 3].map(pathPlaceholder)).toEqual([
      '$.items',
      '$..users',
      '$.data[*].children',
      '$.items',
    ]);
  });

  it('has a unit hint for every tolerance mode', () => {
    for (const m of TOLERANCE_MODES) expect(TOLERANCE_HINT[m]).not.toBe('');
    expect(TOLERANCE_HINT.rel).toContain('0.01 = 1%');
  });
});

describe('ignore pattern validation (O001)', () => {
  const patterns = ['$..updatedAt', '$.meta', '$.items[*].etag', '$[""]', '$..*', '$', '$.a[0]', '$..[*]', '$.a.', '$[*]'];

  it('matches the engine message for every pattern', async () => {
    const { createEngine } = await loadEngine();
    const engine = createEngine();
    for (const path of patterns) {
      const result = engine.set_options(JSON.stringify({ ignore: [path] }));
      const engineMsg = result === '' ? null : (JSON.parse(result) as { message: string }[])[0]?.message;
      expect(ignorePatternError(path), path).toBe(engineMsg ?? null);
    }
    expect(ignorePatternError('$.a[0]')).toBe(
      'Invalid path pattern at character 7: an ignore pattern must end with a key step',
    );
    expect(ignoreError('   ')).toBeNull();
    for (const p of IGNORE_PLACEHOLDERS) expect(ignorePatternError(p)).toBeNull();
  });
});

describe('path pattern validation (O001)', () => {
  const patterns = [
    '$',
    '$.items',
    '$.data[*].children',
    '$..users',
    '$["a.b"]',
    '$[0][12].x',
    '$..[*]',
    '$.*',
    'items',
    '$.',
    '$.items[',
    '$[01]',
    '$..[0]',
    '$["unterminated',
    '$["bad\\q"]',
    '$.a b',
    '$[99999999999]',
    '$.é',
  ];

  it('matches the engine message for every pattern', async () => {
    const { createEngine } = await loadEngine();
    const engine = createEngine();
    for (const path of patterns) {
      const result = engine.set_options(
        JSON.stringify({ arrayKeys: [{ path, key: { type: 'field', fields: ['id'] } }] }),
      );
      const engineMsg = result === '' ? null : (JSON.parse(result) as { message: string }[])[0]?.message;
      expect(patternError(path), path).toBe(engineMsg ?? null);
    }
  });
});

describe('shortcuts (SPEC §15.5)', () => {
  const key = (k: string, mods: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean }> = {}) => ({
    key: k,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    ...mods,
  });

  it('n / p / ? only outside editable elements', () => {
    expect(shortcutFor(key('n'), false)).toBe('next');
    expect(shortcutFor(key('p'), false)).toBe('prev');
    expect(shortcutFor(key('?'), false)).toBe('help');
    expect(shortcutFor(key('n'), true)).toBeNull();
    expect(shortcutFor(key('p'), true)).toBeNull();
    expect(shortcutFor(key('?'), true)).toBeNull();
    expect(shortcutFor(key('n', { altKey: true }), false)).toBeNull();
  });

  it('Ctrl/⌘ + Enter, Ctrl/⌘ + O and Esc work anywhere', () => {
    expect(shortcutFor(key('Enter', { ctrlKey: true }), true)).toBe('compare');
    expect(shortcutFor(key('Enter', { metaKey: true }), false)).toBe('compare');
    expect(shortcutFor(key('o', { ctrlKey: true }), true)).toBe('open');
    expect(shortcutFor(key('O', { metaKey: true }), true)).toBe('open');
    expect(shortcutFor(key('Escape'), true)).toBe('escape');
    expect(shortcutFor(key('n', { ctrlKey: true }), false)).toBeNull();
    expect(shortcutFor(key('Enter'), false)).toBeNull();
  });

  it('the focus guard recognizes editable elements, through shadow roots', () => {
    const el = (tagName: string, extra: Partial<FocusLike> = {}): FocusLike => ({ tagName, ...extra });
    expect(isEditable(null)).toBe(false);
    expect(isEditable(el('BUTTON'))).toBe(false);
    expect(isEditable(el('INPUT', { type: 'checkbox' }))).toBe(false);
    expect(isEditable(el('INPUT', { type: 'text' }))).toBe(true);
    expect(isEditable(el('INPUT'))).toBe(true);
    expect(isEditable(el('INPUT', { type: 'search' }))).toBe(true);
    expect(isEditable(el('INPUT', { type: 'text', readOnly: true }))).toBe(false);
    expect(isEditable(el('TEXTAREA'))).toBe(true);
    expect(isEditable(el('SELECT'))).toBe(true);
    expect(isEditable(el('DIV', { isContentEditable: true }))).toBe(true);
    const content = el('DIV', { isContentEditable: true });
    const host = el('DIV', { shadowRoot: { activeElement: content } });
    expect(isEditable(host)).toBe(false);
    expect(deepActive(host)).toBe(content);
    expect(isEditable(deepActive(host))).toBe(true);
  });
});

describe('key-rule suggestions (SPEC §15.3)', () => {
  it('dedupes by path, skips ruled and dismissed paths', () => {
    const d = new Dismissals();
    const a = [
      { path: '$.users', field: 'id' },
      { path: '$.items[*].tags', field: 'key' },
    ];
    const b = [
      { path: '$.users', field: 'uuid' },
      { path: '$.orders', field: '_id' },
    ];
    expect(visibleSuggestions([a, b], [], d).map((s) => s.path)).toEqual(['$.users', '$.items[*].tags', '$.orders']);
    expect(visibleSuggestions([a, b], [], d)[0]?.field).toBe('id');
    d.dismiss('$.orders');
    expect(visibleSuggestions([a, b], [ruleFor(a[0]!)], d).map((s) => s.path)).toEqual(['$.items[*].tags']);
    expect(d.has('$.orders')).toBe(true);
    expect(d.has('$.users')).toBe(false);
  });

  it('accepting makes a Field rule for the generalized path', () => {
    expect(ruleFor({ path: '$.a[*].b', field: 'id' })).toEqual({ path: '$.a[*].b', type: 'field', fields: 'id' });
  });
});

describe('virtualization', () => {
  it('maps the scroll position to rows directly when small', () => {
    const w = virtualWindow({ scrollTop: 200, height: 100 }, 1_000, 20, 2);
    expect([w.first, w.end, w.height]).toEqual([8, 17, 20_000]);
    expect(w.top(10)).toBe(200);
    expect(scrollTopFor(500, 100, 1_000, 20)).toBe(500 * 20 - 40);
    expect(scrollTopFor(0, 100, 1_000, 20)).toBe(0);
    expect(scrollTopFor(999, 100, 1_000, 20)).toBe(20_000 - 100);
  });

  it('caps the height and maps proportionally when huge', () => {
    const total = 10_000_000;
    const h = 400;
    const top = virtualWindow({ scrollTop: 0, height: h }, total, 20, 0);
    expect(top.height).toBe(MAX_SCROLL_PX);
    expect(top.first).toBe(0);
    const end = virtualWindow({ scrollTop: MAX_SCROLL_PX - h, height: h }, total, 20, 0);
    expect(end.end).toBe(total);
    expect(end.top(total - 1) + 20).toBeCloseTo(MAX_SCROLL_PX, 5);
    const s = scrollTopFor(5_000_000, h, total, 20);
    const mid = virtualWindow({ scrollTop: s, height: h }, total, 20, 0);
    expect(mid.first).toBeLessThanOrEqual(5_000_000);
    expect(mid.end).toBeGreaterThan(5_000_000);
  });
});

describe('cut lines (SPEC §14.1)', () => {
  it('splits at the marker and splices the full text', () => {
    const value = `"${'x'.repeat(2_100)}"`;
    const shown = `"key": ${value.slice(0, 2_000)}… (+102 chars),`;
    const cut = splitCut(shown);
    expect(cut).toEqual({ before: `"key": ${value.slice(0, 2_000)}`, marker: '… (+102 chars)', after: ',' });
    expect(spliceFull(cut!, value)).toBe(`"key": ${value},`);
    expect(splitCut('"a": 1,')).toBeNull();
    expect(splitCut('"a": "… (+1,234 chars)"… (+5 chars)')?.marker).toBe('… (+5 chars)');
  });
});
