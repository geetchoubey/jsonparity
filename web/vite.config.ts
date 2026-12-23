import { existsSync, readFileSync } from 'node:fs';
import type { ServerResponse } from 'node:http';
import { basename, join } from 'node:path';
import preact from '@preact/preset-vite';
import type { Plugin } from 'vite';
import { defineConfig } from 'vitest/config';
import { buildId } from './build-id.ts';
import { headersFor, META_CSP, SITE_RULES } from './site-headers.ts';
import { canonical, ORIGIN, ROUTES, type RouteMeta } from './src/routes.ts';
import { serviceWorker } from './sw-plugin.ts';
import { themeBoot } from './theme-plugin.ts';

/** Adds the CSP `<meta>` to every production HTML page (the routes and
 *  `404.html`), not in dev: the dev server injects inline styles and
 *  connects a WebSocket for HMR. */
function cspMeta(): Plugin {
  return {
    name: 'jsonparity-csp-meta',
    apply: 'build',
    transformIndexHtml: () => [
      {
        tag: 'meta',
        attrs: { 'http-equiv': 'Content-Security-Policy', content: META_CSP },
        injectTo: 'head-prepend',
      },
    ],
  };
}

const CONTENT_DIR = join(import.meta.dirname, 'content');

/** Include modifiers (`<!-- include:NAME MOD=ARG … -->`), applied to the
 *  snippet in order. */
const MODIFIERS: Record<string, (html: string, arg: string) => string> = {
  /** Marks the link to the current route: `current=/faq`. */
  current: (html, path) => html.replace(`<a href="${path}"`, `<a href="${path}" aria-current="page"`),
};

function applyModifiers(snippet: string, mods: string): string {
  let out = snippet;
  for (const mod of mods.trim().split(/\s+/).filter(Boolean)) {
    const [name = '', arg = ''] = mod.split('=');
    const apply = MODIFIERS[name];
    if (!apply) throw new Error(`unknown include modifier: ${mod}`);
    out = apply(out, arg);
  }
  return out;
}

/** A content snippet without its comments, but for the theme-boot marker
 *  (theme-plugin.ts). */
function readSnippet(name: string, dir = CONTENT_DIR): string {
  return readFileSync(join(dir, `${name}.html`), 'utf8')
    .replace(/<!--(?!\s*theme-boot\s*-->)[\s\S]*?-->\s*/g, '')
    .trim();
}

/** Replaces `<!-- include:NAME [MODIFIERS] -->` with `content/NAME.html`
 *  (its comments removed, the modifiers applied), in dev and build (SPEC
 *  §19.1). The app imports the same route content files (src/content.ts). */
export function includeContent(html: string, dir = CONTENT_DIR): string {
  return html.replace(
    /^([ \t]*)<!--\s*include:([a-z-]+)((?:\s+[a-z-]+(?:=\S+)?)*)\s+-->/gm,
    (_m, indent: string, name: string, mods: string) =>
      applyModifiers(readSnippet(name, dir), mods)
        .split('\n')
        .map((line) => (line === '' ? line : indent + line))
        .join('\n'),
  );
}

const escapeAttr = (s: string): string => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');

/** A route's title, description, canonical link and Open Graph / Twitter
 *  tags (SPEC §19.1), from src/routes.ts. */
export function routeHead(r: RouteMeta): string {
  const url = canonical(r);
  return [
    `<title>${escapeAttr(r.title)}</title>`,
    `<meta name="description" content="${escapeAttr(r.description)}" />`,
    `<link rel="canonical" href="${url}" />`,
    '<meta name="robots" content="index, follow, max-snippet:-1, max-image-preview:large, max-video-preview:-1" />',
    `<meta property="og:type" content="${r.ogType}" />`,
    `<meta property="og:title" content="${escapeAttr(r.title)}" />`,
    `<meta property="og:description" content="${escapeAttr(r.social)}" />`,
    `<meta property="og:url" content="${url}" />`,
    `<meta name="twitter:title" content="${escapeAttr(r.title)}" />`,
    `<meta name="twitter:description" content="${escapeAttr(r.social)}" />`,
  ].join('\n');
}

const ENTITIES: Record<string, string> = { '&amp;': '&', '&lt;': '<', '&gt;': '>', '&quot;': '"', '&#39;': "'" };

/** The text of an HTML fragment, whitespace collapsed. */
function plainText(html: string): string {
  return html
    .replace(/<[^>]+>/g, '')
    .replace(/&(?:amp|lt|gt|quot|#39);/g, (e) => ENTITIES[e] ?? e)
    .replace(/\s+/g, ' ')
    .trim();
}

/** The FAQPage JSON-LD of the FAQ content: each `<details>` is a question
 *  (its `<summary>`) and its answer (the rest), so the data always matches
 *  the page (SPEC §19.1). */
export function faqJsonLd(html: string): string {
  const mainEntity = [...html.matchAll(/<summary>([\s\S]*?)<\/summary>([\s\S]*?)<\/details>/g)].map(
    ([, q = '', a = '']) => ({
      '@type': 'Question',
      name: plainText(q),
      acceptedAnswer: { '@type': 'Answer', text: plainText(a) },
    }),
  );
  if (mainEntity.length === 0) throw new Error('faq: no questions found');
  const data = JSON.stringify({ '@context': 'https://schema.org', '@type': 'FAQPage', mainEntity }, null, 2);
  return `<script type="application/ld+json">\n${data.replace(/</g, '\\u003c')}\n</script>`;
}

/** The BreadcrumbList JSON-LD of a content route: Home › the page. */
export function breadcrumbJsonLd(r: RouteMeta): string {
  const name = plainText(readSnippet(r.content ?? '').match(/<h1>([\s\S]*?)<\/h1>/)?.[1] ?? r.path);
  const data = JSON.stringify(
    {
      '@context': 'https://schema.org',
      '@type': 'BreadcrumbList',
      itemListElement: [
        { '@type': 'ListItem', position: 1, name: 'JSON Parity', item: `${ORIGIN}/` },
        { '@type': 'ListItem', position: 2, name, item: canonical(r) },
      ],
    },
    null,
    2,
  );
  return `<script type="application/ld+json">\n${data.replace(/</g, '\\u003c')}\n</script>`;
}

/** Fills a route file's `<!-- route-head -->` and `<!-- faq-jsonld -->`. */
function routeMarkers(html: string, file: string): string {
  const route = ROUTES.find((r) => r.file === file);
  let out = html;
  if (route) {
    const head = route.content ? `${routeHead(route)}\n${breadcrumbJsonLd(route)}` : routeHead(route);
    out = out.replace(/^([ \t]*)<!--\s*route-head\s*-->/m, (_m, indent: string) => indent + head.replaceAll('\n', `\n${indent}`));
  }
  return out.replace(/<!--\s*faq-jsonld\s*-->/, () => faqJsonLd(readSnippet('faq')));
}

/** Pages that must ship no JavaScript (SPEC §19.1): only the not-found
 *  page; the routes load the app. */
const STATIC_FILES = new Set(['404.html']);

/** Fails the build if a static page got an executable script or a module
 *  preload (JSON-LD data blocks are not executable). */
export function assertNoScripts(html: string, page: string): void {
  const scripts = html.match(/<script\b(?![^>]*type="application\/ld\+json")[^>]*>|<link[^>]*modulepreload[^>]*>/g);
  if (scripts) throw new Error(`${page} must ship no JavaScript, found: ${scripts.join(' ')}`);
}

/** Fails the build if a static page got JavaScript: a `post` hook runs
 *  after Vite has injected the build's script and preload tags. */
function staticPagesGuard(): Plugin {
  return {
    name: 'jsonparity-static-pages-guard',
    apply: 'build',
    transformIndexHtml: {
      order: 'post',
      handler: (html, ctx) => {
        const page = basename(ctx.filename);
        if (STATIC_FILES.has(page)) assertNoScripts(html, page);
      },
    },
  };
}

function staticContent(): Plugin {
  return {
    name: 'jsonparity-static-content',
    transformIndexHtml: {
      order: 'pre',
      handler: (html, ctx) => includeContent(routeMarkers(html, basename(ctx.filename))),
    },
    configureServer(server) {
      server.watcher.add(CONTENT_DIR);
      server.watcher.on('change', (file) => {
        if (file.startsWith(CONTENT_DIR)) server.ws.send({ type: 'full-reload' });
      });
    },
  };
}

const DIST = join(import.meta.dirname, 'dist');

function sendNotFound(res: ServerResponse): void {
  res.statusCode = 404;
  res.setHeader('Content-Type', 'text/html; charset=utf-8');
  res.end(readFileSync(join(DIST, '404.html')));
}

/** Test hook (e2e/offline.spec.ts, `vite preview` only): a browser context
 *  with the cookie `jp-test-sw-build=<16 hex digits>` gets `/sw.js` with
 *  that build hash, as after a deployment, without touching `dist/`. */
function testSwBuild(cookie: string | undefined): string | null {
  return /(?:^|;\s*)jp-test-sw-build=([0-9a-f]{16})(?:;|$)/.exec(cookie ?? '')?.[1] ?? null;
}

function sendTestSw(res: ServerResponse, build: string): void {
  const script = readFileSync(join(DIST, 'sw.js'), 'utf8').replace(/jsonparity-[0-9a-f]{16}/, `jsonparity-${build}`);
  res.setHeader('Content-Type', 'text/javascript');
  res.end(script);
}

/** `vite preview` behaves like Cloudflare Pages: each path gets the headers
 *  `public/_headers` gives it, and an unknown path gets `404.html` with
 *  status 404 (no SPA fallback, `appType: 'mpa'`). */
function sitePreview(): Plugin {
  return {
    name: 'jsonparity-site-preview',
    configurePreviewServer(server) {
      server.middlewares.use((req, res, next) => {
        const path = new URL(req.url ?? '/', 'http://localhost').pathname;
        for (const [name, value] of Object.entries(headersFor(SITE_RULES, path))) res.setHeader(name, value);
        const testBuild = path === '/sw.js' ? testSwBuild(req.headers.cookie) : null;
        if (testBuild) sendTestSw(res, testBuild);
        else next();
      });
      // Runs after the static files and the `.html` fallback (`/privacy`).
      return () => {
        server.middlewares.use((req, res, next) => {
          const path = new URL(req.url ?? '/', 'http://localhost').pathname;
          if (path.endsWith('.html') && existsSync(join(DIST, path))) next();
          else sendNotFound(res);
        });
      };
    },
  };
}

export default defineConfig(({ command }) => ({
  appType: 'mpa',
  // The build id of the diagnostic report (SPEC §15.8): a content hash in
  // builds, "dev" in the dev server and tests.
  define: { __JP_BUILD__: JSON.stringify(command === 'build' ? buildId() : 'dev') },
  plugins: [preact(), staticContent(), cspMeta(), themeBoot(), staticPagesGuard(), serviceWorker(), sitePreview()],
  build: {
    rolldownOptions: {
      // Every route has its own HTML file, served at its pretty URL
      // (`faq.html` at /faq: Cloudflare Pages, `vite preview` and the dev
      // server alike), so a direct load gets the route's content.
      input: {
        ...Object.fromEntries(ROUTES.map((r) => [basename(r.file, '.html'), join(import.meta.dirname, r.file)])),
        // Cloudflare Pages serves it, with status 404, for unknown paths.
        notFound: join(import.meta.dirname, '404.html'),
      },
    },
    target: ['chrome119', 'edge119', 'firefox120', 'safari17'],
    // The polyfill fetches preloaded modules; `connect-src 'none'` (SPEC §19).
    modulePreload: { polyfill: false },
  },
  worker: {
    format: 'es',
  },
  test: {
    environment: 'node',
    include: ['src/**/*.test.ts'],
    testTimeout: 20_000,
  },
}));
