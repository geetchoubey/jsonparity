// Unified or split results view (issue #8). The default follows the width
// (unified at or below the breakpoint); an explicit choice is stored and wins.

import { computed, signal } from '@preact/signals';

export type ViewMode = 'unified' | 'split';

export const VIEW_MODE_KEY = 'jsonparity:diff-view:v1';
/** Matches the CSS breakpoint and the options panel's. */
export const NARROW_QUERY = '(max-width: 899px)';

type ReadStorage = Pick<Storage, 'getItem'>;
type WriteStorage = Pick<Storage, 'setItem'>;

/** The stored choice, or `null` when the user has not chosen. */
export function readViewChoice(storage: ReadStorage | null): ViewMode | null {
  try {
    const v = storage?.getItem(VIEW_MODE_KEY);
    if (v === 'unified' || v === 'split') return v;
  } catch {
    // Unreadable: no choice.
  }
  return null;
}

export function saveViewChoice(storage: WriteStorage | null, mode: ViewMode): void {
  try {
    storage?.setItem(VIEW_MODE_KEY, mode);
  } catch {
    // Not remembered.
  }
}

/** The mode in use: the explicit choice, else the width default. */
export function effectiveViewMode(choice: ViewMode | null, narrow: boolean): ViewMode {
  return choice ?? (narrow ? 'unified' : 'split');
}

function storage(): Storage | null {
  try {
    return globalThis.localStorage;
  } catch {
    return null;
  }
}

function queryNarrow(): MediaQueryList | null {
  return typeof matchMedia === 'function' ? matchMedia(NARROW_QUERY) : null;
}

const mql = queryNarrow();
const choice = signal<ViewMode | null>(readViewChoice(storage()));
/** Whether the screen is at or below the small-screen breakpoint. */
export const narrow = signal(mql?.matches ?? false);
mql?.addEventListener('change', (e) => {
  narrow.value = e.matches;
});

/** The view in use; follows the width only while there is no explicit choice. */
export const viewMode = computed(() => effectiveViewMode(choice.value, narrow.value));

/** Stores an explicit choice. */
export function chooseViewMode(mode: ViewMode): void {
  choice.value = mode;
  saveViewChoice(storage(), mode);
}
