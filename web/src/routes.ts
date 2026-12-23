// The app's routes (SPEC §15.1, §19.1): the tool at `/` and the content
// routes. The single source of each route's metadata: the build writes it
// into the route's HTML file (vite.config.ts) and the app applies it on
// in-app navigation. Plain data, so the build can import it.

export const ORIGIN = 'https://jsonparity.com';

/** The content snippets in `web/content/`, one per content route. */
export type ContentName = 'how-it-works' | 'faq' | 'privacy';

export interface RouteMeta {
  path: '/' | '/how-it-works' | '/faq' | '/privacy';
  /** The build input served at `path` (Cloudflare Pages pretty URLs). */
  file: string;
  title: string;
  description: string;
  /** Open Graph / Twitter description. */
  social: string;
  ogType: 'website' | 'article';
  content: ContentName | null;
}

export const TITLE = 'JSON Diff & Compare Tool – Free, Private, In-Browser | JSON Parity';

export const ROUTES: readonly RouteMeta[] = [
  {
    path: '/',
    file: 'index.html',
    title: TITLE,
    description:
      'Compare two JSON files online with a free JSON diff tool. Match arrays by key or content, ignore paths, sort keys, and set numeric tolerance. Runs privately in your browser. No uploads.',
    social: 'A free, private JSON diff that runs entirely in your browser. Nothing is uploaded.',
    ogType: 'website',
    content: null,
  },
  {
    path: '/how-it-works',
    file: 'how-it-works.html',
    title: 'How JSON Parity Compares JSON: Arrays, Keys, Tolerance | JSON Parity',
    description:
      'How JSON Parity compares JSON by meaning: key order ignored, numbers by value, arrays matched by content, ID or composite key, numeric tolerance, ignored paths and JSON Patch export.',
    social:
      'Key order, numbers, escapes, arrays by content or key, moves, tolerance and JSON Patch: the rules JSON Parity compares JSON by.',
    ogType: 'article',
    content: 'how-it-works',
  },
  {
    path: '/faq',
    file: 'faq.html',
    title: 'JSON Compare FAQ: Privacy, Large Files, Arrays by ID | JSON Parity',
    description:
      'Answers about JSON Parity, the free, private JSON diff tool: are files uploaded, large files, offline use, comparing arrays by ID, ignoring properties, number tolerance and JSON vs text diff.',
    social: 'Uploads, large files, offline use, key order, arrays, tolerance and export: common questions about JSON Parity.',
    ogType: 'article',
    content: 'faq',
  },
  {
    path: '/privacy',
    file: 'privacy.html',
    title: 'Privacy: JSON Compared Only in Your Browser | JSON Parity',
    description:
      'JSON Parity compares JSON entirely in your browser: nothing is uploaded, the page makes no requests after load, and there are no accounts, analytics, ads or cookies.',
    social: 'Nothing leaves your browser: no uploads, no requests after load, no analytics, no cookies.',
    ogType: 'article',
    content: 'privacy',
  },
];

export const canonical = (r: RouteMeta): string => `${ORIGIN}${r.path}`;

/** The route at a URL path: its pretty URL or its `.html` file path
 *  (`/faq`, `/faq.html`, `/index.html`), else `null`. */
export function routeFor(pathname: string): RouteMeta | null {
  return ROUTES.find((r) => r.path === pathname || `/${r.file}` === pathname) ?? null;
}
