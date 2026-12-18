// The one-line summary of the options a user has set, shown when the options
// panel is collapsed (issue #6), and the panel's open/closed preference.
// Only the UI flag is stored: never document contents.

import {
  MAX_IGNORE,
  ignoreError,
  isBlankRule,
  splitFields,
  toleranceError,
  validIgnore,
  ruleValid,
  type RuleOption,
  type UiOptions,
} from './options';

export const DEFAULTS_SUMMARY = 'Defaults';
/** Rules listed by name before the rest are counted. */
const MAX_NAMED_RULES = 2;

function ruleText(r: RuleOption): string {
  const fields = splitFields(r.fields).filter((f) => f !== '');
  const path = r.path.trim() || '…';
  const by = r.type === 'field' ? fields.join('') : r.type === 'composite' ? fields.join(' + ') : `first of ${fields.join(', ')}`;
  return `Match ${path} by ${by || '…'}`;
}

/** Trims float noise: 0.1 not 0.10000000000000002. */
const num = (n: number): string => String(Number(n.toPrecision(6)));

function toleranceText(t: UiOptions['tolerance']): string {
  if (toleranceError(t) !== null) return 'Tolerance (invalid)';
  const eps = Number(t.epsilon.trim());
  return t.mode === 'rel' ? `Tolerance ${num(eps * 100)}%` : `Tolerance ±${t.epsilon.trim()}`;
}

/** The parts of the summary, one per option that differs from the default;
 *  empty when nothing is set. A blank rule or ignore row counts as unset. */
export function summaryParts(o: UiOptions): string[] {
  const parts: string[] = [];
  const rules = o.rules.filter((r) => !isBlankRule(r));
  if (rules.length <= MAX_NAMED_RULES) parts.push(...rules.map(ruleText));
  else parts.push(`${rules.length} key rules`);
  if (o.tolerance.mode !== 'off') parts.push(toleranceText(o.tolerance));
  const ignore = o.ignore.map((p) => p.trim()).filter((p) => p !== '');
  const first = ignore[0];
  if (ignore.length === 1 && first !== undefined) {
    parts.push(ignoreError(first) === null ? `Ignore ${first}` : '1 ignored (invalid)');
  } else if (ignore.length > 1) {
    const n = validIgnore(ignore).length;
    parts.push(n === ignore.length ? `${n} ignored` : `${ignore.length} ignored (${ignore.length - n} invalid)`);
  }
  if (o.sortKeys) parts.push('sorted keys');
  return parts;
}

/** The one-line summary: the parts joined by " · ", or `Defaults`. */
export function summarizeOptions(o: UiOptions): string {
  const parts = summaryParts(o);
  return parts.length === 0 ? DEFAULTS_SUMMARY : parts.join(' · ');
}

// ----- open/closed preference ------------------------------------------------------------

export const OPTIONS_OPEN_KEY = 'jsonparity:options-open:v1';
/** Panels start collapsed at or below this width (matches the CSS breakpoint). */
export const NARROW_QUERY = '(max-width: 899px)';

type ReadStorage = Pick<Storage, 'getItem'>;
type WriteStorage = Pick<Storage, 'setItem'>;

/** The stored choice (`1` open, `0` closed); anything else means the user
 *  has not chosen, so the width default applies: open when wide. */
export function readOptionsOpen(storage: ReadStorage | null, narrow: boolean): boolean {
  try {
    const v = storage?.getItem(OPTIONS_OPEN_KEY);
    if (v === '1') return true;
    if (v === '0') return false;
  } catch {
    // Unreadable: use the default.
  }
  return !narrow;
}

/** Remembers an explicit choice; blocked storage is ignored. */
export function saveOptionsOpen(storage: WriteStorage | null, open: boolean): void {
  try {
    storage?.setItem(OPTIONS_OPEN_KEY, open ? '1' : '0');
  } catch {
    // Not remembered.
  }
}

// ----- short form and errors -------------------------------------------------------------

export const SET_SUMMARY = 'Options are set';
export const ERRORS_SUMMARY = 'Options have errors';

/** The summary for small screens: whether anything is set, not what. */
export function shortSummary(o: UiOptions): string {
  return summaryParts(o).length === 0 ? DEFAULTS_SUMMARY : SET_SUMMARY;
}

/** Whether any option is invalid: a rule, tolerance, an ignore pattern, or
 *  too many ignore patterns. Blank rows and rules are unset, not errors. */
export function optionsHaveErrors(o: UiOptions): boolean {
  if (o.rules.some((r) => !isBlankRule(r) && !ruleValid(r))) return true;
  if (toleranceError(o.tolerance) !== null) return true;
  const ignore = o.ignore.map((p) => p.trim()).filter((p) => p !== '');
  return ignore.length > MAX_IGNORE || ignore.some((p) => ignoreError(p) !== null);
}
