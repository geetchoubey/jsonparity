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

export const TITLE = 'JSON Parity — compare and diff JSON privately in your browser';

export const ROUTES: readonly RouteMeta[] = [
  {
    path: '/',
    file: 'index.html',
    title: TITLE,
    description:
      'Compare JSON online without uploading it. JSON Parity is a free, private, client-side JSON diff: key order ignored, numbers compared by value, arrays matched by content or by key, large files welcome.',
    social: 'A free, private JSON diff that runs entirely in your browser. Nothing is uploaded.',
    ogType: 'website',
    content: null,
  },
  {
    path: '/how-it-works',
    file: 'how-it-works.html',
    title: 'How it works: a semantic JSON diff — JSON Parity',
    description:
      'How JSON Parity compares JSON by meaning: key order ignored, numbers by value, escapes decoded, arrays matched by content or by key with moves, number tolerance, and JSON Patch export.',
    social:
      'Key order, numbers, escapes, arrays by content or key, moves, tolerance and JSON Patch: the rules JSON Parity compares JSON by.',
    ogType: 'article',
    content: 'how-it-works',
  },
  {
    path: '/faq',
    file: 'faq.html',
    title: 'FAQ: comparing JSON privately — JSON Parity',
    description:
      'Answers about JSON Parity, the private, client-side JSON diff: uploads, large files, offline use, key order, arrays and key rules, number tolerance, duplicate keys, accepted JSON and JSON Patch export.',
    social: 'Uploads, large files, offline use, key order, arrays, tolerance and export: common questions about JSON Parity.',
    ogType: 'article',
    content: 'faq',
  },
  {
    path: '/privacy',
    file: 'privacy.html',
    title: 'Privacy — JSON Parity',
    description:
      'JSON Parity compares JSON entirely in your browser: nothing is uploaded, the page makes no requests after load, runs no analytics and sets no cookies.',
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
