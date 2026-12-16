// Keyboard shortcuts (SPEC §15.5) and the "not while typing" focus guard.

export type ShortcutAction = 'next' | 'prev' | 'compare' | 'open' | 'help' | 'escape';

/** The parts of an element the guard looks at (a DOM element in the page). */
export interface FocusLike {
  tagName: string;
  isContentEditable?: boolean;
  type?: string;
  readOnly?: boolean;
  shadowRoot?: { activeElement: FocusLike | null } | null;
}

/** Input types that don't take text. */
const NON_TEXT_INPUTS = new Set([
  'button',
  'checkbox',
  'color',
  'file',
  'image',
  'radio',
  'range',
  'reset',
  'submit',
]);

/** The focused element, looking inside open shadow roots (the editors are
 *  mounted in shadow roots, so `document.activeElement` is their host). */
export function deepActive(active: FocusLike | null): FocusLike | null {
  let el = active;
  for (let depth = 0; el?.shadowRoot?.activeElement && depth < 8; depth++) {
    el = el.shadowRoot.activeElement;
  }
  return el;
}

/** Whether keys typed now go into an editable element. */
export function isEditable(el: FocusLike | null): boolean {
  if (!el) return false;
  if (el.isContentEditable === true) return true;
  const tag = el.tagName.toUpperCase();
  if (tag === 'TEXTAREA' || tag === 'SELECT') return el.readOnly !== true;
  if (tag !== 'INPUT') return false;
  return !NON_TEXT_INPUTS.has((el.type ?? 'text').toLowerCase()) && el.readOnly !== true;
}

export interface KeyLike {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey?: boolean;
}

/** The action for a key press, given whether focus is in an editable
 *  element. `Ctrl/⌘ + Enter`, `Ctrl/⌘ + O` and `Esc` work anywhere; `n`,
 *  `p` and `?` only outside editable elements. */
export function shortcutFor(e: KeyLike, editable: boolean): ShortcutAction | null {
  const mod = e.ctrlKey || e.metaKey;
  if (mod && !e.altKey) {
    if (e.key === 'Enter') return 'compare';
    if (e.key.toLowerCase() === 'o') return 'open';
    return null;
  }
  if (e.key === 'Escape') return 'escape';
  if (editable || e.altKey || mod) return null;
  if (e.key === 'n') return 'next';
  if (e.key === 'p') return 'prev';
  if (e.key === '?') return 'help';
  return null;
}
