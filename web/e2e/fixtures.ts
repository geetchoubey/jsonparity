// Shared e2e helpers: a CSP violation reporter installed in every page,
// and helpers to drive the editors, drops and pastes.

import { expect, test as base, type Locator, type Page } from '@playwright/test';
import { ROUTES } from '../src/routes';

declare global {
  interface Window {
    __cspViolations?: string[];
  }
}

export const test = base.extend<{ csp: { violations: () => Promise<string[]> } }>({
  csp: [
    async ({ page }, use) => {
      const consoleViolations: string[] = [];
      page.on('console', (msg) => {
        const text = msg.text();
        if (/Content[- ]Security[- ]Policy/i.test(text) && !/frame-ancestors|report-uri/i.test(text)) {
          consoleViolations.push(text);
        }
      });
      await page.addInitScript(() => {
        window.__cspViolations = [];
        document.addEventListener('securitypolicyviolation', (e) => {
          window.__cspViolations?.push(`${e.violatedDirective}: ${e.blockedURI}`);
        });
      });
      const violations = async () => [
        ...consoleViolations,
        ...(await page.evaluate(() => window.__cspViolations ?? []).catch(() => [])),
      ];
      await use({ violations });
      // Every test doubles as a CSP check.
      expect(await violations()).toEqual([]);
    },
    { auto: true },
  ],
});

export { expect };

/** The page title (SPEC §19). */
export const TITLE = 'JSON Diff & Compare Tool – Free, Private, In-Browser | JSON Parity';

/** The content routes (SPEC §15.1, §19.1): each with its own title,
 *  canonical URL and h1, and its own HTML file for direct loads. */
const content = (path: string, title: string, label: string, h1: string) => ({
  path,
  title,
  label,
  h1,
  /** The meta description the route's HTML and the app use (src/routes.ts). */
  description: ROUTES.find((r) => r.path === path)?.description ?? '',
});

export const CONTENT_ROUTES = [
  content('/how-it-works', 'How JSON Parity Compares JSON: Arrays, Keys, Tolerance | JSON Parity', 'How it works', 'How JSON Parity compares'),
  content('/faq', 'JSON Compare FAQ: Privacy, Large Files, Arrays by ID | JSON Parity', 'FAQ', 'Frequently asked questions'),
  content('/privacy', 'Privacy: JSON Compared Only in Your Browser | JSON Parity', 'Privacy', 'Privacy'),
];

/** The host-statistics sentence of the privacy explainer (SPEC §19). */
export const HOST_STATS =
  'Our host (Cloudflare) keeps standard aggregate traffic statistics; the page itself runs no analytics and sets no cookies.';

export const editor = (page: Page, doc: 'A' | 'B'): Locator =>
  page.getByTestId(`editor-${doc}`).locator('.cm-content');

export const status = (page: Page, doc: 'A' | 'B'): Locator => page.getByTestId(`status-${doc}`);

/** Replaces an editor's text as typed input (not a paste). */
export async function setEditor(page: Page, doc: 'A' | 'B', text: string): Promise<void> {
  const ed = editor(page, doc);
  // Firefox (Juggler) sometimes inserts at the start when text is typed
  // right after the select-all of a non-empty editor, so the editor is
  // emptied first and that is checked before typing.
  await expect(async () => {
    await ed.click();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    expect(await editorText(page, doc)).toBe('');
  }).toPass({ timeout: 5_000 });
  if (text !== '') await page.keyboard.insertText(text);
}

export async function editorText(page: Page, doc: 'A' | 'B'): Promise<string> {
  return editor(page, doc).evaluate((el) =>
    Array.from(el.querySelectorAll('.cm-line'))
      .map((l) => l.textContent)
      .join('\n'),
  );
}

export async function open(page: Page, hash = ''): Promise<void> {
  await page.goto(`/${hash}`);
  await expect(page.getByRole('heading', { name: 'JSON Parity', exact: true })).toBeVisible();
}

/** Drops page-made files onto `selector` (no transfer through the driver). */
export async function dropFiles(
  page: Page,
  selector: string,
  files: { name: string; text?: string; repeat?: { head: string; body: string; count: number; tail: string } }[],
): Promise<void> {
  const dt = await page.evaluateHandle((specs) => {
    const transfer = new DataTransfer();
    for (const f of specs) {
      const parts = f.repeat
        ? [f.repeat.head, f.repeat.body.repeat(f.repeat.count), f.repeat.tail]
        : [f.text ?? ''];
      transfer.items.add(new File(parts, f.name, { type: 'application/json' }));
    }
    return transfer;
  }, files);
  await page.dispatchEvent(selector, 'dragenter', { dataTransfer: dt });
  await page.dispatchEvent(selector, 'dragover', { dataTransfer: dt });
  await page.dispatchEvent(selector, 'drop', { dataTransfer: dt });
}

/** Dispatches a paste of `text` (or of `repeat` × `count`, built in the
 *  page) into an editor. Firefox ignores `clipboardData` passed to the
 *  `ClipboardEvent` constructor of an untrusted event, so it is defined on
 *  the event instead. */
export async function pasteText(
  page: Page,
  doc: 'A' | 'B',
  content: { text: string } | { head: string; body: string; count: number; tail: string },
): Promise<void> {
  const ed = editor(page, doc);
  await ed.click();
  await ed.evaluate((el, c) => {
    const text = 'text' in c ? c.text : c.head + c.body.repeat(c.count) + c.tail;
    const data = new DataTransfer();
    data.setData('text/plain', text);
    const event = new ClipboardEvent('paste', { bubbles: true, cancelable: true });
    Object.defineProperty(event, 'clipboardData', { value: data });
    el.dispatchEvent(event);
  }, content);
}

/** The built-in samples (SPEC §15.4): menu label and change counts per
 *  kind under their own options (checked against the engine in
 *  src/state/sample.test.ts). */
export const SAMPLES = {
  store: { label: 'Store settings', counts: { add: 2, remove: 0, change: 1, replace: 1, move: 1 }, total: 5 },
  inventory: { label: 'Inventory / orders', counts: { add: 2, remove: 2, change: 5, replace: 1, move: 3 }, total: 13 },
  telemetry: {
    label: 'Telemetry / sensor readings',
    counts: { add: 2, remove: 2, change: 5, replace: 0, move: 1 },
    total: 10,
  },
} as const;

/** The header's menu of built-in samples (SPEC §15.4). */
export const tryItOut = (page: Page): Locator => page.getByRole('button', { name: 'Try it out', exact: true });

/** Picks a built-in sample from the "Try it out" menu and waits for its diff. */
export async function loadSample(page: Page, id: keyof typeof SAMPLES = 'store'): Promise<void> {
  await tryItOut(page).click();
  await page.getByRole('menuitem', { name: SAMPLES[id].label }).click();
  // After an edit the sample asks first (confirm modal).
  const yes = page.getByTestId('confirm-yes');
  if (await yes.waitFor({ timeout: 500 }).then(() => true, () => false)) await yes.click();
  await expect(page.getByTestId('nav-count')).toHaveText(`– of ${SAMPLES[id].total}`);
}
