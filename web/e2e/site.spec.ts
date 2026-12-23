// Deployment surface (SPEC §15.1, §19, §19.1): response headers (as `vite
// preview` serves them from public/_headers), the production <meta> CSP,
// per-route titles, canonical URLs and head metadata, JSON-LD, robots.txt
// and the sitemap, the 404 page, the routes' static HTML (also with
// JavaScript off), in-app navigation between the routes, header and footer
// links, and the network boundary.

import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { gzipSync } from 'node:zlib';
import type { Page } from '@playwright/test';
import { headersFor, META_CSP, SITE_HEADERS, SITE_RULES } from '../site-headers.ts';
import {
  CONTENT_ROUTES,
  editorText,
  expect,
  HOST_STATS,
  loadSample,
  open,
  setEditor,
  status,
  test,
  TITLE,
} from './fixtures';

const EXPECTED_CSP =
  "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self'; " +
  "style-src 'self'; img-src 'self' data:; font-src 'none'; connect-src 'none'; manifest-src 'self'; " +
  "form-action 'none'; base-uri 'none'; object-src 'none'; frame-ancestors 'none'";

const CANONICAL = [
  'https://jsonparity.com/',
  'https://jsonparity.com/how-it-works',
  'https://jsonparity.com/faq',
  'https://jsonparity.com/privacy',
];
const REPO = 'https://github.com/geetchoubey/jsonparity';
const ROUTE_PATHS = CONTENT_ROUTES.map((r) => r.path);
const FOOTER = [
  ['How it works', '/how-it-works'],
  ['FAQ', '/faq'],
  ['Privacy', '/privacy'],
  ['Source', REPO],
  ['Feedback', `${REPO}/issues/new`],
];
/** The donate button sits under the nav, outside it. */
const DONATE_HREF = 'https://www.paypal.com/donate/?hosted_button_id=TFTUT4SSZ62NN';

const DIST = join(import.meta.dirname, '..', 'dist');

const meta = (page: Page, attr: 'name' | 'property', key: string) =>
  page.locator(`meta[${attr}="${key}"]`).getAttribute('content');

const siteNav = (page: Page) => page.getByRole('navigation', { name: 'Site' });
/** FAQ and Privacy are in the footer only; How it works is in both. */
const footerLink = (page: Page, name: string) =>
  page.getByRole('navigation', { name: 'Footer' }).getByRole('link', { name, exact: true });
const wordmark = (page: Page) => page.getByRole('link', { name: 'JSON Parity', exact: true });
/** The navbar marks How it works when it is the current route, nothing else. */
async function expectNavCurrent(page: Page, path: string): Promise<void> {
  const current = siteNav(page).locator('a[aria-current="page"]');
  if (path === '/how-it-works') await expect(current).toHaveAttribute('href', path);
  else await expect(current).toHaveCount(0);
}

test.describe('headers and metadata', () => {
  test('public/_headers holds exactly the SPEC §19 headers', () => {
    expect(SITE_HEADERS).toEqual({
      'Content-Security-Policy': EXPECTED_CSP,
      'Strict-Transport-Security': 'max-age=31536000; includeSubDomains',
      'X-Content-Type-Options': 'nosniff',
      'Referrer-Policy': 'no-referrer',
      'Permissions-Policy': 'interest-cohort=()',
      'Cross-Origin-Opener-Policy': 'same-origin',
      'Cross-Origin-Resource-Policy': 'same-origin',
    });
    expect(META_CSP).toBe(EXPECTED_CSP.replace("; frame-ancestors 'none'", ''));
  });

  test('/sw.js has its own CSP and is always revalidated; og.png may be embedded', async ({ request }) => {
    const sw = await request.get('/sw.js');
    expect(sw.status()).toBe(200);
    expect(sw.headers()['content-type']).toMatch(/javascript/);
    expect(sw.headers()['content-security-policy']).toBe("default-src 'none'; connect-src 'self'");
    expect(sw.headers()['cache-control']).toBe('no-cache');
    for (const name of ['Strict-Transport-Security', 'X-Content-Type-Options', 'Cross-Origin-Resource-Policy']) {
      expect(sw.headers()[name.toLowerCase()], name).toBe(SITE_HEADERS[name]);
    }
    const og = await request.get('/og.png');
    expect(og.headers()['cross-origin-resource-policy']).toBe('cross-origin');
    expect(og.headers()['content-security-policy']).toBe(SITE_HEADERS['Content-Security-Policy']);
  });

  test('an unknown path is a real 404: a static page linking home', async ({ page, request }) => {
    const res = await request.get('/no-such-page');
    expect(res.status()).toBe(404);
    expect(res.headers()['content-type']).toMatch(/^text\/html/);
    expect(res.headers()['content-security-policy']).toBe(SITE_HEADERS['Content-Security-Policy']);
    const nav = await page.goto('/no/such/page');
    expect(nav?.status()).toBe(404);
    await expect(page).toHaveTitle('Page not found — JSON Parity');
    await expect(page.getByRole('heading', { level: 1, name: 'Page not found' })).toBeVisible();
    await expect(page.locator('script')).toHaveCount(0);
    await expect(page.locator('meta[http-equiv="Content-Security-Policy"]')).toHaveAttribute('content', META_CSP);
    await expect(page.locator('meta[name="robots"]')).toHaveAttribute('content', 'noindex');
    await expect(page.getByRole('navigation', { name: 'Footer' }).getByRole('link')).toHaveCount(FOOTER.length);
    await page.getByRole('link', { name: /^Go to JSON Parity/ }).click();
    await expect(page).toHaveURL(/\/$/);
    await expect(page.getByRole('heading', { name: 'JSON Parity', exact: true })).toBeVisible();
  });

  test('every response carries the headers of its path', async ({ page }) => {
    const responses: { url: string; headers: Record<string, string> }[] = [];
    page.on('response', (r) => {
      // `vite preview` omits the configured headers on a 304 (revalidated
      // cache hit); Cloudflare sends them on every response.
      // Each URL once: later loads of the same asset may come from the
      // browser's cache, which keeps no HSTS header over plain HTTP.
      const seen = responses.some((x) => x.url === r.url());
      if (r.url().startsWith('http') && r.status() !== 304 && !seen) responses.push({ url: r.url(), headers: r.headers() });
    });
    await open(page);
    await loadSample(page);
    for (const path of ROUTE_PATHS) await page.goto(path);
    // The documents, their scripts and stylesheet, and the worker script.
    expect(responses.length).toBeGreaterThanOrEqual(6);
    expect(responses.some((r) => /worker/i.test(r.url))).toBe(true);
    for (const path of ROUTE_PATHS) expect(responses.some((r) => r.url.endsWith(path)), path).toBe(true);
    for (const r of responses) {
      const expected = headersFor(SITE_RULES, new URL(r.url).pathname);
      for (const [name, value] of Object.entries(SITE_HEADERS)) expect(expected[name], name).toBe(value);
      for (const [name, value] of Object.entries(expected)) {
        expect(r.headers[name.toLowerCase()], `${name} on ${r.url}`).toBe(value);
      }
    }
  });

  test('production index.html: meta CSP, title, canonical URL', async ({ page }) => {
    await open(page);
    await expect(page).toHaveTitle(TITLE);
    const csp = page.locator('meta[http-equiv="Content-Security-Policy"]');
    await expect(csp).toHaveCount(1);
    await expect(csp).toHaveAttribute('content', META_CSP);
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', 'https://jsonparity.com/');
  });

  test('the build ships every route, 404.html, sw.js and the public files, and no benchmark page', () => {
    const files = ['_headers', 'robots.txt', 'sitemap.xml', 'og.png', '404.html', 'sw.js', 'index.html'];
    for (const f of [...files, 'how-it-works.html', 'faq.html', 'privacy.html']) {
      expect(existsSync(join(DIST, f)), f).toBe(true);
    }
    expect(existsSync(join(DIST, 'bench.html'))).toBe(false);
    expect(readdirSync(join(DIST, 'assets')).filter((f) => /bench/i.test(f))).toEqual([]);
  });

  test('index.html, with its intro and footer, is at most 20 KB gzip', () => {
    expect(gzipSync(readFileSync(join(DIST, 'index.html')), { level: 9 }).length).toBeLessThanOrEqual(20_000);
  });
});

/** The JSON-LD blocks of a page that are of a schema.org type. */
async function ldBlocks(page: Page, type: string): Promise<string[]> {
  const all = await page
    .locator('script[type="application/ld+json"]')
    .evaluateAll((els) => els.map((e) => e.textContent));
  return all.filter((t) => (JSON.parse(t) as { '@type': string })['@type'] === type);
}

test.describe('discoverability', () => {
  test('head metadata: description, Open Graph, Twitter, theme colors, SVG favicon', async ({ page, request }) => {
    const requested: string[] = [];
    page.on('request', (r) => requested.push(new URL(r.url()).pathname));
    await open(page);
    expect(await meta(page, 'name', 'description')).toMatch(/^Compare two JSON files online with a free JSON diff tool.*No uploads\.$/);
    expect(await meta(page, 'property', 'og:type')).toBe('website');
    expect(await meta(page, 'property', 'og:site_name')).toBe('JSON Parity');
    expect(await meta(page, 'property', 'og:title')).toBe(TITLE);
    expect(await meta(page, 'property', 'og:description')).toContain('Nothing is uploaded.');
    expect(await meta(page, 'property', 'og:url')).toBe('https://jsonparity.com/');
    expect(await meta(page, 'property', 'og:image')).toBe('https://jsonparity.com/og.png');
    expect(await meta(page, 'property', 'og:image:width')).toBe('1200');
    expect(await meta(page, 'property', 'og:image:height')).toBe('630');
    expect(await meta(page, 'name', 'twitter:card')).toBe('summary_large_image');
    expect(await meta(page, 'name', 'twitter:image')).toBe('https://jsonparity.com/og.png');
    const themes = page.locator('meta[name="theme-color"]');
    await expect(themes).toHaveCount(2);
    await expect(themes.nth(0)).toHaveAttribute('media', '(prefers-color-scheme: light)');
    await expect(themes.nth(1)).toHaveAttribute('media', '(prefers-color-scheme: dark)');
    const icons = page.locator('link[rel="icon"]');
    await expect(icons).toHaveCount(1);
    await expect(icons).toHaveAttribute('href', '/icons/jsonparity.svg');
    await expect(icons).toHaveAttribute('type', 'image/svg+xml');
    const svg = await request.get('/icons/jsonparity.svg');
    expect(svg.status()).toBe(200);
    expect(svg.headers()['content-type']).toMatch(/^image\/svg\+xml/);
    expect(requested).not.toContain('/favicon.ico');
  });

  test('og.png is a 1200×630 PNG under 100 KB, served by the site', async ({ request }) => {
    const png = readFileSync(join(DIST, 'og.png'));
    expect(png.subarray(1, 4).toString('latin1')).toBe('PNG');
    expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([1200, 630]);
    expect(png.length).toBeLessThan(100_000);
    const res = await request.get('/og.png');
    expect(res.status()).toBe(200);
    expect(res.headers()['content-type']).toBe('image/png');
  });

  test('one JSON-LD block describes a free WebApplication', async ({ page }) => {
    await open(page);
    const blocks = page.locator('script[type="application/ld+json"]');
    await expect(blocks).toHaveCount(1);
    const data = JSON.parse((await blocks.textContent()) ?? '') as Record<string, unknown>;
    expect(data).toMatchObject({
      '@context': 'https://schema.org',
      '@type': 'WebApplication',
      name: 'JSON Parity',
      url: 'https://jsonparity.com/',
      applicationCategory: 'DeveloperApplication',
      operatingSystem: 'Any (modern browser)',
      isAccessibleForFree: true,
      offers: { '@type': 'Offer', price: '0' },
    });
    expect(typeof data.description).toBe('string');
    expect(typeof data.browserRequirements).toBe('string');
    // No fabricated ratings or organization.
    for (const k of ['aggregateRating', 'review', 'author', 'publisher', 'creator', 'provider']) {
      expect(data, k).not.toHaveProperty(k);
    }
  });

  test('robots.txt names the sitemap; the sitemap lists exactly the canonical URLs, each served', async ({
    request,
  }) => {
    const robots = await request.get('/robots.txt');
    expect(robots.status()).toBe(200);
    const text = await robots.text();
    expect(text).toMatch(/^User-agent: \*$/m);
    expect(text).toMatch(/^Allow: \/$/m);
    expect(text).toMatch(/^Sitemap: https:\/\/jsonparity\.com\/sitemap\.xml$/m);

    const sitemap = await request.get('/sitemap.xml');
    expect(sitemap.status()).toBe(200);
    const locs = [...(await sitemap.text()).matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1]);
    expect(locs).toEqual(CANONICAL);
    for (const loc of CANONICAL) {
      const res = await request.get(new URL(loc).pathname);
      expect(res.status(), loc).toBe(200);
      expect(res.headers()['content-type']).toMatch(/^text\/html/);
      expect(await res.text()).toContain(`<link rel="canonical" href="${loc}"`);
    }
  });

  test('the four routes have unique titles and descriptions', async ({ request }) => {
    const seen = { title: new Set<string>(), description: new Set<string>() };
    for (const path of ['/', ...ROUTE_PATHS]) {
      const html = await (await request.get(path)).text();
      seen.title.add(/<title>([^<]+)<\/title>/.exec(html)?.[1] ?? '');
      seen.description.add(/<meta\s+name="description"\s+content="([^"]+)"/.exec(html)?.[1] ?? '');
    }
    expect(seen.title.size).toBe(4);
    expect(seen.description.size).toBe(4);
  });
});

test.describe('content routes, loaded directly', () => {
  for (const r of CONTENT_ROUTES) {
    test(`${r.path}: its metadata, the app booted on the route, one h1, the navbar`, async ({ page }) => {
      await page.goto(r.path);
      const url = `https://jsonparity.com${r.path}`;
      await expect(page).toHaveTitle(r.title);
      await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', url);
      await expect(page.locator('meta[http-equiv="Content-Security-Policy"]')).toHaveAttribute('content', META_CSP);
      expect((await meta(page, 'name', 'description'))?.length).toBeGreaterThan(80);
      expect(await meta(page, 'property', 'og:title')).toBe(r.title);
      expect(await meta(page, 'property', 'og:url')).toBe(url);
      expect(await meta(page, 'property', 'og:type')).toBe('article');
      expect(await meta(page, 'property', 'og:image')).toBe('https://jsonparity.com/og.png');
      expect(await meta(page, 'name', 'twitter:title')).toBe(r.title);
      // The app took over: its header (with the badge and the menu), the
      // route view, and the tool mounted but hidden.
      await expect(page.getByRole('link', { name: 'Runs locally — nothing is uploaded' })).toBeVisible();
      await expect(page.locator('main#tool')).toBeHidden();
      await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
      await expect(page.getByRole('heading', { level: 1, name: r.h1 })).toBeVisible();
      await expectNavCurrent(page, r.path);
      await expect(wordmark(page)).toHaveAttribute('href', '/');
      await expect(page.getByRole('navigation', { name: 'Footer' }).getByRole('link')).toHaveCount(FOOTER.length);
    });
  }

  test('/how-it-works: a table of contents, themed sections and side-by-side examples', async ({ page }) => {
    await page.goto('/how-it-works');
    const toc = page.getByRole('navigation', { name: 'On this page' });
    await expect(toc.getByRole('link')).toHaveText([
      'Matching values',
      'Arrays',
      'Numbers and tolerance',
      'Ignored paths',
      'Output and export',
      'Limits',
    ]);
    for (const h2 of ['Matching values', 'Arrays', 'Numbers and tolerance', 'Ignored paths', 'Output and export', 'Limits']) {
      await expect(page.getByRole('heading', { level: 2, name: h2 })).toBeVisible();
    }
    await expect(page.locator('.example').first().locator('figcaption')).toHaveText(['Original', 'Modified']);
    expect(await page.locator('.callout').count()).toBeGreaterThanOrEqual(3);
    await toc.getByRole('link', { name: 'Numbers and tolerance' }).click();
    await expect(page).toHaveURL(/\/how-it-works#tolerance$/);
    await expect(page.getByRole('heading', { level: 2, name: 'Numbers and tolerance' })).toBeInViewport();
    await expect(page.locator('main#route-view')).toContainText('[warehouse="AMS",sku="KB-101"]');
  });

  test('/faq: 8–16 disclosure questions, and the FAQPage JSON-LD matches them', async ({ page }) => {
    await page.goto('/faq');
    const summaries = page.locator('main#route-view details > summary');
    const questions = await summaries.allTextContents();
    expect(questions.length).toBeGreaterThanOrEqual(8);
    expect(questions.length).toBeLessThanOrEqual(16);
    expect(questions).toContain('Does it work offline?');
    const answers = await page
      .locator('main#route-view details > p')
      .evaluateAll((ps) => ps.map((p) => p.textContent.replace(/\s+/g, ' ').trim()));
    await expect(page.locator('script[type="application/ld+json"]')).toHaveCount(2);
    const faqBlocks = await ldBlocks(page, 'FAQPage');
    expect(faqBlocks).toHaveLength(1);
    const data = JSON.parse(faqBlocks[0] ?? '') as {
      '@type': string;
      mainEntity: { '@type': string; name: string; acceptedAnswer: { '@type': string; text: string } }[];
    };
    expect(data['@type']).toBe('FAQPage');
    expect(data.mainEntity.map((q) => q.name)).toEqual(questions);
    expect(data.mainEntity.map((q) => q.acceptedAnswer.text)).toEqual(answers);
    // Closed until opened.
    const first = page.locator('main#route-view details').first();
    await expect(first.locator('p')).toBeHidden();
    await summaries.first().click();
    await expect(first.locator('p')).toBeVisible();
  });

  for (const r of CONTENT_ROUTES) {
    test(`${r.path}: BreadcrumbList JSON-LD, robots meta and no localhost URL`, async ({ page }) => {
      await page.goto(r.path);
      const crumbs = await ldBlocks(page, 'BreadcrumbList');
      expect(crumbs).toHaveLength(1);
      const data = JSON.parse(crumbs[0] ?? '') as { itemListElement: { name: string; item: string }[] };
      expect(data.itemListElement.map((i) => i.item)).toEqual(['https://jsonparity.com/', `https://jsonparity.com${r.path}`]);
      expect(data.itemListElement[1]?.name).toBe(r.h1);
      expect(await meta(page, 'name', 'robots')).toMatch(/^index, follow/);
      expect(await page.content()).not.toContain('localhost');
    });
  }

  test.describe('with JavaScript disabled', () => {
    test.use({ javaScriptEnabled: false });

    test('the home page shows its heading, the intro, the no-JS note, the navbar and the footer', async ({ page }) => {
      await page.goto('/');
      await expect(page.getByRole('heading', { level: 1, name: 'JSON Parity' })).toBeVisible();
      await expect(page.locator('p.intro')).toBeVisible();
      await expect(page.locator('p.intro')).toContainText('Compare and diff JSON privately in your browser');
      // Playwright's text engine skips <noscript>; the class finds it.
      await expect(page.locator('p.noscript')).toBeVisible();
      await expect(page.locator('p.noscript')).toContainText('JSON Parity needs JavaScript to compare documents.');
      await expect(siteNav(page).getByRole('link')).toHaveText(['How it works']);
      await expect(wordmark(page)).toHaveAttribute('href', '/');
      await expect(page.getByRole('navigation', { name: 'Footer' }).getByRole('link')).toHaveCount(FOOTER.length);
    });

    for (const r of CONTENT_ROUTES) {
      test(`${r.path} renders its full content, navbar and footer`, async ({ page }) => {
        await page.goto(r.path);
        await expect(page).toHaveTitle(r.title);
        await expect(page.getByRole('heading', { level: 1, name: r.h1 })).toBeVisible();
        await expectNavCurrent(page, r.path);
        // All of it is in the page (FAQ answers sit in closed <details>).
        expect((await page.locator('main#route-view').textContent())?.length).toBeGreaterThan(800);
        await expect(page.getByRole('navigation', { name: 'Footer' }).getByRole('link')).toHaveCount(FOOTER.length);
      });
    }

    test('/privacy shows the privacy text', async ({ page }) => {
      await page.goto('/privacy');
      await expect(page.getByRole('heading', { level: 2, name: 'What is stored' })).toBeVisible();
      await expect(page.getByRole('heading', { level: 2, name: 'Check it yourself' })).toBeVisible();
      const main = page.locator('main');
      await expect(main).toContainText('Nothing leaves your browser.');
      await expect(main).toContainText('The page makes no requests after it has loaded.');
      await expect(main).toContainText(HOST_STATS);
    });
  });
});

test.describe('in-app navigation', () => {
  test('links move between routes in place, keeping inputs, options and results', async ({ page }) => {
    await open(page);
    // The header: the theme menu, then the navbar (How it works, Try it out,
    // Shortcuts, Source); the wordmark leads back to the tool; FAQ and Privacy
    // are in the footer.
    await expect(page.locator('header').getByRole('button', { name: 'Theme: System' })).toBeVisible();
    await expect(siteNav(page).getByRole('link')).toHaveText(['How it works', 'Source']);
    await expect(siteNav(page).getByRole('button')).toHaveText(['Try it out', 'Shortcuts']);
    await expect(wordmark(page)).toHaveAttribute('aria-current', 'page');
    await expect(wordmark(page)).toHaveAttribute('title', 'Back to compare');
    await loadSample(page, 'inventory');
    await setEditor(page, 'A', '{"kept": true, "n": 1}');
    await setEditor(page, 'B', '{"kept": true, "n": 2}');
    await expect(page.getByTestId('nav-count')).toHaveText('– of 1');
    // A full load would reset the page's own marker.
    await page.evaluate(() => {
      (window as unknown as { __jpSamePage: boolean }).__jpSamePage = true;
    });
    for (const r of CONTENT_ROUTES) {
      if (r.path === '/how-it-works') await siteNav(page).getByRole('link', { name: r.label }).click();
      else await footerLink(page, r.label).click();
      await expect(page).toHaveURL(new RegExp(`${r.path}$`));
      await expect(page).toHaveTitle(r.title);
      await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', `https://jsonparity.com${r.path}`);
      await expect(page.locator('meta[name="description"]')).toHaveAttribute('content', r.description);
      const h1 = page.getByRole('heading', { level: 1, name: r.h1 });
      await expect(h1).toBeFocused();
      await expect(page.locator('main#tool')).toBeHidden();
      expect(await page.evaluate(() => window.scrollY)).toBe(0);
    }
    await expect(wordmark(page)).not.toHaveAttribute('aria-current', /.*/);
    await wordmark(page).click();
    await expect(page).toHaveURL(/\/$/);
    await expect(page).toHaveTitle(TITLE);
    await expect(page.getByRole('heading', { level: 1, name: 'JSON Parity' })).toBeFocused();
    expect(await editorText(page, 'A')).toBe('{"kept": true, "n": 1}');
    expect(await editorText(page, 'B')).toBe('{"kept": true, "n": 2}');
    await expect(page.getByTestId('nav-count')).toHaveText('– of 1');
    await expect(page.getByLabel('Tolerance mode')).toHaveValue('rel');
    await expect(page.getByTestId('pane-right')).toContainText('"n": 2');
    expect(await page.evaluate(() => (window as unknown as { __jpSamePage?: boolean }).__jpSamePage)).toBe(true);
  });

  test('back and forward move between routes without reloading', async ({ page }) => {
    await open(page);
    await setEditor(page, 'A', '{"kept": 1}');
    await footerLink(page, 'FAQ').click();
    await expect(page.getByRole('heading', { level: 1, name: 'Frequently asked questions' })).toBeVisible();
    await footerLink(page, 'Privacy').click();
    await expect(page).toHaveURL(/\/privacy$/);
    await page.goBack();
    await expect(page).toHaveURL(/\/faq$/);
    await expect(page).toHaveTitle('JSON Compare FAQ: Privacy, Large Files, Arrays by ID | JSON Parity');
    await expect(page.getByRole('heading', { level: 1, name: 'Frequently asked questions' })).toBeFocused();
    await page.goBack();
    await expect(page).toHaveURL(/\/$/);
    await expect(page).toHaveTitle(TITLE);
    expect(await editorText(page, 'A')).toBe('{"kept": 1}');
    await page.goForward();
    await expect(page).toHaveURL(/\/faq$/);
    await expect(page.locator('main#tool')).toBeHidden();
    await page.goForward();
    await expect(page.getByRole('heading', { level: 1, name: 'Privacy' })).toBeVisible();
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute('href', 'https://jsonparity.com/privacy');
  });

  test('a link to a route with a fragment scrolls to it; picking a sample on a route shows the tool', async ({
    page,
  }) => {
    await page.goto('/faq');
    await page.getByText('How are arrays compared?').click();
    await page.getByRole('link', { name: 'how arrays are matched' }).click();
    await expect(page).toHaveURL(/\/how-it-works#arrays$/);
    await expect(page.getByRole('heading', { level: 2, name: 'Arrays' })).toBeInViewport();
    await loadSample(page, 'telemetry');
    await expect(page).toHaveURL(/\/$/);
    await expect(page.locator('main#tool')).toBeVisible();
  });

  test('the footer links to the routes and the repository, without Releases', async ({ page }) => {
    await open(page);
    const footer = page.getByRole('navigation', { name: 'Footer' });
    const links = await footer
      .getByRole('link')
      .evaluateAll((as) => as.map((a) => [a.textContent, a.getAttribute('href'), a.getAttribute('target')]));
    expect(links).toEqual(FOOTER.map(([name, href]) => [name, href, null]));
    const donate = page.locator('.site-footer .donate-button');
    await expect(donate).toHaveText('Donate');
    await expect(donate).toHaveAttribute('href', DONATE_HREF);
    await expect(footer.getByRole('link', { name: 'Donate' })).toHaveCount(0);
    const donateY = (await donate.boundingBox())?.y ?? Infinity;
    const taglineY = (await page.locator('.site-footer > p:not(.donate)').boundingBox())?.y ?? -Infinity;
    expect(donateY).toBeLessThan(taglineY);
    expect(await page.locator('.site-footer').evaluate((el) => getComputedStyle(el).textAlign)).toBe('center');
    await setEditor(page, 'A', '{"kept": true}');
    await footer.getByRole('link', { name: 'How it works' }).click();
    await expect(page).toHaveURL(/\/how-it-works$/);
    await expect(page.getByRole('heading', { level: 1, name: 'How JSON Parity compares' })).toBeFocused();
    await page.getByRole('link', { name: 'JSON Parity', exact: true }).click();
    expect(await editorText(page, 'A')).toBe('{"kept": true}');
  });

  test('the home page has only #app and the footer below it, out of view', async ({ page }) => {
    await open(page);
    await expect(page.getByRole('heading', { level: 1 })).toHaveCount(1);
    await expect(page.locator('.intro')).toHaveCount(0);
    const siblings = await page
      .locator('body > :not(script)')
      .evaluateAll((els) => els.map((e) => `${e.tagName.toLowerCase()}${e.id ? `#${e.id}` : ''}`));
    expect(siblings).toEqual(['div#app', 'footer']);
    const box = await page.locator('.site-footer').boundingBox();
    expect(box?.y).toBeGreaterThanOrEqual(page.viewportSize()?.height ?? 0);
  });
});

test.describe('header links', () => {
  test('the privacy badge goes to /privacy in place, keeping the inputs', async ({ page }) => {
    await open(page);
    await setEditor(page, 'A', '{"kept": true}');
    const badge = page.getByRole('link', { name: 'Runs locally — nothing is uploaded' });
    await expect(badge).toHaveAttribute('href', '/privacy');
    await expect(badge).not.toHaveAttribute('target', /.*/);
    await badge.click();
    await expect(page).toHaveURL(/\/privacy$/);
    const main = page.locator('main#route-view');
    await expect(page.getByRole('heading', { level: 1, name: 'Privacy' })).toBeFocused();
    await expect(main).toContainText('Nothing leaves your browser.');
    await expect(main).toContainText('The page makes no requests after it has loaded.');
    await expect(main).toContainText("connect-src 'none'");
    await expect(main).toContainText(HOST_STATS);
    await expect(main).toContainText(
      'No document data is stored: no localStorage, IndexedDB or service-worker cache of your inputs.',
    );
    await expect(main).toContainText('Only your diff options and UI preferences are stored');
    await expect(main).toContainText('Network tab shows no requests after the page has loaded');
    await page.goBack();
    await expect(page.getByTestId('toasts')).toBeEmpty();
    expect(await editorText(page, 'A')).toBe('{"kept": true}');
    await expect(status(page, 'B')).toHaveText(/^Empty/);
  });

  test('Shortcuts opens the keyboard shortcuts; Source points to the repository', async ({ page }) => {
    await open(page);
    const shortcuts = page.getByRole('button', { name: 'Keyboard shortcuts (?)' });
    await expect(shortcuts).toHaveText('Shortcuts');
    await expect(shortcuts).toHaveAttribute('aria-keyshortcuts', '?');
    await shortcuts.click();
    const help = page.getByTestId('help');
    await expect(help).toBeVisible();
    await expect(help.getByRole('row')).toHaveCount(5);
    await help.getByRole('button', { name: 'Close' }).click();
    await expect(help).toBeHidden();
    const source = siteNav(page).getByRole('link', { name: 'Source' });
    await expect(source).toHaveAttribute('href', REPO);
    await expect(source).toHaveAttribute('rel', /noopener/);
  });
});

test('no request leaves the site and no cookie is set during a whole session', async ({
  page,
  context,
  baseURL,
}) => {
  const origin = new URL(baseURL ?? 'http://localhost').origin;
  const foreign: string[] = [];
  context.on('request', (r) => {
    const url = r.url();
    if (!/^(data|blob):/.test(url) && new URL(url).origin !== origin) foreign.push(url);
  });
  await open(page);
  await loadSample(page);
  await page.getByRole('button', { name: 'Expand all' }).click();
  await page.keyboard.press('n');
  await page.getByRole('button', { name: /^Export/ }).click();
  const download = page.waitForEvent('download');
  await page.getByRole('menuitem', { name: 'Download JSON Patch' }).click();
  await download;
  await loadSample(page, 'inventory');
  await loadSample(page, 'telemetry');
  await page.getByTestId('file-B').setInputFiles({
    name: 'b.json',
    mimeType: 'application/json',
    buffer: Buffer.from('{"store": 2}'),
  });
  await expect(status(page, 'B')).toHaveText(/^Valid/);
  await page.getByRole('button', { name: 'Keyboard shortcuts (?)' }).click();
  await expect(page.getByTestId('help')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByTestId('help')).toBeHidden();
  await page.getByRole('link', { name: 'Runs locally — nothing is uploaded' }).click();
  for (const r of CONTENT_ROUTES) {
    await footerLink(page, r.label).click();
    await expect(page.getByRole('heading', { level: 1, name: r.h1 })).toBeVisible();
  }
  for (const path of ROUTE_PATHS) {
    await page.goto(path);
    await expect(page.locator('main#route-view h1')).toBeVisible();
  }
  await page.getByRole('main').getByRole('link', { name: 'Open JSON Parity' }).click();
  await page.reload();
  await expect(page.getByRole('heading', { name: 'JSON Parity', exact: true })).toBeVisible();
  expect(foreign).toEqual([]);
  expect(await context.cookies()).toEqual([]);
  expect(await page.evaluate(() => document.cookie)).toBe('');
});
