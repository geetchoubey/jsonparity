// The diagnostic report (SPEC §15.8): opened from the Shortcuts dialog, it
// shows the exact text Copy copies; a sentinel in the inputs, a picked
// file's name, a key-rule path and an ignore pattern never reaches it, and
// opening and copying make no request.

import type { Page } from '@playwright/test';
import { expect, open, setEditor, status, test } from './fixtures';

async function openReport(page: Page): Promise<string> {
  await page.getByRole('button', { name: 'Keyboard shortcuts (?)' }).click();
  await page.getByTestId('help').getByRole('button', { name: 'Copy diagnostic report…' }).click();
  const pre = page.getByTestId('report-text');
  await expect(pre).toHaveAttribute('aria-busy', 'false');
  return (await pre.textContent()) ?? '';
}

test('the report shows build, features and figures, and Copy copies exactly that text', async ({
  page,
  context,
  browserName,
}) => {
  if (browserName === 'chromium') await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const sentinel = `jp-sentinel-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  await open(page);
  await page.waitForLoadState('load');

  await page.getByTestId('file-A').setInputFiles({
    name: `${sentinel}.json`,
    mimeType: 'application/json',
    buffer: Buffer.from(`{"${sentinel}":[{"id":1,"v":"${sentinel}"},{"id":2,"v":2}],"n":1}`),
  });
  await setEditor(page, 'B', `{"${sentinel}":[{"id":2,"v":2},{"id":1,"v":"${sentinel}!"}],"n":2}`);
  await page.getByRole('button', { name: 'Add rule' }).click();
  await page.getByLabel('Rule 1 array path').fill(`$.${sentinel}`);
  await page.getByLabel('Rule 1 key fields (comma-separated)').fill('id');
  await page.getByRole('button', { name: 'Add path' }).click();
  await page.getByLabel('Ignore pattern 1', { exact: true }).fill(`$..${sentinel}-x`);
  for (const doc of ['A', 'B'] as const) await expect(status(page, doc)).toHaveText(/^Valid/);
  await expect(page.getByTestId('nav-count')).toHaveText(/of 3$/);

  const requests: string[] = [];
  page.on('request', (r) => {
    if (!/^(data|blob):/.test(r.url())) requests.push(r.url());
  });
  const text = await openReport(page);
  expect(text).toMatch(/^JSON Parity diagnostic report \(built locally; contains no document content\)\n/);
  expect(text).toMatch(/^Build: \d+\.\d+\.\d+\+[0-9a-f]{12} · Offline cache: none · Theme: system \((light|dark)\)$/m);
  expect(text).toMatch(/^Features: wasm-simd ✓ · bulk-memory ✓ · module-workers ✓ · blob-stream ✓ · text-decoder ✓/m);
  expect(text).toMatch(/^Document A: file · valid · [\d,]+ B · \d+ nodes · parse \d+ ms · rehash \d+ ms · codes: —$/m);
  expect(text).toMatch(/^Document B: editor · valid · [\d,]+ B · \d+ nodes · parse \d+ ms/m);
  expect(text).toMatch(/^Options: 1 key rule \(field\) · tolerance off · 1 ignore pattern · sort keys off$/m);
  expect(text).toMatch(/^Diff: done \d+ ms · [\d,]+ units · .* · \+0 −0 ~2 ⇄0 ↕1 · /m);
  expect(text).toMatch(/^Export: patch 0× · WASM memory: \d+ MiB$/m);
  expect(text).not.toContain(sentinel);

  await page.getByTestId('report').getByRole('button', { name: 'Copy', exact: true }).click();
  await expect(page.getByTestId('toasts')).toContainText('Diagnostic report copied.');
  if (browserName === 'chromium') {
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toBe(text);
    expect(copied).not.toContain(sentinel);
  }
  await page.getByTestId('report').locator('.dialog-actions').getByRole('button', { name: 'Close' }).click();
  await expect(page.getByTestId('report')).not.toBeVisible();
  expect(requests).toEqual([]);
});

test('the report works before any input', async ({ page }) => {
  await open(page);
  const text = await openReport(page);
  expect(text).toContain('Document A: empty · empty · codes: —\n');
  expect(text).toContain('Diff: none\n');
  expect(text).toContain('Codes seen: —\n');
});
