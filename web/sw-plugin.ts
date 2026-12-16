// Emits the service worker (SPEC §15.7): `src/sw.ts`, types stripped and
// minified, as `/sw.js`, with the build hash and the precache list baked in.

import { createHash } from 'node:crypto';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { minify, transformWithOxc, type Plugin } from 'vite';

const SW_SOURCE = join(import.meta.dirname, 'src', 'sw.ts');

/** Files of `public/` the service worker precaches: the manifest and the
 *  icons, PNG and the SVG favicon (not `og.png`, `robots.txt`, `sitemap.xml`
 *  or `_headers`). */
export function publicPrecache(publicDir: string): string[] {
  const icons = readdirSync(join(publicDir, 'icons')).filter((f) => /\.(?:png|svg)$/.test(f));
  return ['manifest.webmanifest', ...icons.map((f) => `icons/${f}`)].sort();
}

/** HTML outputs that are not app pages (never precached). */
const NOT_PAGES = new Set(['404.html']);

/** The URL an HTML output is served at (Cloudflare Pages pretty URLs):
 *  `index.html` at `/`, `x.html` at `/x`, `dir/index.html` at `/dir/`. */
export function pageUrl(file: string): string {
  return `/${file.replace(/(^|\/)index\.html$/, '$1').replace(/\.html$/, '')}`;
}

/** Navigation paths answered from the cache, mapped to their cache key:
 *  every page's URL and its `.html` file path. */
export function pageRoutes(outputFiles: readonly string[]): Record<string, string> {
  const routes: Record<string, string> = {};
  for (const file of pages(outputFiles)) {
    routes[pageUrl(file)] = pageUrl(file);
    routes[`/${file}`] = pageUrl(file);
  }
  return routes;
}

function pages(outputFiles: readonly string[]): string[] {
  return outputFiles.filter((f) => f.endsWith('.html') && !NOT_PAGES.has(f)).sort();
}

/** The precache URLs for the output file names: every HTML page (not
 *  `404.html`), every `assets/` file and the given public files; nothing else. */
export function precacheList(outputFiles: readonly string[], publicFiles: readonly string[]): string[] {
  const pageFiles = pages(outputFiles);
  if (!pageFiles.includes('index.html')) throw new Error('service worker: index.html is missing');
  const assets = outputFiles.filter((f) => f.startsWith('assets/') && !f.endsWith('.map'));
  return [...pageFiles.map(pageUrl).sort(), ...[...assets, ...publicFiles].sort().map((f) => `/${f}`)];
}

/** A short hash of the named contents, independent of their order. */
export function buildHash(files: ReadonlyMap<string, string | Uint8Array>): string {
  const hash = createHash('sha256');
  for (const name of [...files.keys()].sort()) {
    hash.update(`${name}\0`);
    hash.update(files.get(name) ?? '');
    hash.update('\0');
  }
  return hash.digest('hex').slice(0, 16);
}

/** Compiles `src/sw.ts` into a classic worker script. */
export async function compileServiceWorker(
  build: string,
  precache: readonly string[],
  routes: Readonly<Record<string, string>>,
): Promise<string> {
  const source = readFileSync(SW_SOURCE, 'utf8');
  const { code } = await transformWithOxc(source, 'sw.ts', { lang: 'ts', target: 'es2022' });
  const script = code
    .replace(/^export\s*\{\s*\};?\s*$/m, '')
    .replaceAll('__SW_BUILD__', JSON.stringify(build))
    .replaceAll('__SW_PRECACHE__', JSON.stringify(precache))
    .replaceAll('__SW_PAGES__', JSON.stringify(routes));
  if (/\bexport\b|\bimport\b|__SW_/.test(script)) throw new Error('service worker: unresolved module syntax');
  const min = await minify('sw.js', script, { compress: { target: 'es2022' }, mangle: true });
  return min.code;
}

export function serviceWorker(): Plugin {
  let publicDir = '';
  return {
    name: 'jsonparity-service-worker',
    apply: 'build',
    configResolved(config) {
      publicDir = config.publicDir;
    },
    generateBundle: {
      // After Vite has emitted the HTML pages.
      order: 'post',
      async handler(_options, bundle) {
        const publicFiles = publicPrecache(publicDir);
        const list = precacheList(Object.keys(bundle), publicFiles);
        // The hash covers what is precached and the worker's own source.
        const contents = new Map<string, string | Uint8Array>([['sw.ts', readFileSync(SW_SOURCE)]]);
        for (const [name, out] of Object.entries(bundle)) {
          if (list.includes(`/${name}`) || list.includes(pageUrl(name))) {
            contents.set(name, out.type === 'asset' ? out.source : out.code);
          }
        }
        for (const f of publicFiles) contents.set(f, readFileSync(join(publicDir, f)));
        const source = await compileServiceWorker(buildHash(contents), list, pageRoutes(Object.keys(bundle)));
        this.emitFile({ type: 'asset', fileName: 'sw.js', source });
      },
    },
  };
}
