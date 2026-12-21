// "Dirty" (issue #5): have the inputs or options changed since the last
// loaded sample, or since the empty default when no sample was loaded?
// Resets and samples ask for confirmation only when this is true.

import { DEFAULT_OPTIONS, optionsEqual, type UiOptions } from './options';

/** What the inputs and options are compared with. */
export interface Baseline {
  a: string;
  b: string;
  options: UiOptions;
}

export const emptyBaseline = (): Baseline => ({ a: '', b: '', options: structuredClone(DEFAULT_OPTIONS) });

/** A side's text, or `null` for a file or pasted-data card (never equal to
 *  a baseline). Blank text counts as empty, as the engine treats it. */
export type SideText = string | null;

const sideChanged = (now: SideText, base: string): boolean =>
  now === null || now.trim() !== base.trim();

export function isDirty(a: SideText, b: SideText, options: UiOptions, base: Baseline): boolean {
  return sideChanged(a, base.a) || sideChanged(b, base.b) || !optionsEqual(options, base.options);
}
