// The jump-to-results arrow (issue #9).

import { expect, loadSample, open, setEditor, test } from './fixtures';

const arrow = (page: import('@playwright/test').Page) => page.getByTestId('jump-to-results');
const results = (page: import('@playwright/test').Page) => page.getByTestId('results');
const scrollY = (page: import('@playwright/test').Page) => page.evaluate(() => window.scrollY);

test.describe('jump to results', () => {
  test('390px: a sample load shows the arrow and does not scroll', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await expect(arrow(page)).toBeVisible();
    await expect(arrow(page)).toHaveAccessibleName('Jump to results');
    await expect(page.getByTestId('jump-status')).toHaveText('Results updated below.');
    expect(await scrollY(page)).toBe(0);
  });

  test('390px: clicking scrolls to the results, focuses them and hides the arrow', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await arrow(page).click();
    await expect(results(page)).toBeFocused();
    await expect(arrow(page)).toHaveCount(0);
    await expect(async () => {
      const top = await results(page).evaluate((el) => el.getBoundingClientRect().top);
      expect(top).toBeGreaterThanOrEqual(-1);
      expect(top).toBeLessThan(844);
    }).toPass({ timeout: 5_000 });
  });

  test('390px: scrolling to the results by hand hides it', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await expect(arrow(page)).toBeVisible();
    await results(page).evaluate((el) => { el.scrollIntoView(); });
    await expect(arrow(page)).toHaveCount(0);
  });

  test('hidden when the results are already in view', async ({ page }) => {
    await page.setViewportSize({ width: 1600, height: 1400 });
    await open(page);
    await loadSample(page);
    await expect(results(page)).toBeInViewport();
    await expect(arrow(page)).toHaveCount(0);
  });

  test('does not reappear on an unrelated re-render', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await arrow(page).click();
    await expect(arrow(page)).toHaveCount(0);
    await page.evaluate(() => { window.scrollTo(0, 0); });
    await page.getByRole('button', { name: 'Expand all' }).click();
    await page.getByRole('button', { name: 'Collapse unchanged' }).click();
    await page.evaluate(() => { window.scrollTo(0, 0); });
    await expect(arrow(page)).toHaveCount(0);
  });

  test('a manual compare out of view offers it again', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await arrow(page).click();
    await expect(arrow(page)).toHaveCount(0);
    await page.evaluate(() => { window.scrollTo(0, 0); });
    await setEditor(page, 'B', '{"a": 1}');
    await setEditor(page, 'A', '{"a": 2}');
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(arrow(page)).toBeVisible();
  });
});

test.describe('jump to results: tied to valid inputs', () => {
  test('390px: clearing an input removes the arrow', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    await expect(arrow(page)).toBeVisible();
    await setEditor(page, 'A', '');
    await expect(arrow(page)).toHaveCount(0);
  });

  test('390px: no arrow while only one input is filled', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await setEditor(page, 'A', '{"a":1}');
    await expect(arrow(page)).toHaveCount(0);
  });
});
