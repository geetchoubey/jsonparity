// Ignore paths (SPEC §8.5, §11.1, §14.6, §15.1).

import { editorText, expect, open, setEditor, test } from './fixtures';
import { OPTIONS_KEY } from '../src/state/options';
import type { Page } from '@playwright/test';

async function addIgnore(page: Page, pattern: string): Promise<void> {
  const n = await page.getByTestId('opt-ignore').getByRole('listitem').count();
  await page.getByRole('button', { name: 'Add path' }).click();
  await page.getByLabel(`Ignore pattern ${n + 1}`, { exact: true }).fill(pattern);
}

test('documents differing only in ignored members are identical except ignored paths', async ({ page }) => {
  await open(page);
  await setEditor(page, 'A', '{"id": 1, "meta": {"updatedAt": "2024-01-01"}, "updatedAt": 1}');
  await setEditor(page, 'B', '{"id": 1, "meta": {"updatedAt": "2024-02-02"}, "updatedAt": 2}');
  await expect(page.getByTestId('chip-change')).toContainText('2');
  await addIgnore(page, '$..updatedAt');
  await expect(page.getByTestId('banner-identical')).toHaveText('Identical except ignored paths');
});

test('invalid and index-ending patterns show O001 and are not applied', async ({ page }) => {
  await open(page);
  await setEditor(page, 'A', '{"a": [1], "b": 1}');
  await setEditor(page, 'B', '{"a": [2], "b": 2}');
  await expect(page.getByTestId('chip-change')).toContainText('2');
  await addIgnore(page, '$.b[');
  await expect(page.getByTestId('ignore-0').getByRole('alert')).toContainText(
    "O001 Ignore path: Invalid path pattern at character 5: expected '*', a string or an index",
  );
  await addIgnore(page, '$.a[0]');
  await expect(page.getByTestId('ignore-1').getByRole('alert')).toContainText(
    'Invalid path pattern at character 7: an ignore pattern must end with a key step',
  );
  await expect(page.getByLabel('Ignore pattern 2', { exact: true })).toHaveAttribute('aria-invalid', 'true');
  await expect(page.getByTestId('chip-change')).toContainText('2');
  await expect(page.getByTestId('ignored-note')).toHaveCount(0);
});

test('an expanded fold shows ignored members greyed out with ⊘', async ({ page }) => {
  await open(page);
  await addIgnore(page, '$..ts');
  await setEditor(page, 'A', '{"config": {"a": 1, "b": {"ts": 1, "x": 2}}, "other": 1}');
  await setEditor(page, 'B', '{"config": {"a": 1, "b": {"ts": 5, "x": 2}}, "other": 2}');
  await expect(page.getByTestId('chip-change')).toContainText('1');
  await expect(page.getByTestId('ignored-note')).toHaveText('⊘ 2 members ignored');
  const left = page.getByTestId('pane-left');
  await expect(left.locator('.k-ignored')).toHaveCount(0);
  await page.getByRole('button', { name: 'Expand all' }).click();
  const ignored = left.locator('.k-ignored');
  await expect(ignored).toContainText('"ts": 1,');
  await expect(ignored.locator('.sym')).toHaveText('⊘');
  await expect(ignored.locator('.sym')).toHaveAttribute('title', 'Ignored by a rule');
  await expect(page.getByTestId('pane-right').locator('.k-ignored')).toContainText('"ts": 5,');
});

test('an ignored key field still pairs items: a move and no id change', async ({ page }) => {
  await open(page);
  await page.getByRole('button', { name: 'Add rule' }).click();
  await page.getByLabel('Rule 1 array path').fill('$.items');
  await page.getByLabel('Rule 1 key fields (comma-separated)').fill('id');
  await addIgnore(page, '$.items[*].id');
  await setEditor(page, 'A', '{"items": [{"id": 1, "v": "a"}, {"id": 2, "v": "b"}]}');
  await setEditor(page, 'B', '{"items": [{"id": 2, "v": "b"}, {"id": 1, "v": "c"}]}');
  await expect(page.getByTestId('chip-move')).toContainText('1');
  await expect(page.getByTestId('chip-change')).toContainText('1');
  const list = page.getByTestId('changes-list');
  await expect(list).toContainText('items[id=1].v');
  await expect(list).not.toContainText('.id');
});

test('ignore patterns survive a reload and are stored only with the options', async ({ page }) => {
  const sentinel = `jpSentinel${Date.now().toString(36)}`;
  await open(page);
  await addIgnore(page, `$..${sentinel}`);
  await setEditor(page, 'A', `{"${sentinel}": 1, "x": 1}`);
  await setEditor(page, 'B', `{"${sentinel}": 2, "x": 1}`);
  await expect(page.getByTestId('banner-identical')).toHaveText('Identical except ignored paths');
  const stored = await page.evaluate(() => {
    const out: Record<string, string> = {};
    for (let i = 0; i < localStorage.length; i++) {
      const k = localStorage.key(i) ?? '';
      out[k] = localStorage.getItem(k) ?? '';
    }
    for (let i = 0; i < sessionStorage.length; i++) {
      const k = sessionStorage.key(i) ?? '';
      out[`session:${k}`] = sessionStorage.getItem(k) ?? '';
    }
    return out;
  });
  for (const [key, value] of Object.entries(stored)) {
    if (key === OPTIONS_KEY) expect(value).toContain(sentinel);
    else expect(value, key).not.toContain(sentinel);
  }
  await page.reload();
  await expect(page.getByLabel('Ignore pattern 1', { exact: true })).toHaveValue(`$..${sentinel}`);
  expect(await editorText(page, 'A')).toBe('');
});
