// Emits the pre-paint theme script (SPEC §15.6): `src/theme-boot.ts`, types
// stripped, constants substituted and minified, as the hashed asset
// `assets/theme-<hash>.js`, and loads it as a classic, render-blocking
// script where content/page-head.html has its `<!-- theme-boot -->` marker.
// `404.html` ships no JavaScript (SPEC §19.1): there the marker is removed.

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import { minify, transformWithOxc, type Plugin } from 'vite';
import { THEME_COLORS, THEME_KEY } from './src/themeConstants.ts';

const BOOT_SOURCE = join(import.meta.dirname, 'src', 'theme-boot.ts');

/** The page-head marker the script tag replaces. */
export const THEME_MARKER = /<!--\s*theme-boot\s*-->/;

/** Pages that get no boot script (they ship no JavaScript). */
const NO_SCRIPT_PAGES = new Set(['404.html']);

/** The path the dev server serves the compiled script at. */
const DEV_PATH = '/theme-boot.js';

/** Compiles `src/theme-boot.ts` into a minified classic script. */
export async function compileThemeBoot(): Promise<string> {
  const source = readFileSync(BOOT_SOURCE, 'utf8');
  const { code } = await transformWithOxc(source, 'theme-boot.ts', { lang: 'ts', target: 'es2022' });
  const script = code
    .replace(/^export\s*\{\s*\};?\s*$/m, '')
    .replaceAll('__THEME_KEY__', JSON.stringify(THEME_KEY))
    .replaceAll('__THEME_COLORS__', JSON.stringify(THEME_COLORS));
  if (/\bexport\b|\bimport\b|__THEME_/.test(script)) throw new Error('theme boot: unresolved module syntax');
  const min = await minify('theme.js', script, { compress: { target: 'es2022' }, mangle: true });
  return min.code;
}

/** Replaces the marker with the script tag, or removes it on a page that
 *  ships no JavaScript. */
export function injectThemeBoot(html: string, page: string, src: string): string {
  const tag = NO_SCRIPT_PAGES.has(page) ? '' : `<script src="${src}"></script>`;
  return html.replace(THEME_MARKER, tag);
}

export function themeBoot(): Plugin {
  let src = DEV_PATH;
  let isBuild = false;
  return {
    name: 'jsonparity-theme-boot',
    configResolved(config) {
      isBuild = config.command === 'build';
    },
    async buildStart() {
      if (!isBuild) return;
      const source = await compileThemeBoot();
      const hash = createHash('sha256').update(source).digest('hex').slice(0, 10);
      src = `/assets/theme-${hash}.js`;
      this.emitFile({ type: 'asset', fileName: src.slice(1), source });
    },
    configureServer(server) {
      server.middlewares.use(DEV_PATH, (_req, res) => {
        compileThemeBoot().then(
          (code) => {
            res.setHeader('Content-Type', 'text/javascript');
            res.end(code);
          },
          (err: unknown) => {
            res.statusCode = 500;
            res.end(String(err));
          },
        );
      });
    },
    transformIndexHtml: {
      // After Vite has processed the page's own scripts, so the classic
      // script is left as written.
      order: 'post',
      handler: (html, ctx) => injectThemeBoot(html, basename(ctx.filename), src),
    },
  };
}
