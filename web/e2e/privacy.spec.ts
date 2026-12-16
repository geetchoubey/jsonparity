// Privacy (SPEC §19, §21): a sentinel string typed into both inputs never
// leaves the page and is never stored; the routes, loaded directly, keep
// the CSP clean and talk to no other origin; 404.html ships no JavaScript.

import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import { headersFor, META_CSP, SITE_RULES } from '../site-headers.ts';
import { editorText, expect, open, setEditor, CONTENT_ROUTES, status, test, TITLE } from './fixtures';

/** Everything the page could have persisted or exposed, as text. */
async function storageDump(page: Page): Promise<Record<string, string>> {
  return page.evaluate(async () => {
    const entries = (s: Storage) => Object.entries(s).flat().join('\n');
    const dbs = typeof indexedDB.databases === 'function' ? await indexedDB.databases() : [];
    return {
      localStorage: entries(localStorage),
      sessionStorage: entries(sessionStorage),
      cookie: document.cookie,
      indexedDB: JSON.stringify(dbs),
      title: document.title,
      url: location.href,
    };
  });
}

/** Cache Storage names, request URLs and response bodies. */
async function cacheDump(page: Page): Promise<string[]> {
  return page.evaluate(async () => {
    if (typeof caches === 'undefined') return [];
    const out: string[] = [];
    for (const name of await caches.keys()) {
      out.push(name);
      const cache = await caches.open(name);
      for (const req of await cache.keys()) {
        const res = await cache.match(req);
        out.push(req.url, res ? await res.text() : '');
      }
    }
    return out;
  });
}

async function runExport(page: Page, item: string): Promise<void> {
  await page.getByRole('button', { name: /^Export/ }).click();
  await page.getByRole('menuitem', { name: item }).click();
}

test('a sentinel in both inputs is never sent or stored', async ({ page, context, browserName }) => {
  if (browserName === 'chromium') await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const sentinel = `jp-sentinel-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  await open(page);
  await page.waitForLoadState('load');
  const requests: string[] = [];
  page.on('request', (r) => {
    if (!/^(data|blob):/.test(r.url())) requests.push(r.url());
  });

  await setEditor(page, 'A', `{"note":"${sentinel} one","n":1,"items":[{"id":1,"v":"${sentinel}"}]}`);
  await setEditor(page, 'B', `{"note":"${sentinel} two","n":2,"items":[{"id":1,"v":"${sentinel}!"}]}`);
  for (const [doc, label] of [['A', 'Original'], ['B', 'Modified']] as const) {
    await expect(status(page, doc)).toHaveText(/^Valid/);
    await page.getByRole('toolbar', { name: `${label} actions` }).getByRole('button', { name: 'Format' }).click();
    await expect.poll(() => editorText(page, doc)).toContain('\n');
    expect(await editorText(page, doc)).toContain(sentinel);
  }
  // Live diff runs by itself; Compare (shortcut) as well.
  await page.keyboard.press('ControlOrMeta+Enter');
  await expect(page.getByTestId('nav-count')).toHaveText(/of 3$/);

  const download = page.waitForEvent('download');
  await runExport(page, 'Download JSON Patch');
  const file = await (await download).path();
  expect(await readFile(file, 'utf8')).toContain(sentinel);
  await runExport(page, 'Copy JSON Patch (≤ 10 MiB)');
  await expect(page.getByTestId('toasts')).not.toBeEmpty();
  await runExport(page, 'Copy summary');

  // The diagnostic report (SPEC §15.8): no sentinel in its text or the clipboard.
  await page.getByRole('button', { name: 'Keyboard shortcuts (?)' }).click();
  await page.getByTestId('help').getByRole('button', { name: 'Copy diagnostic report…' }).click();
  const report = page.getByTestId('report-text');
  await expect(report).toHaveAttribute('aria-busy', 'false');
  expect(await report.textContent()).not.toContain(sentinel);
  await page.getByTestId('report').getByRole('button', { name: 'Copy', exact: true }).click();
  await expect(page.getByTestId('toasts')).toContainText('Diagnostic report copied.');
  if (browserName === 'chromium') {
    expect(await page.evaluate(() => navigator.clipboard.readText())).not.toContain(sentinel);
  }
  await page.keyboard.press('Escape');

  expect(requests).toEqual([]);
  const dump = await storageDump(page);
  for (const [where, text] of Object.entries(dump)) expect(text, where).not.toContain(sentinel);
  expect(dump.title).toBe(TITLE);
  expect(dump.cookie).toBe('');
  expect(JSON.parse(dump.indexedDB ?? '[]')).toEqual([]);
  expect((await cacheDump(page)).join('\n')).not.toContain(sentinel);
  expect(await context.cookies()).toEqual([]);
  expect(page.url()).not.toContain(sentinel);
});

test.describe('routes and the 404 page', () => {
  for (const { path } of CONTENT_ROUTES) {
    test(`${path}, loaded directly: same-origin only, the site headers, CSP clean, nothing stored`, async ({
      page,
      context,
      baseURL,
      csp,
    }) => {
      const origin = new URL(baseURL ?? 'http://localhost').origin;
      const responses: { url: string; headers: Record<string, string> }[] = [];
      page.on('response', (r) => {
        if (r.url().startsWith('http')) responses.push({ url: r.url(), headers: r.headers() });
      });
      await page.goto(path);
      await page.waitForLoadState('load');
      await expect(page.locator('meta[http-equiv="Content-Security-Policy"]')).toHaveAttribute('content', META_CSP);
      await expect(page.locator('main#route-view h1')).toBeVisible();
      expect(responses.some((r) => r.url.endsWith(path))).toBe(true);
      for (const r of responses) {
        expect(new URL(r.url).origin).toBe(origin);
        for (const [name, value] of Object.entries(headersFor(SITE_RULES, new URL(r.url).pathname))) {
          expect(r.headers[name.toLowerCase()], `${name} on ${r.url}`).toBe(value);
        }
      }
      expect(await csp.violations()).toEqual([]);
      expect(await context.cookies()).toEqual([]);
      const keys = await page.evaluate(() => [...Object.keys(localStorage), ...Object.keys(sessionStorage)]);
      for (const k of keys) expect(k).toMatch(/^jsonparity:/);
    });
  }

  test('404.html is static: no scripts, only the page, its stylesheet and the manifest', async ({ page, csp }) => {
    const types: string[] = [];
    const origins = new Set<string>();
    page.on('response', (r) => {
      types.push(r.request().resourceType());
      origins.add(new URL(r.url()).origin);
    });
    await page.goto('/no-such-page');
    await page.waitForLoadState('load');
    await expect(page.locator('script')).toHaveCount(0);
    expect(types).toContain('document');
    expect(types).toContain('stylesheet');
    // WebKit also fetches the linked web app manifest (type manifest or other);
    // Firefox also fetches the linked app icon (type image). All same-origin.
    for (const t of types) expect(['document', 'stylesheet', 'manifest', 'image', 'other']).toContain(t);
    expect([...origins]).toEqual([new URL(page.url()).origin]);
    expect(await csp.violations()).toEqual([]);
  });
});
