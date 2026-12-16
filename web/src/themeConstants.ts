// Theme constants (SPEC §15.6) shared by the app (src/state/theme.ts) and
// the pre-paint boot script (src/theme-boot.ts, which theme-plugin.ts
// compiles with these values substituted, since it imports nothing).

/** The localStorage key of the theme choice: `light` or `dark`; absent
 *  means System. */
export const THEME_KEY = 'jsonparity:theme:v1';

/** The theme-color meta content of each palette (content/page-head.html
 *  holds the same values for System). */
export const THEME_COLORS = { light: '#ffffff', dark: '#0f1216' } as const;
