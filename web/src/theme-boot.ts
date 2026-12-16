// Pre-paint theme (SPEC §15.6): a classic, render-blocking script in every
// app page's <head>, after the theme-color metas (not in 404.html).
// theme-plugin.ts compiles it to `assets/theme-<hash>.js`, substituting the
// constants of src/themeConstants.ts, so it imports nothing. It applies a
// stored Light or Dark choice before first paint, as `applyTheme`
// (src/state/theme.ts) does; with no valid choice it leaves System alone.

declare const __THEME_KEY__: string;
declare const __THEME_COLORS__: { light: string; dark: string };

(() => {
  let choice: string | null = null;
  try {
    choice = localStorage.getItem(__THEME_KEY__);
  } catch {
    // Storage blocked: System applies.
  }
  if (choice !== 'light' && choice !== 'dark') return;
  document.documentElement.dataset.theme = choice;
  for (const meta of document.querySelectorAll('meta[name="theme-color"]')) {
    meta.setAttribute('content', __THEME_COLORS__[choice]);
  }
})();

export {};
