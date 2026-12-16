// Labels, placeholders, hints and tooltip texts for the options bar
// (SPEC §15.1), kept next to the semantics they describe (§10.6, §10.7,
// §11, §14.4).

import type { KeyType, ToleranceMode } from './options';

/** Key-type dropdown labels that explain themselves. */
export const KEY_TYPE_LABEL: Record<KeyType, string> = {
  field: 'Single field',
  composite: 'All of (composite)',
  firstOf: 'First present of',
};

export const KEY_TYPES: readonly KeyType[] = ['field', 'composite', 'firstOf'];

/** Example field lists for the fields input, by key type. */
export const FIELDS_PLACEHOLDER: Record<KeyType, string> = {
  field: 'id',
  composite: 'type, id',
  firstOf: 'id, _id, uuid',
};

/** Example path patterns, cycled through the rule rows. */
export const PATH_PLACEHOLDERS: readonly string[] = ['$.items', '$..users', '$.data[*].children'];

export function pathPlaceholder(index: number): string {
  return PATH_PLACEHOLDERS[index % PATH_PLACEHOLDERS.length] ?? '$.items';
}

export const TOLERANCE_LABEL: Record<ToleranceMode, string> = {
  off: 'Off (exact)',
  abs: 'Absolute',
  rel: 'Relative',
};

export const TOLERANCE_MODES: readonly ToleranceMode[] = ['off', 'abs', 'rel'];

/** The unit hint under the ε input. */
export const TOLERANCE_HINT: Record<ToleranceMode, string> = {
  off: 'Numbers must be exactly equal.',
  abs: 'Largest allowed difference |a − b|, e.g. 1e-9 or 0.5.',
  rel: 'Allowed difference as a fraction of the larger value, e.g. 0.01 = 1%.',
};

export const EMPTY_RULES_TEXT =
  'No rules — arrays are matched by content. Add a rule to match items by an id field.';

export const HELP = {
  arrayKeys: 'Match array items by an id field instead of by content.',
  tolerance: 'Treat nearly equal numbers as unchanged.',
  sortKeys: 'Show object members in A–Z order.',
  ignore: 'Members matching these paths are left out of the comparison.',
} as const;

/** Example ignore patterns, cycled through the pattern rows. */
export const IGNORE_PLACEHOLDERS: readonly string[] = ['$..updatedAt', '$.meta', '$.items[*].etag'];

export function ignorePlaceholder(index: number): string {
  return IGNORE_PLACEHOLDERS[index % IGNORE_PLACEHOLDERS.length] ?? '$..updatedAt';
}

export const EMPTY_IGNORE_TEXT = 'Nothing ignored — every member is compared.';

export const TIP = {
  arrayKeys:
    'Rules are checked top to bottom and the first rule whose path matches an array wins. ' +
    'Paths are matched against the Original side. Matched items are paired by key, so ' +
    'reordering shows as moves, not as removes and adds.',
  path:
    'Path pattern of the array on the Original side; it must match the whole path. ' +
    '$ is the root, [*] any index, .. any depth. E.g. $.items, $..users, $.data[*].children.',
  keyType:
    'Single field: one field identifies an item. All of: every listed field must be present ' +
    'and together they identify it. First present of: the first listed field the item has.',
  fields:
    'Comma-separated field names: 1 for Single field, 2–8 otherwise. Items missing the ' +
    'field(s) are matched by content.',
  addRule: 'Add an array key rule (up to 64).',
  addRuleFull: 'At most 64 array key rules (O004).',
  removeRule: 'Remove this rule.',
  tolerance:
    'Only applied when comparing two numbers that are already paired; never used to match ' +
    'array items or keys. Differences within tolerance are not reported.',
  mode: 'Off: exact comparison. Absolute: |a − b| ≤ ε. Relative: |a − b| ≤ ε × max(|a|, |b|).',
  epsilon: 'A finite number greater than 0. Absolute: e.g. 1e-9. Relative: e.g. 0.01 = 1%.',
  sortKeys:
    'Display only: orders object members by key on both sides. It does not change the diff, ' +
    'the change count or the exported patch.',
  ignore:
    'Object members whose path matches a pattern are left out of the comparison, the ' +
    'change count and the exported patch; they show greyed out with ⊘. Each side is matched ' +
    'against its own paths. A pattern must end with a key, e.g. $..updatedAt, $.meta or ' +
    '$.items[*].etag. Prefer [*] to [n]: positions differ between the sides.',
  ignorePattern:
    'Path pattern of the members to ignore: $ is the root, .name a key, [*] any index, ' +
    '.. any depth. It must end with a key step.',
  addIgnore: 'Add an ignore pattern (up to 64).',
  addIgnoreFull: 'At most 64 ignore patterns (O005).',
  removeIgnore: 'Remove this pattern.',
} as const;
