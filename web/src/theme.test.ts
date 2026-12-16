// Theme (SPEC §15.6): the two dark blocks of app.css agree, both palettes
// meet WCAG AA for their text tokens, the compiled boot script applies a
// choice as `applyTheme` does, and the choice is stored under its own key.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { runInNewContext } from 'node:vm';
import { describe, expect, it } from 'vitest';
import { compileThemeBoot, injectThemeBoot } from '../theme-plugin.ts';
import { applyTheme, readTheme, saveTheme, type ThemeChoice } from './state/theme';
import { THEME_COLORS, THEME_KEY } from './themeConstants';

const CSS = readFileSync(join(import.meta.dirname, 'styles', 'app.css'), 'utf8');

/** The custom-property declarations of the first rule body after `marker`. */
function tokens(marker: string): Map<string, string> {
  const start = CSS.indexOf(marker);
  if (start < 0) throw new Error(`app.css: ${marker} not found`);
  const open = CSS.indexOf('{', start);
  const body = CSS.slice(open + 1, CSS.indexOf('}', open));
  return new Map([...body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)].map(([, k = '', v = '']) => [k, v.trim()]));
}

const LIGHT = tokens(':root {');
const DARK_SYSTEM = tokens(":root:not([data-theme='light']) {");
const DARK_CHOSEN = tokens(":root[data-theme='dark'] {\n  --");
const DARK = new Map([...LIGHT, ...DARK_CHOSEN]);

function luminance(hex: string): number {
  const m = /^#([0-9a-f]{6})$/i.exec(hex);
  if (!m?.[1]) throw new Error(`not a #rrggbb colour: ${hex}`);
  const [r = 0, g = 0, b = 0] = [0, 2, 4].map((i) => {
    const c = Number.parseInt(m[1]?.slice(i, i + 2) ?? '0', 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}

const KINDS = ['add', 'remove', 'change', 'replace', 'move'];
const PAIRS: [string, string][] = [
  ['--fg', '--bg'],
  ['--fg-muted', '--bg'],
  ['--fg-muted', '--bg-alt'],
  ['--accent-fg', '--accent'],
  ...KINDS.flatMap((k): [string, string][] => [
    [`--${k}-fg`, `--${k}-bg`],
    [`--${k}-fg`, '--bg'],
  ]),
  ['--shadowed-fg', '--bg'],
  ['--danger', '--danger-bg'],
];

describe('app.css palettes', () => {
  it('the System-dark and Dark blocks hold exactly the same declarations', () => {
    expect(DARK_SYSTEM.size).toBeGreaterThan(20);
    expect([...DARK_CHOSEN]).toEqual([...DARK_SYSTEM]);
  });

  it('every dark token overrides a light one', () => {
    for (const k of DARK_SYSTEM.keys()) expect(LIGHT.has(k), k).toBe(true);
  });

  for (const [name, palette] of [
    ['light', LIGHT],
    ['dark', DARK],
  ] as const) {
    it(`${name} text tokens meet WCAG AA (4.5:1)`, () => {
      for (const [fg, bg] of PAIRS) {
        const ratio = contrast(palette.get(fg) ?? '', palette.get(bg) ?? '');
        expect(ratio, `${fg} on ${bg}: ${ratio.toFixed(2)}`).toBeGreaterThanOrEqual(4.5);
      }
    });
  }

  it('page-head.html carries the System theme colours', () => {
    const head = readFileSync(join(import.meta.dirname, '..', 'content', 'page-head.html'), 'utf8');
    expect(head).toContain(`content="${THEME_COLORS.light}" media="(prefers-color-scheme: light)"`);
    expect(head).toContain(`content="${THEME_COLORS.dark}" media="(prefers-color-scheme: dark)"`);
    expect(head).toMatch(/<!-- theme-boot -->/);
  });
});

interface FakeMeta {
  attrs: Record<string, string>;
  getAttribute(name: string): string | null;
  setAttribute(name: string, value: string): void;
}

function fakeMeta(content: string, media: string): FakeMeta {
  const attrs: Record<string, string> = { name: 'theme-color', content, media };
  return {
    attrs,
    getAttribute: (n) => attrs[n] ?? null,
    setAttribute: (n, v) => {
      attrs[n] = v;
    },
  };
}

function fakeDocument() {
  const metas = [
    fakeMeta(THEME_COLORS.light, '(prefers-color-scheme: light)'),
    fakeMeta(THEME_COLORS.dark, '(prefers-color-scheme: dark)'),
  ];
  return {
    documentElement: { dataset: {} as Record<string, string | undefined> },
    querySelectorAll: (sel: string) => (sel === 'meta[name="theme-color"]' ? metas : []),
    metas,
  };
}

function fakeStorage(init: Record<string, string> = {}) {
  const data = new Map(Object.entries(init));
  return {
    data,
    getItem: (k: string) => data.get(k) ?? null,
    setItem: (k: string, v: string) => void data.set(k, v),
    removeItem: (k: string) => void data.delete(k),
  };
}

const state = (doc: ReturnType<typeof fakeDocument>) => ({
  theme: doc.documentElement.dataset.theme,
  metas: doc.metas.map((m) => ({ ...m.attrs })),
});

describe('theme choice', () => {
  it('reads light and dark; anything else, or blocked storage, is System', () => {
    expect(readTheme(fakeStorage({ [THEME_KEY]: 'dark' }))).toBe('dark');
    expect(readTheme(fakeStorage({ [THEME_KEY]: 'light' }))).toBe('light');
    expect(readTheme(fakeStorage({ [THEME_KEY]: 'blue' }))).toBe('system');
    expect(readTheme(fakeStorage())).toBe('system');
    expect(readTheme(null)).toBe('system');
    const blocked = { ...fakeStorage(), getItem: () => { throw new Error('blocked'); } };
    expect(readTheme(blocked)).toBe('system');
  });

  it('stores Light and Dark; System removes the key', () => {
    const s = fakeStorage();
    saveTheme(s, 'dark');
    expect([...s.data]).toEqual([[THEME_KEY, 'dark']]);
    saveTheme(s, 'system');
    expect(s.data.size).toBe(0);
    const blocked = { ...s, setItem: () => { throw new Error('blocked'); } };
    expect(() => { saveTheme(blocked, 'light'); }).not.toThrow();
  });

  it('applyTheme sets data-theme and both metas; System restores them', () => {
    const doc = fakeDocument();
    const original = state(doc);
    applyTheme(doc, 'dark');
    expect(state(doc).theme).toBe('dark');
    expect(doc.metas.map((m) => m.attrs.content)).toEqual([THEME_COLORS.dark, THEME_COLORS.dark]);
    expect(doc.metas[0]?.attrs.media).toBe('(prefers-color-scheme: light)');
    applyTheme(doc, 'system');
    expect(state(doc)).toEqual(original);
  });

  it('the compiled boot script applies a stored choice as applyTheme does', async () => {
    const script = await compileThemeBoot();
    expect(script).not.toMatch(/\b(?:import|export)\b|__THEME_/);
    expect(script.length).toBeLessThan(600);
    for (const choice of ['system', 'light', 'dark'] as ThemeChoice[]) {
      const viaBoot = fakeDocument();
      const stored = choice === 'system' ? {} : { [THEME_KEY]: choice };
      runInNewContext(script, { document: viaBoot, localStorage: fakeStorage(stored) });
      const viaApp = fakeDocument();
      applyTheme(viaApp, choice);
      expect(state(viaBoot), choice).toEqual(state(viaApp));
    }
    const blocked = fakeDocument();
    runInNewContext(script, {
      document: blocked,
      get localStorage(): never {
        throw new Error('blocked');
      },
    });
    expect(state(blocked)).toEqual(state(fakeDocument()));
  });

  it('the marker becomes a classic script, removed in 404.html', () => {
    const html = '<meta />\n<!-- theme-boot -->\n<link />';
    expect(injectThemeBoot(html, 'index.html', '/assets/theme-x.js')).toBe(
      '<meta />\n<script src="/assets/theme-x.js"></script>\n<link />',
    );
    expect(injectThemeBoot(html, '404.html', '/assets/theme-x.js')).toBe('<meta />\n\n<link />');
  });
});
