// End-to-end scenarios (SPEC §21, "End to end").

import { readFile } from 'node:fs/promises';
import type { Page } from '@playwright/test';
import type { OpKind } from '../src/worker/protocol';
import {
  dropFiles,
  editor,
  editorText,
  expect,
  loadSample,
  open,
  pasteText,
  SAMPLES,
  setEditor,
  status,
  test,
  tryItOut,
} from './fixtures';

test.describe('inputs', () => {
  test('typing runs the live diff', async ({ page }) => {
    await open(page);
    await expect(page.getByTestId('results-empty')).toBeVisible();
    await setEditor(page, 'A', '{"name": "Ann", "age": 30}');
    await setEditor(page, 'B', '{"age": 31, "name": "Ann"}');
    await expect(status(page, 'A')).toHaveText(/^Valid · 3 nodes · 26 B$/);
    await expect(page.getByTestId('nav-count')).toHaveText('– of 1');
    await expect(page.getByTestId('chip-change')).toContainText('1');
    // Live diff: no Compare button for small inputs.
    await expect(page.getByRole('button', { name: 'Compare', exact: true })).toHaveCount(0);
    // Typing again re-runs it.
    await editor(page, 'B').click();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('Backspace');
    await page.keyboard.type(', "city": "Oslo"}');
    await expect(page.getByTestId('nav-count')).toHaveText('– of 2');
    await expect(page.getByTestId('chip-add')).toContainText('1');
  });

  test('an invalid document shows its diagnostic and marks the editor', async ({ page }) => {
    await open(page);
    await setEditor(page, 'A', '{"a": x}');
    await setEditor(page, 'B', '{}');
    await expect(status(page, 'A')).toHaveText("Error E002 at 1:7 — Unexpected character 'x'");
    await expect(page.getByTestId('results-invalid')).toContainText('E002');
    await expect(page.getByTestId('editor-A').locator('.cm-jp-error')).toHaveText('x');
  });

  test('pasting more than 5 MiB becomes a pasted-data card', async ({ page }) => {
    await open(page);
    await pasteText(page, 'A', { head: '[', body: '"abcdefghij",', count: 500_000, tail: '0]' });
    const card = page.getByRole('group', { name: 'Original pasted data' });
    await expect(card).toContainText('Pasted data');
    await expect(card).toContainText('6.5 MB');
    await expect(status(page, 'A')).toHaveText(/^Valid · 500,002 nodes · 6\.5 MB$/);
    expect(await editorText(page, 'A')).toBe('');
    // View opens the one-pane formatted view.
    await card.getByRole('button', { name: 'View' }).click();
    await expect(page.getByTestId('pane-view')).toContainText('"abcdefghij"');
    // The modal opens after render: wait for it before pressing Escape.
    await expect(page.getByTestId('pane-dialog')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('pane-dialog')).toBeHidden();
    await card.getByRole('button', { name: 'Remove' }).click();
    await expect(status(page, 'A')).toHaveText('Empty');
  });

  test('the file picker loads a file card; the patch is named after it', async ({ page }) => {
    await open(page);
    await page.getByTestId('file-A').setInputFiles({
      name: 'orders.json',
      mimeType: 'application/json',
      buffer: Buffer.from('{"items": [1, 2, 3]}'),
    });
    await page.getByTestId('file-B').setInputFiles({
      name: 'orders-new.json',
      mimeType: 'application/json',
      buffer: Buffer.from('{"items": [1, 2, 4]}'),
    });
    await expect(page.getByRole('group', { name: 'Original file' })).toContainText('orders.json');
    await expect(status(page, 'B')).toHaveText(/^Valid · 5 nodes/);
    await expect(page.getByTestId('nav-count')).toHaveText('– of 1');
    await page.getByRole('button', { name: /^Export/ }).click();
    const download = page.waitForEvent('download');
    await page.getByRole('menuitem', { name: 'Download JSON Patch' }).click();
    expect((await download).suggestedFilename()).toBe('orders.patch.json');
  });

  test('two files dropped anywhere go to A and B sorted by name', async ({ page }) => {
    await open(page);
    await dropFiles(page, 'main', [
      { name: 'b-second.json', text: '[2]' },
      { name: 'a-first.json', text: '[1]' },
    ]);
    await expect(page.getByRole('group', { name: 'Original file' })).toContainText('a-first.json');
    await expect(page.getByRole('group', { name: 'Modified file' })).toContainText('b-second.json');
    await expect(page.getByTestId('chip-change')).toContainText('1');
  });

  test('more than two dropped files are rejected with a toast', async ({ page }) => {
    await open(page);
    await dropFiles(page, 'main', [
      { name: 'a.json', text: '1' },
      { name: 'b.json', text: '2' },
      { name: 'c.json', text: '3' },
    ]);
    await expect(page.getByTestId('toasts')).toContainText('Drop one file per side, or two files at once.');
    await expect(status(page, 'A')).toHaveText('Empty');
  });

  test('replacing a file mid-parse cancels the first parse', async ({ page }) => {
    await open(page);
    const panelA = '[data-testid="panel-A"] .panel-head';
    await dropFiles(page, panelA, [
      { name: 'huge.json', repeat: { head: '[', body: '123456789,', count: 6_000_000, tail: '0]' } },
    ]);
    await expect(status(page, 'A')).toHaveText(/^Parsing… \d+%$/);
    await dropFiles(page, panelA, [{ name: 'small.json', text: '{"ok": true}' }]);
    await expect(page.getByRole('group', { name: 'Original file' })).toContainText('small.json');
    await expect(status(page, 'A')).toHaveText(/^Valid · 2 nodes · 12 B$/);
    // The cancelled parse never reports back.
    await page.waitForTimeout(1_500);
    await expect(status(page, 'A')).toHaveText(/^Valid · 2 nodes · 12 B$/);
  });

  test('URL hash data: values load into the editors', async ({ page }) => {
    const right = Buffer.from('{"a": 2, "s": "x+y?"}').toString('base64url');
    await open(page, `#left=data:,${encodeURIComponent('{"a": 1, "s": "x+y?"}')}&right=data:application/json;base64,${right}`);
    await expect.poll(() => editorText(page, 'A')).toBe('{"a": 1, "s": "x+y?"}');
    await expect.poll(() => editorText(page, 'B')).toBe('{"a": 2, "s": "x+y?"}');
    await expect(page.getByTestId('nav-count')).toHaveText('– of 1');
  });

  test('URL hash values other than data: are ignored with a toast', async ({ page }) => {
    await open(page, '#left=https://example.com/a.json&right=data:base64,WzFd');
    await expect(page.getByTestId('toasts')).toContainText(
      'Only data: values are supported in the URL; nothing was fetched.',
    );
    expect(await editorText(page, 'A')).toBe('');
    await expect.poll(() => editorText(page, 'B')).toBe('[1]');
  });
});

test.describe('results', () => {
  test('identical documents show the Identical banner', async ({ page }) => {
    await open(page);
    await setEditor(page, 'A', '{"a": 1, "b": [1, 2]}');
    await setEditor(page, 'B', '{"b": [1.0, 2e0], "a": 1}');
    await expect(page.getByTestId('banner-identical')).toHaveText('Identical');
  });

  test('differences within tolerance show the Equivalent banner', async ({ page }) => {
    await open(page);
    await page.getByLabel('Tolerance mode').selectOption('abs');
    await page.getByLabel('Tolerance epsilon').fill('0.01');
    await setEditor(page, 'A', '{"x": 1.0, "y": [10]}');
    await setEditor(page, 'B', '{"x": 1.005, "y": [10.001]}');
    await expect(page.getByTestId('banner-equivalent')).toHaveText('Equivalent under current options');
    // Options persist (only options) across reloads.
    await page.reload();
    await expect(page.getByLabel('Tolerance epsilon')).toHaveValue('0.01');
    expect(await editorText(page, 'A')).toBe('');
  });

  test('n / p navigate, but not while typing in an editor', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await page.getByRole('heading', { name: 'JSON Parity', exact: true }).click();
    await page.keyboard.press('n');
    await expect(page.getByTestId('nav-count')).toHaveText('1 of 5');
    await page.keyboard.press('n');
    await expect(page.getByTestId('nav-count')).toHaveText('2 of 5');
    await page.keyboard.press('p');
    await expect(page.getByTestId('nav-count')).toHaveText('1 of 5');
    await editor(page, 'B').click();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('n');
    await page.keyboard.press('n');
    await expect(page.getByTestId('nav-count')).toHaveText('1 of 5');
    await expect.poll(() => editorText(page, 'B')).toMatch(/nn$/);
  });

  test('summary chips filter the list of changes', async ({ page }) => {
    await open(page);
    await loadSample(page);
    const list = page.getByTestId('changes-list').getByRole('listitem');
    await expect(list).toHaveCount(5);
    const added = page.getByTestId('chip-add');
    await expect(added).toHaveText(/added \(2\)/);
    await added.click();
    await expect(added).toHaveAttribute('aria-pressed', 'false');
    await expect(list).toHaveCount(3);
    await expect(page.getByTestId('nav-count')).toHaveText('– of 3');
    await added.click();
    await expect(list).toHaveCount(5);
  });

  test('folds expand one level and collapse again', async ({ page }) => {
    await open(page);
    await loadSample(page);
    const left = page.getByTestId('pane-left');
    const fold = left.getByRole('button', { name: /Expand .*unchanged lines/ }).last();
    await expect(left).not.toContainText('"theme"');
    await fold.click();
    await expect(left).toContainText('"theme": "dark",');
    await left.getByRole('button', { name: 'Collapse' }).first().click();
    await expect(left).not.toContainText('"theme"');
    await page.getByRole('button', { name: 'Expand all' }).click();
    await expect(left).toContainText('"theme": "dark",');
    // Rows are virtualized: scroll to the end to render the last ones.
    await left.evaluate((el) => {
      el.scrollTop = el.scrollHeight;
    });
    await expect(left).toContainText('"search": true,');
    await page.getByRole('button', { name: 'Collapse unchanged' }).click();
    await expect(left).not.toContainText('"search"');
  });

  test('shadowed keys are greyed with a W002 marker; moves have badges', async ({ page }) => {
    await open(page);
    await loadSample(page);
    const left = page.getByTestId('pane-left');
    await expect(left.locator('.k-shadowed')).toContainText('"currency": "EUR",');
    await expect(left.locator('.k-shadowed')).toContainText('W002');
    await expect(page.getByTestId('pane-right')).toContainText('moved from [2]');
    await expect(left).toContainText('moved to [0]');
  });

  test('locating a change scrolls to it and highlights the row', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await page.getByTestId('changes-list').getByRole('button', { name: /users\[id=1\]\.role/ }).click();
    const row = page.getByTestId('pane-right').locator('.row.highlight');
    await expect(row).toContainText('"role": "owner"');
    await expect(page.getByTestId('nav-count')).toHaveText(/^\d of 5$/);
    await expect(row).toHaveCount(0, { timeout: 4_000 });
    // Enter on a focused item jumps too.
    await page.getByTestId('changes-list').getByRole('button', { name: /version/ }).focus();
    await page.keyboard.press('Enter');
    await expect(page.getByTestId('pane-left').locator('.row.highlight')).toContainText('"version": 3,');
  });

  test('a long string is cut and its full text loads on click', async ({ page }) => {
    await open(page);
    const long = 'x'.repeat(2_500);
    await setEditor(page, 'A', `{"s": "${long}", "n": 1}`);
    await setEditor(page, 'B', `{"s": "${long}y", "n": 1}`);
    const right = page.getByTestId('pane-right');
    const marker = right.getByRole('button', { name: '… (+503 chars)' });
    await marker.click();
    await expect(right).toContainText(`${long}y",`);
  });

  test('the JSON Patch download is a valid patch', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await page.getByRole('button', { name: /^Export/ }).click();
    const download = page.waitForEvent('download');
    await page.getByRole('menuitem', { name: 'Download JSON Patch' }).click();
    const file = await download;
    expect(file.suggestedFilename()).toBe('jsonparity.patch.json');
    const patch = JSON.parse(await readFile(await file.path(), 'utf8')) as { op: string; path: string }[];
    expect(patch.map((p) => p.op).sort()).toEqual(['add', 'add', 'move', 'replace', 'replace']);
    expect(patch).toContainEqual({ op: 'replace', path: '/version', value: '3.1' });
  });

  test('Compare button for large inputs, disabled with the error named', async ({ page }) => {
    await open(page);
    const big = `[${'1234567890,'.repeat(100_000)}0]`;
    await pasteText(page, 'A', { text: big });
    await setEditor(page, 'B', '[1,');
    const compare = page.getByRole('button', { name: 'Compare', exact: true });
    await expect(compare).toBeDisabled();
    await expect(page.locator('.compare-wrap')).toHaveAttribute('title', /^Modified: Error E001 at 1:4/);
    await setEditor(page, 'B', '[1]');
    await expect(compare).toBeEnabled();
    await expect(page.getByTestId('results-message')).toContainText('Press Compare');
    await page.keyboard.press('ControlOrMeta+Enter');
    await expect(page.getByTestId('nav-count')).toHaveText(/^– of [1-9][\d,]*$/);
  });

  test('Compare never appears for small files, invalid or valid, nor for an invalid large one', async ({ page }) => {
    await open(page);
    // Records every moment a Compare button exists, between mutations.
    await page.evaluate(() => {
      const w = window as unknown as { __compareSeen: number };
      w.__compareSeen = 0;
      const check = () => {
        if (document.querySelector('.compare-bar button')) w.__compareSeen++;
      };
      new MutationObserver(check).observe(document.body, { subtree: true, childList: true, attributes: true });
    });
    const pick = async (doc: 'A' | 'B', name: string, buffer: Buffer) => {
      await page.getByTestId(`file-${doc}`).setInputFiles({ name, mimeType: 'application/json', buffer });
    };
    await pick('A', 'bad.json', Buffer.from('{"a": x}'));
    await expect(status(page, 'A')).toHaveText(/^Error E002/);
    await pick('B', 'ok.json', Buffer.from('{"a": 1}'));
    await pick('A', 'ok2.json', Buffer.from('{"a": 2}'));
    await expect(page.getByTestId('nav-count')).toHaveText('– of 1');
    // A 2.5 MB file that is not JSON: its size is only known once parsed.
    await pick('A', 'not-json.json', Buffer.concat([Buffer.from('%PDF-1.7 '), Buffer.alloc(2_500_000, 120)]));
    await expect(status(page, 'A')).toHaveText(/^Error E002/);
    await page.getByRole('button', { name: 'Clear' }).first().click();
    await expect(status(page, 'A')).toHaveText(/^Empty/);
    expect(await page.evaluate(() => (window as unknown as { __compareSeen: number }).__compareSeen)).toBe(0);
  });

  test('diff rows have no borders or separators', async ({ page }) => {
    await open(page);
    await loadSample(page);
    await page.getByRole('button', { name: 'Expand all' }).click();
    const widths = await page.locator('[data-testid^="pane-"] .row, [data-testid^="pane-"] .line').evaluateAll((els) =>
      els.flatMap((el) => {
        const cs = getComputedStyle(el);
        // A row the virtual list has just dropped has no computed style.
        return [cs.borderTopWidth, cs.borderRightWidth, cs.borderBottomWidth, cs.borderLeftWidth].filter(Boolean);
      }),
    );
    expect(widths.length).toBeGreaterThan(20);
    expect([...new Set(widths)]).toEqual(['0px']);
  });

  test('a valid file over 1 MiB shows the Compare button', async ({ page }) => {
    await open(page);
    const big = Buffer.from(`[${'1234567890,'.repeat(100_000)}0]`);
    await page.getByTestId('file-A').setInputFiles({ name: 'big.json', mimeType: 'application/json', buffer: big });
    await page.getByTestId('file-B').setInputFiles({ name: 'b.json', mimeType: 'application/json', buffer: Buffer.from('[0]') });
    const compare = page.getByRole('button', { name: 'Compare', exact: true });
    await expect(compare).toBeEnabled();
    await compare.click();
    await expect(page.getByTestId('nav-count')).toHaveText(/^– of [1-9][\d,]*$/);
  });

  test('the file pickers list JSON files by default, with no other check', async ({ page }) => {
    await open(page);
    for (const doc of ['A', 'B']) {
      const input = page.getByTestId(`file-${doc}`);
      await expect(input).toHaveAttribute('accept', '.json,application/json');
      await expect(input).not.toHaveAttribute('required', /.*/);
      await expect(input).not.toHaveAttribute('pattern', /.*/);
    }
  });

  test('the shortcuts help opens with ? and closes with Esc', async ({ page }) => {
    await open(page);
    await page.getByRole('heading', { name: 'JSON Parity', exact: true }).click();
    await page.keyboard.press('?');
    await expect(page.getByTestId('help')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByTestId('help')).toBeHidden();
  });

  test('swap exchanges the documents and re-diffs', async ({ page }) => {
    await open(page);
    await setEditor(page, 'A', '{"a": 1}');
    await setEditor(page, 'B', '{"a": 1, "b": 2}');
    await expect(page.getByTestId('chip-add')).toContainText('1');
    await page.getByRole('button', { name: 'Swap Original and Modified' }).click();
    await expect(page.getByTestId('chip-remove')).toContainText('1');
    expect(await editorText(page, 'A')).toBe('{"a": 1, "b": 2}');
  });

  test('key-rule suggestions can be accepted or dismissed', async ({ page }) => {
    await open(page);
    await setEditor(page, 'A', '{"users": [{"id": 1, "n": "a"}, {"id": 2, "n": "b"}]}');
    await setEditor(page, 'B', '{"users": [{"id": 2, "n": "b"}, {"id": 1, "n": "c"}]}');
    const chip = page.getByTestId('suggestion');
    await expect(chip).toContainText('$.users looks keyed by id — Match by it?');
    await chip.getByRole('button', { name: 'Match' }).click();
    await expect(page.getByLabel('Rule 1 array path')).toHaveValue('$.users');
    await expect(page.getByTestId('chip-move')).toContainText('1');
    await page.getByRole('button', { name: 'Remove rule 1' }).click();
    await page.getByRole('button', { name: 'Dismiss the suggestion for $.users' }).click();
    await expect(chip).toHaveCount(0);
  });

  test('an invalid rule path shows O001 live', async ({ page }) => {
    await open(page);
    await page.getByRole('button', { name: 'Add rule' }).click();
    await page.getByLabel('Rule 1 array path').fill('$.items[');
    await expect(page.getByRole('alert').filter({ hasText: 'O001' })).toContainText(
      "Invalid path pattern at character 9: expected '*', a string or an index",
    );
  });
});

test.describe('options bar', () => {
  test('shows three labelled groups and an empty rules state', async ({ page }) => {
    await open(page);
    for (const name of ['Array keys', 'Tolerance', 'Sort keys']) {
      await expect(page.getByRole('group', { name, exact: true })).toBeVisible();
    }
    await expect(page.getByTestId('rules-empty')).toHaveText(
      'No rules — arrays are matched by content. Add a rule to match items by an id field.',
    );
    await page.getByRole('button', { name: 'Add rule' }).click();
    await expect(page.getByTestId('rules-empty')).toHaveCount(0);
    await expect(page.getByLabel('Rule 1 array path')).toHaveAttribute('placeholder', '$.items');
    const fields = page.getByLabel('Rule 1 key fields (comma-separated)');
    await expect(fields).toHaveAttribute('placeholder', 'id');
    await page.getByLabel('Rule 1 key type').selectOption({ label: 'First present of' });
    await expect(fields).toHaveAttribute('placeholder', 'id, _id, uuid');
    // Inline O002 next to the field, linked with aria-describedby.
    await page.getByLabel('Rule 1 array path').fill('$.items');
    await fields.fill('id');
    const err = page.getByTestId('rule-0').getByRole('alert');
    await expect(err).toContainText('O002');
    const errId = await err.getAttribute('id');
    expect(await fields.getAttribute('aria-describedby')).toContain(errId);
  });

  test('ε is disabled while tolerance is Off and shows a unit hint', async ({ page }) => {
    await open(page);
    const eps = page.getByLabel('Tolerance epsilon');
    await expect(page.getByLabel('Tolerance mode')).toHaveValue('off');
    await expect(eps).toBeDisabled();
    await expect(page.getByTestId('tol-hint')).toHaveText('Numbers must be exactly equal.');
    await page.getByLabel('Tolerance mode').selectOption('rel');
    await expect(eps).toBeEnabled();
    await expect(page.getByTestId('tol-hint')).toContainText('0.01 = 1%');
    await eps.fill('0');
    const err = page.getByRole('alert').filter({ hasText: 'O003' });
    await expect(err).toContainText('Tolerance must be a finite number > 0');
    expect(await eps.getAttribute('aria-describedby')).toContain('tol-err');
    await page.getByLabel('Tolerance mode').selectOption('off');
    await expect(eps).toBeDisabled();
    await expect(err).toHaveCount(0);
  });

  test('tooltips show on keyboard focus and hover, and Esc dismisses them', async ({ page }) => {
    await open(page);
    const info = page.getByRole('button', { name: 'About Array keys' });
    const tipId = await info.getAttribute('aria-describedby');
    expect(tipId).toBeTruthy();
    const tip = page.locator(`[id="${tipId ?? ''}"]`);
    await expect(tip).toHaveAttribute('role', 'tooltip');
    await expect(tip).toBeHidden();
    await info.focus();
    await expect(tip).toBeVisible();
    await expect(tip).toContainText('first rule whose path matches');
    await page.keyboard.press('Escape');
    await expect(tip).toBeHidden();
    await expect(info).toBeFocused();
    await info.blur();
    // Hover.
    const sortInfo = page.getByRole('button', { name: 'About Sort keys' });
    const sortTip = page.getByRole('tooltip', { name: /Display only/ });
    await expect(sortTip).toBeHidden();
    await sortInfo.hover();
    await expect(sortTip).toBeVisible();
    await expect(sortTip).toContainText('does not change the diff');
    await page.mouse.move(0, 0);
    await expect(sortTip).toBeHidden();
    // Buttons have tooltips too.
    await page.getByRole('button', { name: 'Add rule' }).hover();
    await expect(page.getByRole('tooltip', { name: 'Add an array key rule (up to 64).' })).toBeVisible();
  });
});

test.describe('privacy', () => {
  test('no CSP violations and no network requests after load', async ({ page, csp }) => {
    await open(page);
    await page.waitForLoadState('load');
    const requests: string[] = [];
    page.on('request', (r) => {
      if (!/^(data|blob):/.test(r.url())) requests.push(r.url());
    });
    await loadSample(page);
    await page.getByRole('button', { name: 'Expand all' }).click();
    await page.keyboard.press('n');
    await page.getByRole('button', { name: /^Export/ }).click();
    const download = page.waitForEvent('download');
    await page.getByRole('menuitem', { name: 'Download JSON Patch' }).click();
    await download;
    await page.getByTestId('file-A').setInputFiles({
      name: 'x.json',
      mimeType: 'application/json',
      buffer: Buffer.from('{"store": 1}'),
    });
    await expect(status(page, 'A')).toHaveText(/^Valid/);
    await page.getByRole('button', { name: 'Keyboard shortcuts (?)' }).click();
    await page.keyboard.press('Escape');
    expect(requests).toEqual([]);
    expect(await csp.violations()).toEqual([]);
  });

  test('the privacy badge leads to the privacy route', async ({ page }) => {
    await open(page);
    await page.getByRole('link', { name: 'Runs locally — nothing is uploaded' }).click();
    await expect(page).toHaveURL(/\/privacy$/);
    await expect(page.getByRole('heading', { level: 1, name: 'Privacy' })).toBeVisible();
  });
});

test.describe('samples', () => {
  const LABEL: Record<OpKind, string> = {
    add: 'added',
    remove: 'removed',
    change: 'changed',
    replace: 'replaced',
    move: 'moved',
  };

  for (const [id, sample] of Object.entries(SAMPLES) as [keyof typeof SAMPLES, (typeof SAMPLES)[keyof typeof SAMPLES]][]) {
    test(`${sample.label} loads with its options and shows its changes`, async ({ page }) => {
      await open(page);
      await loadSample(page, id);
      for (const [kind, n] of Object.entries(sample.counts) as [OpKind, number][]) {
        await expect(page.getByTestId(`chip-${kind}`)).toHaveText(new RegExp(`${LABEL[kind]} \\(${n}\\)$`));
      }
      await expect(page.getByTestId('changes-list').getByRole('listitem')).toHaveCount(sample.total);
      expect(await editorText(page, 'A')).not.toBe('');
      expect(await editorText(page, 'B')).not.toBe('');
    });
  }

  test('each sample replaces the options of the previous one', async ({ page }) => {
    await open(page);
    await loadSample(page, 'inventory');
    const rules = page.getByRole('list', { name: 'Array key rules' }).getByRole('listitem');
    await expect(rules).toHaveCount(4);
    await expect(page.getByLabel('Rule 1 array path')).toHaveValue('$.stock');
    await expect(page.getByLabel('Rule 1 key type')).toHaveValue('composite');
    await expect(page.getByLabel('Rule 2 key type')).toHaveValue('firstOf');
    await expect(page.getByLabel('Rule 4 array path')).toHaveValue('$..lineItems');
    await expect(page.getByLabel('Tolerance mode')).toHaveValue('rel');
    await expect(page.getByLabel('Tolerance epsilon')).toHaveValue('0.001');
    const list = page.getByTestId('changes-list');
    await expect(list).toContainText('$.stock[warehouse="AMS",sku="KB-101"].qty');
    await expect(list).toContainText('$.customers[_id="6f1e2a"].tier');
    await expect(list).toContainText('$.orders[orderId="SO-5001"].lineItems[sku="MS-220"].price');
    // Within 0.1%: not listed.
    await expect(list).not.toContainText('sku="KB-101"].unitCost');

    await loadSample(page, 'telemetry');
    await expect(rules).toHaveCount(1);
    await expect(page.getByLabel('Rule 1 array path')).toHaveValue('$.sensors');
    await expect(page.getByLabel('Tolerance mode')).toHaveValue('abs');
    await expect(page.getByLabel('Tolerance epsilon')).toHaveValue('0.05');
    await expect(page.getByRole('checkbox', { name: /Sort keys/ })).toBeChecked();
    await expect(list).toContainText('$.sensors[id="co2-01"].value');
    await expect(list).not.toContainText('[id="t-01"]');

    await loadSample(page, 'store');
    await expect(page.getByRole('checkbox', { name: /Sort keys/ })).not.toBeChecked();
    await expect(page.getByLabel('Tolerance epsilon')).toHaveValue('0.001');
  });

  test('the "Try it out" menu works from the keyboard and closes on Escape', async ({ page }) => {
    await open(page);
    const button = tryItOut(page);
    await expect(button.locator('svg.chevron')).toBeVisible();
    expect((await button.locator('svg.chevron').boundingBox())?.width).toBeGreaterThanOrEqual(14);
    const menu = page.getByRole('menu', { name: 'Samples' });
    await expect(button).toHaveAttribute('aria-haspopup', 'menu');
    await expect(button).toHaveAttribute('aria-expanded', 'false');
    await button.focus();
    await page.keyboard.press('Enter');
    await expect(menu).toBeVisible();
    await expect(button).toHaveAttribute('aria-expanded', 'true');
    await expect(menu.getByRole('menuitem')).toHaveCount(3);
    await expect(menu.getByRole('menuitem', { name: 'Store settings' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(menu.getByRole('menuitem', { name: 'Inventory / orders' })).toBeFocused();
    await page.keyboard.press('End');
    await expect(menu.getByRole('menuitem', { name: 'Telemetry / sensor readings' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(menu.getByRole('menuitem', { name: 'Store settings' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(menu).toBeHidden();
    await expect(button).toBeFocused();
    await expect(button).toHaveAttribute('aria-expanded', 'false');
    // ↑ opens on the last item; Enter loads it.
    await page.keyboard.press('ArrowUp');
    await expect(menu.getByRole('menuitem', { name: 'Telemetry / sensor readings' })).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(menu).toBeHidden();
    await expect(page.getByTestId('nav-count')).toHaveText(`– of ${SAMPLES.telemetry.total}`);
    // A click outside closes it.
    await button.click();
    await expect(menu).toBeVisible();
    await page.getByRole('heading', { name: 'JSON Parity', exact: true }).click();
    await expect(menu).toBeHidden();
  });
});

test.describe('collapsible options', () => {
  const toggle = (page: Page) => page.getByRole('button', { name: 'Diff options' });

  test('collapses, expands again, and remembers the choice across a reload', async ({ page }) => {
    await open(page);
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'true');
    await expect(page.getByTestId('opt-tol')).toBeVisible();
    await expect(page.getByTestId('active-options')).toHaveCount(0);

    await page.getByLabel('Tolerance mode').selectOption('rel');
    await page.getByLabel('Tolerance epsilon').fill('0.001');
    await page.getByLabel('Sort keys A–Z').check();

    await toggle(page).focus();
    await page.keyboard.press('Enter');
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'false');
    await expect(page.getByTestId('opt-tol')).toBeHidden();
    await expect(page.getByTestId('active-chip')).toHaveText(['Tolerance 0.1%', 'sorted keys']);
    await expect(page.getByRole('button', { name: 'Reset', exact: true })).toBeEnabled();

    await page.reload();
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'false');
    await expect(page.getByTestId('active-chip')).toHaveText(['Tolerance 0.1%', 'sorted keys']);

    await page.getByRole('button', { name: 'Reset', exact: true }).click();
    await page.getByTestId('confirm').getByTestId('confirm-yes').click();
    await expect(page.getByTestId('active-options')).toHaveCount(0);

    await toggle(page).click();
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'true');
    await expect(page.getByTestId('opt-tol')).toBeVisible();
    await page.reload();
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'true');
  });

  test('starts collapsed on a narrow screen unless the user chose otherwise', async ({ page }) => {
    await page.setViewportSize({ width: 600, height: 900 });
    await open(page);
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'false');
    await expect(page.getByTestId('active-options')).toHaveCount(0);
    await toggle(page).click();
    await page.reload();
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'true');
  });
});

test.describe('options-active chips', () => {
  const chips = (page: Page) => page.getByTestId('active-chip');
  const toggle = (page: Page) => page.getByRole('button', { name: 'Diff options' });

  test('no chips at the defaults; one per active option class, updating at once', async ({ page }) => {
    await open(page);
    await expect(page.getByTestId('active-options')).toHaveCount(0);
    await page.getByLabel('Tolerance mode').selectOption('rel');
    await page.getByLabel('Tolerance epsilon').fill('0.001');
    await expect(chips(page)).toHaveText(['Tolerance 0.1%']);
    await page.getByLabel('Sort keys A–Z').check();
    await expect(chips(page)).toHaveText(['Tolerance 0.1%', 'sorted keys']);
    await page.getByLabel('Tolerance mode').selectOption('off');
    await expect(chips(page)).toHaveText(['sorted keys']);
    await page.getByLabel('Sort keys A–Z').uncheck();
    await expect(page.getByTestId('active-options')).toHaveCount(0);
  });

  test('a chip opens and focuses the options panel', async ({ page }) => {
    await open(page);
    await page.getByLabel('Sort keys A–Z').check();
    await toggle(page).click();
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'false');
    await chips(page).first().click();
    await expect(toggle(page)).toHaveAttribute('aria-expanded', 'true');
    await expect(toggle(page)).toBeFocused();
    await expect(toggle(page)).toBeInViewport();
  });

  test('errors show one red non-itemised chip', async ({ page }) => {
    await open(page);
    await page.getByLabel('Tolerance mode').selectOption('abs');
    await page.getByLabel('Tolerance epsilon').fill('0');
    const note = page.getByTestId('active-chip-errors');
    await expect(note).toHaveText('Options have errors');
    await expect(note).toHaveCount(1);
    await note.click();
    await expect(toggle(page)).toBeFocused();
    await page.getByLabel('Tolerance epsilon').fill('0.5');
    await expect(note).toHaveCount(0);
  });

  test('on a small screen the chips stay one per option and scroll sideways', async ({ page }) => {
    await page.setViewportSize({ width: 200, height: 900 });
    await open(page);
    await toggle(page).click();
    await page.getByLabel('Sort keys A–Z').check();
    await page.getByLabel('Tolerance mode').selectOption('abs');
    await page.getByLabel('Tolerance epsilon').fill('0.5');
    await expect(chips(page)).toHaveCount(2);
    await expect(chips(page).first()).toBeVisible();
    const row = page.getByTestId('active-options');
    expect(await row.evaluate((el) => getComputedStyle(el).overflowX)).toBe('auto');
    expect(await row.evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(true);
    const wrap = page.locator('.active-options-wrap');
    await expect(wrap).toHaveAttribute('data-more-right', 'true');
    await expect(wrap).toHaveAttribute('data-more-left', 'false');
    await row.evaluate((el) => { el.scrollTo({ left: el.scrollWidth }); });
    await expect(wrap).toHaveAttribute('data-more-right', 'false');
    await expect(wrap).toHaveAttribute('data-more-left', 'true');
    await chips(page).first().click();
    await expect(toggle(page)).toBeFocused();
  });
});

test.describe('reset and confirmation', () => {
  const confirm = (page: Page) => page.getByTestId('confirm');
  const reset = (page: Page) => page.getByRole('button', { name: 'Reset', exact: true });
  const savedOptions = (page: Page) =>
    page.evaluate(() => localStorage.getItem('jsonparity:options:v1'));

  test('Reset is disabled on default options and enabled once they change', async ({ page }) => {
    await open(page);
    await expect(reset(page)).toBeDisabled();
    await loadSample(page, 'inventory');
    await expect(reset(page)).toBeEnabled();
    await reset(page).click();
    await confirm(page).getByTestId('confirm-yes').click();
    await expect(reset(page)).toBeDisabled();
  });

  test('Reset asks first; cancelling changes nothing, confirming restores the options and keeps the documents', async ({ page }) => {
    await open(page);
    await loadSample(page, 'inventory');
    await setEditor(page, 'A', '{"x": 1}');
    await reset(page).click();
    await expect(confirm(page)).toBeVisible();
    await confirm(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(confirm(page)).toBeHidden();
    await expect(page.getByLabel('Tolerance epsilon')).toHaveValue('0.001');

    await reset(page).click();
    await confirm(page).getByTestId('confirm-yes').click();
    await expect(confirm(page)).toBeHidden();
    expect(await editorText(page, 'A')).toBe('{"x": 1}');
    await expect(page.getByLabel('Tolerance mode')).toHaveValue('off');
    await expect(page.getByLabel('Rule 1 array path')).toHaveCount(0);
    expect(await savedOptions(page)).toBeNull();
  });

  test('a sample loads without a prompt when nothing changed, with one after an edit', async ({ page }) => {
    await open(page);
    await loadSample(page, 'inventory');
    // Sample A then sample B, unchanged: no modal (loadSample waits for the diff).
    await loadSample(page, 'telemetry');
    await expect(confirm(page)).toBeHidden();
    await setEditor(page, 'B', '{"mine": true}');
    await tryItOut(page).click();
    await page.getByRole('menuitem', { name: SAMPLES.store.label }).click();
    await expect(confirm(page)).toContainText('Replace your documents and options with the example?');
    await confirm(page).getByRole('button', { name: 'Cancel' }).click();
    expect(await editorText(page, 'B')).toBe('{"mine": true}');
    await tryItOut(page).click();
    await page.getByRole('menuitem', { name: SAMPLES.store.label }).click();
    await confirm(page).getByTestId('confirm-yes').click();
    await expect(page.getByTestId('nav-count')).toHaveText(`– of ${SAMPLES.store.total}`);
  });

  test("a sample's options are not kept across a reload", async ({ page }) => {
    await open(page);
    await loadSample(page, 'inventory');
    expect(await savedOptions(page)).toBeNull();
    await page.reload();
    await expect(page.getByLabel('Tolerance mode')).toHaveValue('off');
  });
});

test.describe('results toolbar', () => {
  const toolbar = (page: Page) => page.locator('.result-toolbar');

  test('wide: chips inline with counts in parentheses; separators between groups except fold-buttons | menu', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 800 });
    await open(page);
    await loadSample(page);
    await expect(page.getByRole('group', { name: 'Show or hide change kinds' })).toBeVisible();
    await expect(page.getByTestId('filters-button')).toHaveCount(0);
    await expect(page.getByTestId('chip-add')).toHaveText('+ added (2)');
    const seps = await toolbar(page).evaluate((el) =>
      Array.from(el.children).map((c, i) => ({
        cls: c.className,
        sep: i === 0 ? 'none' : getComputedStyle(c, '::before').content,
      })),
    );
    expect(seps.length).toBeGreaterThanOrEqual(5);
    expect(seps[0]?.sep).toBe('none');
    for (const [i, c] of seps.entries()) {
      if (i === 0) continue;
      if (c.cls === 'menu') expect(c.sep, 'before the menu').toMatch(/none|normal/);
      else expect(c.sep, `before ${c.cls}`).toBe('""');
    }
    expect(seps.at(-1)?.cls).toBe('menu');
    expect(seps.at(-2)?.cls).toBe('fold-buttons');
  });

  test('small: filters dropdown with the hidden count, toggling and strikethrough, Escape and outside click', async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 844 });
    await open(page);
    await loadSample(page);
    const button = page.getByTestId('filters-button');
    await expect(button).toHaveText('Filters (0) ▾');
    await expect(button).toHaveAttribute('aria-expanded', 'false');
    await expect(page.getByTestId('chip-add')).toHaveCount(0);
    // No separators on a small screen.
    expect(
      await toolbar(page).evaluate((el) =>
        Array.from(el.children).map((c) => getComputedStyle(c, '::before').content),
      ),
    ).not.toContain('""');
    await button.click();
    await expect(button).toHaveAttribute('aria-expanded', 'true');
    const added = page.getByTestId('chip-add');
    await expect(added).toHaveText('+ added (2)');
    await expect(added).toHaveCSS('text-decoration-line', 'none');
    await added.click();
    await expect(added).toHaveAttribute('aria-pressed', 'false');
    await expect(added).toHaveCSS('text-decoration-line', 'line-through');
    await expect(button).toHaveText('Filters (1) ▾');
    await expect(page.getByTestId('changes-list').getByRole('listitem')).toHaveCount(3);
    // Escape closes it and returns focus; the state persists on reopening.
    await page.keyboard.press('Escape');
    await expect(button).toHaveAttribute('aria-expanded', 'false');
    await expect(added).toHaveCount(0);
    await expect(button).toBeFocused();
    await button.click();
    await expect(added).toHaveCSS('text-decoration-line', 'line-through');
    // Outside click closes.
    await page.getByTestId('nav-count').click();
    await expect(added).toHaveCount(0);
    // Keyboard: Enter opens, Tab reaches the chips.
    await button.focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Tab');
    await expect(page.getByTestId('chip-add')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(button).toHaveText('Filters (0) ▾');
  });
});
