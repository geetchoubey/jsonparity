// Theme choice (SPEC §15.6): System (default, follows
// `prefers-color-scheme`), Light or Dark. The choice is stored on its own
// (THEME_KEY: `light` or `dark`; absent means System), applied as
// `data-theme` on <html> and as both theme-color metas' content. The boot
// script (src/theme-boot.ts) applies it before first paint the same way.

import { computed, signal } from '@preact/signals';
import { THEME_COLORS, THEME_KEY } from '../themeConstants';

export type ThemeChoice = 'system' | 'light' | 'dark';

export const THEME_CHOICES: readonly { value: ThemeChoice; label: string }[] = [
  { value: 'system', label: 'System' },
  { value: 'light', label: 'Light' },
  { value: 'dark', label: 'Dark' },
];

interface StorageLike {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

/** What `applyTheme` touches of a document. */
export interface ThemeDocument {
  documentElement: { dataset: Record<string, string | undefined> };
  querySelectorAll(selector: string): Iterable<{
    getAttribute(name: string): string | null;
    setAttribute(name: string, value: string): void;
  }>;
}

/** The stored choice; an unreadable or invalid value means System. */
export function readTheme(storage: StorageLike | null): ThemeChoice {
  try {
    const v = storage?.getItem(THEME_KEY);
    return v === 'light' || v === 'dark' ? v : 'system';
  } catch {
    return 'system';
  }
}

/** Stores the choice (System removes the key); blocked storage is ignored. */
export function saveTheme(storage: StorageLike | null, choice: ThemeChoice): void {
  try {
    if (choice === 'system') storage?.removeItem(THEME_KEY);
    else storage?.setItem(THEME_KEY, choice);
  } catch {
    // Not remembered.
  }
}

/** Sets `data-theme` (none for System) and the theme-color metas: both get
 *  the chosen palette's colour; for System each gets its own media's. */
export function applyTheme(doc: ThemeDocument, choice: ThemeChoice): void {
  const data = doc.documentElement.dataset;
  if (choice === 'system') delete data.theme;
  else data.theme = choice;
  for (const meta of doc.querySelectorAll('meta[name="theme-color"]')) {
    const own = (meta.getAttribute('media') ?? '').includes('dark') ? 'dark' : 'light';
    meta.setAttribute('content', THEME_COLORS[choice === 'system' ? own : choice]);
  }
}

function storage(): StorageLike | null {
  try {
    return globalThis.localStorage;
  } catch {
    return null;
  }
}

/** The current choice. */
export const themeChoice = signal<ThemeChoice>(readTheme(storage()));
/** Whether the OS prefers dark (kept up to date by `startTheme`). */
const systemDark = signal(false);
/** Whether the dark palette is in effect. */
export const themeIsDark = computed(() =>
  themeChoice.value === 'system' ? systemDark.value : themeChoice.value === 'dark',
);

/** Picks, stores and applies a theme. */
export function setTheme(choice: ThemeChoice): void {
  themeChoice.value = choice;
  saveTheme(storage(), choice);
  applyTheme(document, choice);
}

/** Follows the OS preference and choices made in other tabs. */
export function startTheme(win: Window): void {
  const mql = win.matchMedia('(prefers-color-scheme: dark)');
  systemDark.value = mql.matches;
  mql.addEventListener('change', (e) => {
    systemDark.value = e.matches;
  });
  win.addEventListener('storage', (e) => {
    if (e.key !== THEME_KEY && e.key !== null) return;
    themeChoice.value = readTheme(storage());
    applyTheme(win.document, themeChoice.value);
  });
  applyTheme(win.document, themeChoice.value);
}
