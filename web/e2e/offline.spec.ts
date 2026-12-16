// Offline use and installation (SPEC §15.7), Chromium only: the service
// worker precaches exactly the app's own files on the first visit, the app
// then loads and compares offline, the page makes no requests after load
// (and the worker none either), inputs never reach Cache Storage, a new
// version waits for "Reload" in the update toast and replaces the old
// cache, and the web app manifest makes the app installable.

import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { BrowserContext, Page } from '@playwright/test';
import { editorText, expect, loadSample, open, setEditor, status, test } from './fixtures';

const DIST = join(import.meta.dirname, '..', 'dist');
const SHOTS = process.env.JP_SHOTS_DIR;

/** The precache list, derived from the build output independently of the
 *  plugin: every page but 404.html, `assets/*`, the manifest and the icons. */
function expectedPrecache(): string[] {
  const pages = readdirSync(DIST)
    .filter((f) => f.endsWith('.html') && f !== '404.html')
    .map((f) => (f === 'index.html' ? '/' : `/${f.replace(/\.html$/, '')}`))
    .sort();
  const files = [
    ...readdirSync(join(DIST, 'assets')).map((f) => `assets/${f}`),
    ...readdirSync(join(DIST, 'icons')).map((f) => `icons/${f}`),
    'manifest.webmanifest',
  ].sort();
  return [...pages, ...files.map((f) => `/${f}`)];
}

interface Seen {
  url: string;
  fromWorker: boolean;
}

/** Records every request of the context: the pages' and the service worker's. */
function recordRequests(context: BrowserContext): Seen[] {
  const seen: Seen[] = [];
  context.on('request', (r) => {
    if (/^(data|blob):/.test(r.url())) return;
    seen.push({ url: r.url(), fromWorker: r.serviceWorker() !== null });
  });
  return seen;
}

/** Waits until the service worker is active and controls the page. */
async function waitControlled(page: Page): Promise<void> {
  await page.evaluate(async () => {
    await navigator.serviceWorker.ready;
    if (navigator.serviceWorker.controller) return;
    await new Promise((resolve) => {
      navigator.serviceWorker.addEventListener('controllerchange', resolve, { once: true });
    });
  });
}

/** Cache names, request URLs (as paths) and response bodies. */
async function cacheState(page: Page): Promise<{ names: string[]; paths: string[]; bodies: string }> {
  return page.evaluate(async () => {
    const names = await caches.keys();
    const paths: string[] = [];
    let bodies = '';
    for (const name of names) {
      const cache = await caches.open(name);
      for (const req of await cache.keys()) {
        paths.push(new URL(req.url).pathname);
        const res = await cache.match(req);
        bodies += `${res ? await res.text() : ''}\n`;
      }
    }
    return { names, paths: paths.sort(), bodies };
  });
}

const pathOf = (url: string): string => new URL(url).pathname;

test.use({ serviceWorkers: 'allow' });

test.beforeEach(({ browserName }) => {
  test.skip(browserName !== 'chromium', 'service worker tests run in Chromium');
});

test('first visit precaches exactly the app files; the app then loads and compares offline', async ({
  page,
  context,
  baseURL,
}) => {
  const origin = new URL(baseURL ?? 'http://localhost').origin;
  const seen = recordRequests(context);
  await open(page);
  await page.waitForLoadState('load');
  const pageAfterLoad: string[] = [];
  page.on('request', (r) => {
    if (!/^(data|blob):/.test(r.url())) pageAfterLoad.push(r.url());
  });
  await waitControlled(page);
  const expected = expectedPrecache();
  // The page itself made no request after load; the install is the worker's.
  expect(pageAfterLoad).toEqual([]);

  // Besides its own script, the worker fetched exactly its precache list,
  // from this site.
  const workerRequests = seen.filter((r) => r.fromWorker);
  for (const r of seen) expect(new URL(r.url).origin, r.url).toBe(origin);
  expect([...new Set(workerRequests.map((r) => pathOf(r.url)))].sort()).toEqual(
    [...expected, '/sw.js'].sort(),
  );

  const stored = await cacheState(page);
  expect(stored.names).toHaveLength(1);
  expect(stored.names[0]).toMatch(/^jsonparity-[0-9a-f]{16}$/);
  expect(stored.paths).toEqual([...expected].sort());

  await context.setOffline(true);
  await page.reload();
  await expect(page.getByRole('heading', { name: 'JSON Parity', exact: true })).toBeVisible();
  await loadSample(page);
  await expect(page.locator('.row').first()).toBeVisible();
  // Every route is precached as its own HTML file and boots the app there.
  for (const [path, h1] of [
    ['/privacy', 'Privacy'],
    ['/faq', 'Frequently asked questions'],
    ['/how-it-works', 'How JSON Parity compares'],
  ] as const) {
    await page.goto(path);
    await expect(page.getByRole('heading', { level: 1, name: h1 })).toBeVisible();
    await expect(page.locator('main#tool')).toBeHidden();
  }
  expect(expectedPrecache()).toEqual(expect.arrayContaining(['/', '/faq', '/how-it-works', '/privacy']));
  // In-app navigation needs nothing from the network.
  await page.getByRole('link', { name: 'JSON Parity', exact: true }).click();
  await expect(page.locator('main#tool')).toBeVisible();
  // An unknown path is not answered from the cache.
  await expect(page.goto('/no-such-page')).rejects.toThrow();
  await context.setOffline(false);
});

test('with the worker active, a whole session makes no requests and caches no input', async ({
  page,
  context,
}) => {
  const sentinel = `jp-sw-sentinel-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  await open(page);
  await waitControlled(page);
  await page.reload();
  await page.waitForLoadState('load');
  await expect(page.getByRole('heading', { name: 'JSON Parity', exact: true })).toBeVisible();
  const after = recordRequests(context);

  await setEditor(page, 'A', `{"note":"${sentinel} one","items":[{"id":1,"v":"${sentinel}"}]}`);
  await setEditor(page, 'B', `{"note":"${sentinel} two","items":[{"id":1,"v":"${sentinel}!"}]}`);
  await expect(status(page, 'B')).toHaveText(/^Valid/);
  await page.getByRole('toolbar', { name: 'Original actions' }).getByRole('button', { name: 'Format' }).click();
  await expect.poll(() => editorText(page, 'A')).toContain('\n');
  await page.keyboard.press('ControlOrMeta+Enter');
  await expect(page.getByTestId('nav-count')).toHaveText(/of 2$/);
  await page.getByRole('button', { name: /^Export/ }).click();
  const download = page.waitForEvent('download');
  await page.getByRole('menuitem', { name: 'Download JSON Patch' }).click();
  await download;
  await page.getByTestId('file-B').setInputFiles({
    name: 'b.json',
    mimeType: 'application/json',
    buffer: Buffer.from(`{"file":"${sentinel}"}`),
  });
  await expect(status(page, 'B')).toHaveText(/^Valid/);
  await loadSample(page);

  expect(after).toEqual([]);
  const stored = await cacheState(page);
  expect(stored.paths).toEqual([...expectedPrecache()].sort());
  expect(stored.bodies).not.toContain(sentinel);
  expect(stored.names.join('\n')).not.toContain(sentinel);
});

test('a new version waits for "Reload" in the update toast, then replaces the old cache', async ({
  page,
  context,
  baseURL,
}) => {
  await open(page);
  await waitControlled(page);
  const [oldCache] = (await cacheState(page)).names;
  expect(oldCache).toBeDefined();

  // A changed /sw.js, as after a deployment: the same script with another
  // build hash. The worker's script request can't be routed, so the preview
  // server serves it to this context (a test-only cookie, vite.config.ts).
  const newCache = 'jsonparity-0123456789abcdef';
  expect(readFileSync(join(DIST, 'sw.js'), 'utf8')).toContain(oldCache);
  await context.addCookies([{ name: 'jp-test-sw-build', value: '0123456789abcdef', url: baseURL ?? '' }]);

  // Opening the page again makes the browser check /sw.js.
  await page.reload();
  const toast = page.getByTestId('toasts').locator('.toast', { hasText: 'New version available' });
  await expect(toast).toBeVisible();
  await expect(toast.getByRole('button', { name: 'Reload' })).toBeVisible();
  // Never applied by itself: the old worker still controls the page.
  expect((await cacheState(page)).names.sort()).toEqual([newCache, oldCache].sort());
  if (SHOTS) await page.screenshot({ path: join(SHOTS, 'update-toast.png') });

  const reloaded = page.waitForEvent('load');
  await toast.getByRole('button', { name: 'Reload' }).click();
  await reloaded;
  await expect(page.getByRole('heading', { name: 'JSON Parity', exact: true })).toBeVisible();
  await expect.poll(async () => (await cacheState(page)).names).toEqual([newCache]);
  await expect(page.getByTestId('toasts').locator('.toast', { hasText: 'New version available' })).toHaveCount(0);
});

test('the web app manifest makes the app installable', async ({ page, request }) => {
  await open(page);
  await expect(page.locator('link[rel="manifest"]')).toHaveAttribute('href', '/manifest.webmanifest');
  await expect(page.locator('link[rel="apple-touch-icon"]')).toHaveAttribute('href', '/icons/apple-touch-icon.png');
  const res = await request.get('/manifest.webmanifest');
  expect(res.headers()['content-type']).toMatch(/^application\/manifest\+json/);
  const manifest = (await res.json()) as Record<string, unknown>;
  expect(manifest).toMatchObject({
    name: 'JSON Parity',
    short_name: 'JSON Parity',
    start_url: '/',
    scope: '/',
    display: 'standalone',
  });
  const icons = manifest.icons as { src: string; sizes: string; purpose: string }[];
  expect(icons.map((i) => `${i.sizes} ${i.purpose}`)).toEqual(['192x192 any', '512x512 any', '512x512 maskable']);
  for (const src of [...icons.map((i) => i.src), '/icons/apple-touch-icon.png']) {
    const png = await request.get(src);
    expect(png.status(), src).toBe(200);
    expect(png.headers()['content-type'], src).toBe('image/png');
  }
  await waitControlled(page);
  const cdp = await page.context().newCDPSession(page);
  const parsed = (await cdp.send('Page.getAppManifest')) as { url: string; errors: unknown[] };
  expect(parsed.url).toMatch(/\/manifest\.webmanifest$/);
  expect(parsed.errors).toEqual([]);
  const { installabilityErrors } = await cdp.send('Page.getInstallabilityErrors');
  if (SHOTS) {
    writeFileSync(join(SHOTS, 'installability.json'), JSON.stringify({ parsed, installabilityErrors }, null, 2));
  }
  expect(installabilityErrors).toEqual([]);
});
