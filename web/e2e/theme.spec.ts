// Theme choice (SPEC §15.6, §21): System, Light or Dark from the header
// select, applied to the page, the editors, the diff rows, the logo and the
// theme-color metas; kept across reloads and applied before the app loads
// (the boot script); System follows the OS; 404.html follows System.

import type { Page } from '@playwright/test';
import { expect, loadSample, open, test } from './fixtures';

const THEME_KEY = 'jsonparity:theme:v1';

const PALETTE = {
  light: {
    body: 'rgb(255, 255, 255)',
    editor: 'rgb(255, 255, 255)',
    add: 'rgb(17, 99, 41)',
    logo: 'rgb(241, 245, 249)',
    meta: '#ffffff',
  },
  dark: {
    body: 'rgb(15, 18, 22)',
    editor: 'rgb(13, 17, 23)',
    add: 'rgb(126, 231, 135)',
    logo: 'rgb(17, 28, 46)',
    meta: '#0f1216',
  },
} as const;

type Choice = 'system' | 'light' | 'dark';

const themeButton = (page: Page) => page.getByRole('button', { name: /^Theme: / });
const LABELS: Record<Choice, string> = { system: 'System', light: 'Light', dark: 'Dark' };
async function expectChoice(page: Page, choice: Choice): Promise<void> {
  await expect(themeButton(page)).toHaveAccessibleName(`Theme: ${LABELS[choice]}`);
}

const bodyBackground = (page: Page) => page.locator('body').evaluate((el) => getComputedStyle(el).backgroundColor);

async function expectPalette(page: Page, name: 'light' | 'dark', withDiff: boolean): Promise<void> {
  const p = PALETTE[name];
  await expect.poll(() => bodyBackground(page)).toBe(p.body);
  await expect(page.locator('.cm-editor').first()).toHaveCSS('background-color', p.editor);
  await expect(page.locator('header .logo .background').first()).toHaveCSS('fill', p.logo);
  if (withDiff) await expect(page.locator('.line.k-add').first()).toHaveCSS('color', p.add);
}

async function expectState(page: Page, attr: string | null, metas: [string, string]): Promise<void> {
  if (attr === null) await expect(page.locator('html')).not.toHaveAttribute('data-theme');
  else await expect(page.locator('html')).toHaveAttribute('data-theme', attr);
  const tags = page.locator('meta[name="theme-color"]');
  await expect(tags.nth(0)).toHaveAttribute('content', metas[0]);
  await expect(tags.nth(1)).toHaveAttribute('content', metas[1]);
  await expect(tags.nth(0)).toHaveAttribute('media', '(prefers-color-scheme: light)');
  await expect(tags.nth(1)).toHaveAttribute('media', '(prefers-color-scheme: dark)');
}

async function choose(page: Page, choice: Choice): Promise<void> {
  await themeButton(page).click();
  await page.getByRole('menuitemradio', { name: LABELS[choice] }).click();
  await expectChoice(page, choice);
}

test('System, Light and Dark apply to the page, editors, diff rows, logo and theme-color metas', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await open(page);
  await loadSample(page);
  await expectChoice(page, 'system');
  await expectState(page, null, ['#ffffff', '#0f1216']);
  await expectPalette(page, 'light', true);

  await choose(page, 'dark');
  await expectState(page, 'dark', ['#0f1216', '#0f1216']);
  await expectPalette(page, 'dark', true);

  await choose(page, 'light');
  await expectState(page, 'light', ['#ffffff', '#ffffff']);
  await expectPalette(page, 'light', true);

  await choose(page, 'system');
  await expectState(page, null, ['#ffffff', '#0f1216']);
  const stored = await page.evaluate((k) => localStorage.getItem(k), THEME_KEY);
  expect(stored).toBeNull();
});

test('the choice survives a reload and is applied before the app loads', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  await open(page);
  await choose(page, 'dark');
  expect(await page.evaluate((k) => localStorage.getItem(k), THEME_KEY)).toBe('dark');

  // Without the app bundle, only the boot script can have set the theme.
  await page.route(/\/assets\/(?!theme-)[^/]+\.js$/, (r) => r.abort());
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  expect(await bodyBackground(page)).toBe(PALETTE.dark.body);
  await expect(page.locator('meta[name="theme-color"]').nth(0)).toHaveAttribute('content', '#0f1216');
  expect(await page.locator('head script[src^="/assets/theme-"]').count()).toBe(1);

  await page.unrouteAll();
  await open(page);
  await expectChoice(page, 'dark');
  await expectPalette(page, 'dark', false);
});

test('System follows the emulated OS scheme; a chosen theme does not', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'dark' });
  await open(page);
  await expectPalette(page, 'dark', false);
  await page.emulateMedia({ colorScheme: 'light' });
  await expectPalette(page, 'light', false);

  await choose(page, 'light');
  await page.emulateMedia({ colorScheme: 'dark' });
  await expectPalette(page, 'light', false);
  await choose(page, 'dark');
  await page.emulateMedia({ colorScheme: 'light' });
  await expectPalette(page, 'dark', false);
});

test('only the theme, options and panel state are stored, and choosing makes no requests', async ({ page }) => {
  await open(page);
  await page.waitForLoadState('load');
  const requests: string[] = [];
  page.on('request', (r) => {
    if (!/^(data|blob):/.test(r.url())) requests.push(r.url());
  });
  await choose(page, 'dark');
  await choose(page, 'light');
  const keys = await page.evaluate(() => Object.keys(localStorage));
  for (const k of keys) expect([THEME_KEY, 'jsonparity:options:v1', 'jsonparity:options-open:v1']).toContain(k);
  expect(keys).toContain(THEME_KEY);
  expect(requests).toEqual([]);
});

test('404.html has no script and follows System, whatever was chosen', async ({ page }) => {
  await open(page);
  await choose(page, 'light');
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto('/no-such-page');
  await expect(page.locator('script')).toHaveCount(0);
  await expect(page.locator('html')).not.toHaveAttribute('data-theme');
  await expect.poll(() => bodyBackground(page)).toBe(PALETTE.dark.body);
  await page.emulateMedia({ colorScheme: 'light' });
  await expect.poll(() => bodyBackground(page)).toBe(PALETTE.light.body);
});
