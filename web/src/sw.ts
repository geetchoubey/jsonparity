// The service worker (SPEC §15.7), emitted as /sw.js by sw-plugin.ts, which
// replaces the build hash, the precache list and the page routes below. It
// precaches the app's own files on install and serves them when the network
// is down. It caches nothing else (never an input), handles only same-origin
// GET requests, and accepts one message: {type: "skipWaiting"}.

declare const __SW_BUILD__: string;
declare const __SW_PRECACHE__: readonly string[];
/** Navigation paths (`/`, `/privacy`, `/privacy.html`, …) → cache key. */
declare const __SW_PAGES__: Readonly<Partial<Record<string, string>>>;

const sw = self as unknown as ServiceWorkerGlobalScope;
const CACHE = `jsonparity-${__SW_BUILD__}`;
const PRECACHE = __SW_PRECACHE__;

/** Navigations answered from the cache when the network fails, by path. */
const PAGES = __SW_PAGES__;

/** Precached files that are not pages (assets, manifest, icons), by path. */
const FILES = new Set(PRECACHE.filter((url) => !Object.values(PAGES).includes(url)));

async function precache(): Promise<void> {
  const cache = await caches.open(CACHE);
  await Promise.all(
    PRECACHE.map(async (url) => {
      const res = await fetch(url, { cache: 'no-cache' });
      if (!res.ok) throw new Error(`precache ${url}: ${res.status}`);
      // A redirected response can't answer a navigation: store a plain copy.
      const copy = res.redirected
        ? new Response(await res.blob(), { status: res.status, statusText: res.statusText, headers: res.headers })
        : res;
      await cache.put(url, copy);
    }),
  );
}

async function cached(url: string): Promise<Response | undefined> {
  return (await caches.open(CACHE)).match(url);
}

/** Network first; the precached page when offline. */
async function navigate(request: Request, page: string): Promise<Response> {
  try {
    return await fetch(request);
  } catch (err) {
    const res = await cached(page);
    if (res) return res;
    throw err;
  }
}

/** Precached files belong to this build (the build hash covers them):
 *  cache first. */
async function file(request: Request, path: string): Promise<Response> {
  return (await cached(path)) ?? fetch(request);
}

const isSkipWaiting = (data: unknown): boolean =>
  typeof data === 'object' && data !== null && (data as { type?: unknown }).type === 'skipWaiting';

sw.addEventListener('install', (event) => {
  event.waitUntil(precache());
});

sw.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      const old = (await caches.keys()).filter((name) => name !== CACHE);
      await Promise.all(old.map((name) => caches.delete(name)));
      await sw.clients.claim();
    })(),
  );
});

sw.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET') return;
  const url = new URL(request.url);
  if (url.origin !== sw.location.origin) return;
  if (request.mode === 'navigate') {
    const page = PAGES[url.pathname];
    if (page) event.respondWith(navigate(request, page));
  } else if (FILES.has(url.pathname)) {
    event.respondWith(file(request, url.pathname));
  }
});

sw.addEventListener('message', (event) => {
  if (isSkipWaiting(event.data)) void sw.skipWaiting();
});

export {};
