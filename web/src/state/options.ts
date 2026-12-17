// Options bar model (SPEC §11.1, §15.1): validation, the engine wire format
// and persistence under `jsonparity:options:v1` (options only, never data).

import { ignorePatternError, patternError } from './pathPattern';

export type KeyType = 'field' | 'composite' | 'firstOf';
export type ToleranceMode = 'off' | 'abs' | 'rel';

export interface RuleOption {
  path: string;
  type: KeyType;
  /** Comma-separated field names, as typed. */
  fields: string;
}

export interface UiOptions {
  rules: RuleOption[];
  tolerance: { mode: ToleranceMode; epsilon: string };
  sortKeys: boolean;
  /** Ignore patterns (SPEC §11.1), as typed. */
  ignore: string[];
}

export const OPTIONS_KEY = 'jsonparity:options:v1';
export const MAX_RULES = 64;
export const MAX_IGNORE = 64;

export const DEFAULT_OPTIONS: UiOptions = {
  rules: [],
  tolerance: { mode: 'off', epsilon: '1e-9' },
  sortKeys: false,
  ignore: [],
};

export const O002_MESSAGE =
  'Key spec must name 1 field (Field) or 2\u20138 fields (Composite/FirstOf), each non-empty';
export const O003_MESSAGE = 'Tolerance must be a finite number > 0';
export const O005_MESSAGE = 'At most 64 ignore patterns';

/** The O001 message of an ignore pattern, or `null` (also when blank). */
export function ignoreError(src: string): string | null {
  const text = src.trim();
  return text === '' ? null : ignorePatternError(text);
}

/** The valid ignore patterns: trimmed, non-blank, without duplicates. */
export function validIgnore(list: readonly string[]): string[] {
  const valid = list.map((p) => p.trim()).filter((p) => p !== '' && ignorePatternError(p) === null);
  return [...new Set(valid)].slice(0, MAX_IGNORE);
}

export function splitFields(fields: string): string[] {
  return fields.split(',').map((f) => f.trim());
}

/** The O002 message for a rule's fields, or `null`. */
export function fieldsError(rule: RuleOption): string | null {
  const fields = splitFields(rule.fields);
  if (fields.some((f) => f === '')) return O002_MESSAGE;
  const ok = rule.type === 'field' ? fields.length === 1 : fields.length >= 2 && fields.length <= 8;
  return ok ? null : O002_MESSAGE;
}

export function pathError(rule: RuleOption): string | null {
  return patternError(rule.path.trim());
}

/** A rule both of whose parts are still empty is ignored, not an error. */
export function isBlankRule(rule: RuleOption): boolean {
  return rule.path.trim() === '' && rule.fields.trim() === '';
}

export function ruleValid(rule: RuleOption): boolean {
  return pathError(rule) === null && fieldsError(rule) === null;
}

/** The O003 message, or `null` (also when tolerance is off). */
export function toleranceError(t: UiOptions['tolerance']): string | null {
  if (t.mode === 'off') return null;
  const text = t.epsilon.trim();
  const eps = Number(text);
  return text !== '' && Number.isFinite(eps) && eps > 0 ? null : O003_MESSAGE;
}

/** The DiffOptions wire JSON (SPEC §11.1) built from the valid parts only:
 *  invalid rules and an invalid tolerance are left out (their messages show
 *  in the options bar). `""` means defaults. */
export function toWire(o: UiOptions): string {
  const arrayKeys = o.rules
    .filter((r) => !isBlankRule(r) && ruleValid(r))
    .slice(0, MAX_RULES)
    .map((r) => ({ path: r.path.trim(), key: { type: r.type, fields: splitFields(r.fields) } }));
  const tol =
    o.tolerance.mode !== 'off' && toleranceError(o.tolerance) === null
      ? { mode: o.tolerance.mode, epsilon: Number(o.tolerance.epsilon.trim()) }
      : null;
  const ignore = validIgnore(o.ignore);
  if (arrayKeys.length === 0 && tol === null && ignore.length === 0) return '';
  const wire: Record<string, unknown> = { arrayKeys, numberTolerance: tol };
  if (ignore.length > 0) wire.ignore = ignore;
  return JSON.stringify(wire);
}

// ----- persistence --------------------------------------------------------------------

const KEY_TYPES: readonly string[] = ['field', 'composite', 'firstOf'];
const MODES: readonly string[] = ['off', 'abs', 'rel'];

const isRecord = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v);

function readRule(v: unknown): RuleOption | null {
  if (!isRecord(v)) return null;
  const { path, type, fields } = v;
  if (typeof path !== 'string' || typeof fields !== 'string') return null;
  if (typeof type !== 'string' || !KEY_TYPES.includes(type)) return null;
  return { path, type: type as KeyType, fields };
}

function readTolerance(v: unknown): UiOptions['tolerance'] {
  if (!isRecord(v)) return { ...DEFAULT_OPTIONS.tolerance };
  const mode = typeof v.mode === 'string' && MODES.includes(v.mode) ? v.mode : 'off';
  const epsilon = typeof v.epsilon === 'string' ? v.epsilon : DEFAULT_OPTIONS.tolerance.epsilon;
  return { mode: mode as ToleranceMode, epsilon };
}

/** Parses stored options; anything malformed falls back to defaults. */
export function parseStoredOptions(text: string | null): UiOptions {
  if (text === null) return structuredClone(DEFAULT_OPTIONS);
  let v: unknown;
  try {
    v = JSON.parse(text);
  } catch {
    return structuredClone(DEFAULT_OPTIONS);
  }
  if (!isRecord(v)) return structuredClone(DEFAULT_OPTIONS);
  const rules = Array.isArray(v.rules)
    ? v.rules
        .map(readRule)
        .filter((r): r is RuleOption => r !== null)
        .slice(0, MAX_RULES)
    : [];
  const ignore = Array.isArray(v.ignore)
    ? v.ignore.filter((p): p is string => typeof p === 'string').slice(0, MAX_IGNORE)
    : [];
  return { rules, tolerance: readTolerance(v.tolerance), sortKeys: v.sortKeys === true, ignore };
}

type StorageLike = Pick<Storage, 'getItem' | 'setItem'>;

export function loadOptions(storage: StorageLike | null): UiOptions {
  try {
    return parseStoredOptions(storage?.getItem(OPTIONS_KEY) ?? null);
  } catch {
    return structuredClone(DEFAULT_OPTIONS);
  }
}

export function saveOptions(storage: StorageLike | null, o: UiOptions): void {
  try {
    storage?.setItem(OPTIONS_KEY, JSON.stringify(o));
  } catch {
    // Storage disabled or full: options just aren't remembered.
  }
}

/** Forgets the saved options, so the next visit starts from the defaults. */
export function removeOptions(storage: Pick<Storage, 'removeItem'> | null): void {
  try {
    storage?.removeItem(OPTIONS_KEY);
  } catch {
    // Storage disabled: nothing was saved.
  }
}

/** Whether two option sets are the same, field by field. */
export function optionsEqual(x: UiOptions, y: UiOptions): boolean {
  const norm = (o: UiOptions) =>
    JSON.stringify([o.rules.map((r) => [r.path, r.type, r.fields]), o.tolerance.mode, o.tolerance.epsilon, o.sortKeys, o.ignore]);
  return norm(x) === norm(y);
}
