// Key-rule suggestion chips (SPEC §15.3). Never applied automatically;
// dismissals are remembered per path for the session (this page's lifetime).

import type { Suggestion } from '../worker/protocol';
import type { RuleOption } from './options';

export class Dismissals {
  private readonly paths = new Set<string>();

  dismiss(path: string): void {
    this.paths.add(path);
  }

  has(path: string): boolean {
    return this.paths.has(path);
  }
}

/** Suggestions to show: both sides' suggestions, one per path (A first),
 *  minus dismissed paths and paths that already have a rule. */
export function visibleSuggestions(
  lists: readonly (readonly Suggestion[])[],
  rules: readonly RuleOption[],
  dismissed: Dismissals,
): Suggestion[] {
  const ruled = new Set(rules.map((r) => r.path.trim()));
  const seen = new Set<string>();
  const out: Suggestion[] = [];
  for (const s of lists.flat()) {
    if (seen.has(s.path) || ruled.has(s.path) || dismissed.has(s.path)) continue;
    seen.add(s.path);
    out.push(s);
  }
  return out;
}

/** The rule added when a suggestion is accepted: a `Field` rule for the
 *  generalized path. */
export function ruleFor(s: Suggestion): RuleOption {
  return { path: s.path, type: 'field', fields: s.field };
}
