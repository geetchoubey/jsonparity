// Unified and split diff views (issue #8).

import { expect, loadSample, open, pasteText, test } from './fixtures';
import type { Page } from '@playwright/test';

const KEY = 'jsonparity:diff-view:v1';
const stored = (page: Page) => page.evaluate((k) => localStorage.getItem(k), KEY);
const unified = (page: Page) => page.getByTestId('pane-unified');
const view = (page: Page, mode: 'unified' | 'split') => page.getByTestId(`view-${mode}`);

test.describe('unified and split views', () => {
  test('wide screens default to split and keep the two panes', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await expect(page.getByTestId('pane-left')).toBeVisible();
    await expect(page.getByTestId('pane-right')).toBeVisible();
    await expect(unified(page)).toHaveCount(0);
    await expect(view(page, 'split')).toHaveAttribute('aria-pressed', 'true');
    expect(await stored(page)).toBeNull();
  });

  test('a 390px viewport defaults to unified', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await expect(unified(page)).toBeVisible();
    await expect(page.getByTestId('pane-left')).toHaveCount(0);
    await expect(view(page, 'unified')).toHaveAttribute('aria-pressed', 'true');
    expect(await stored(page)).toBeNull();
  });

  test('unified stacks the old line then the new one; unchanged lines show once', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await page.getByRole('button', { name: 'Expand all' }).click();
    await expect(unified(page)).toContainText('"name": "Ann"');
    const old = unified(page).locator('.row', { hasText: '"role": "admin"' });
    const next = unified(page).locator('.row', { hasText: '"role": "owner"' });
    await expect(old.locator('.sym')).toHaveText('−');
    await expect(next.locator('.sym')).toHaveText('+');
    // Retried: the window of rows may still be settling after "Expand all".
    await expect(async () => {
      const [a, b] = await Promise.all([old.boundingBox(), next.boundingBox()]);
      expect((b?.y ?? 0) - (a?.y ?? 0)).toBeCloseTo(20, 0);
    }).toPass({ timeout: 5_000 });
    // Unchanged lines show once, not once per side.
    await expect(unified(page).locator('.row', { hasText: '"name": "Ann"' })).toHaveCount(1);
  });

  test('the toggle switches modes and is stored under a versioned key', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await view(page, 'unified').click();
    await expect(unified(page)).toBeVisible();
    await expect(page.getByTestId('pane-left')).toHaveCount(0);
    expect(await stored(page)).toBe('unified');
    await page.reload();
    await loadSample(page);
    await expect(unified(page)).toBeVisible();
    await view(page, 'split').click();
    await expect(page.getByTestId('pane-left')).toBeVisible();
    expect(await stored(page)).toBe('split');
  });

  test('resizing follows the width until a choice is made, then never overrides it', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await expect(page.getByTestId('pane-left')).toBeVisible();
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(unified(page)).toBeVisible();
    // An explicit choice of split survives narrowing and widening.
    await view(page, 'split').click();
    await expect(page.getByTestId('pane-left')).toBeVisible();
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.getByTestId('pane-left')).toBeVisible();
    await expect(unified(page)).toHaveCount(0);
    // And likewise unified on a wide screen.
    await view(page, 'unified').click();
    await page.setViewportSize({ width: 1280, height: 800 });
    await expect(unified(page)).toBeVisible();
    await page.setViewportSize({ width: 390, height: 844 });
    await page.setViewportSize({ width: 1280, height: 800 });
    await expect(unified(page)).toBeVisible();
  });

  test('jumping, highlight, folds and badges work in unified', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await view(page, 'unified').click();
    await page.getByTestId('changes-list').getByRole('button', { name: /users\[id=1\]\.role/ }).click();
    await expect(unified(page).locator('.row.highlight').first()).toContainText('"role"');
    await expect(unified(page).locator('.row.current').first()).toBeVisible();
    await expect(page.getByTestId('nav-count')).toHaveText(/^\d of 5$/);
    const fold = unified(page).getByRole('button', { name: /Expand .*9 unchanged lines/ });
    await unified(page).evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await fold.click();
    await expect(unified(page)).toContainText('"theme": "dark",');
    await unified(page).getByRole('button', { name: 'Collapse' }).last().click();
    await expect(unified(page)).not.toContainText('"theme"');
    await unified(page).evaluate((el) => {
      el.scrollTop = 0;
    });
    await expect(unified(page).locator('.k-shadowed')).toContainText('W002');
    await expect(unified(page)).toContainText('moved from [2]');
    await expect(unified(page)).toContainText('moved to [0]');
  });

  test('switching keeps the scroll position', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await page.getByRole('button', { name: 'Expand all' }).click();
    const left = page.getByTestId('pane-left');
    await expect(async () => {
      await left.evaluate((el) => {
        el.scrollTop = el.scrollHeight;
      });
      await expect(left).toContainText('"search": true,', { timeout: 1_000 });
    }).toPass();
    await view(page, 'unified').click();
    await expect(unified(page)).toContainText('"search": true,');
    await view(page, 'split').click();
    await expect(page.getByTestId('pane-left')).toContainText('"search": true,');
  });

  // Changes spread over a long document, so most are out of the first screen.
  const long = (side: 'A' | 'B') =>
    JSON.stringify({
      items: Array.from({ length: 300 }, (_, k) => ({
        id: k,
        v: side === 'B' && [20, 150, 280].includes(k) ? 'changed' : 'same',
      })),
    }, null, 2);

  /** The current row lies inside the visible part of the unified pane. */
  async function expectCurrentInView(page: Page): Promise<void> {
    await expect(async () => {
      const pane = await unified(page).boundingBox();
      const rows = unified(page).locator('.row.current');
      expect(await rows.count()).toBeGreaterThan(0);
      const box = await rows.first().boundingBox();
      expect(box && pane && box.y >= pane.y - 1 && box.y + box.height <= pane.y + pane.height + 1).toBe(true);
    }).toPass({ timeout: 5_000 });
  }

  for (const size of [{ width: 1280, height: 800 }, { width: 390, height: 844 }]) {
    test(`unified scrolls to the focused change: next/prev and the list (${size.width}px)`, async ({ page }) => {
      await page.setViewportSize(size);
      await open(page);
      await pasteText(page, 'A', { text: long('A') });
      await pasteText(page, 'B', { text: long('B') });
      await expect(page.getByTestId('nav-count')).toHaveText('– of 3');
      await view(page, 'unified').click().catch(() => undefined);
      await expect(unified(page)).toBeVisible();
      const next = page.getByRole('button', { name: /Next change/ });
      const prev = page.getByRole('button', { name: /Previous change/ });
      for (const n of [1, 2, 3]) {
        await next.click();
        await expect(page.getByTestId('nav-count')).toHaveText(`${n} of 3`);
        await expectCurrentInView(page);
      }
      await prev.click();
      await expect(page.getByTestId('nav-count')).toHaveText('2 of 3');
      await expectCurrentInView(page);
      // Picking from the list (the first one, then the last).
      const list = page.getByTestId('changes-list').getByRole('button');
      await list.first().click();
      await expect(page.getByTestId('nav-count')).toHaveText('1 of 3');
      await expectCurrentInView(page);
      await list.last().click();
      await expect(page.getByTestId('nav-count')).toHaveText('3 of 3');
      await expectCurrentInView(page);
    });
  }
});
