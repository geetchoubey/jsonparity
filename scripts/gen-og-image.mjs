#!/usr/bin/env node
// Renders web/public/og.png (1200×630), the Open Graph / Twitter card image
// (SPEC §19.1): a branded card in system fonts, drawn as HTML and captured
// with Playwright's Chromium; and the app icons of the web app manifest
// (SPEC §15.7) in web/public/icons/: 192 and 512 px, a maskable 512 px and
// the 180 px apple-touch-icon, all the favicon's logo (icons/jsonparity.svg). Run from web/:
// `pnpm og` (needs `pnpm exec playwright install chromium` once). The PNGs
// are committed. An optional argument names another output directory.

import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const require = createRequire(join(root, 'web', 'package.json'));
const { chromium } = require('@playwright/test');
const outDir = process.argv[2] ?? join(root, 'web', 'public');
const out = join(outDir, 'og.png');

// The logo (web/public/icons/jsonparity.svg), drawn in its light palette:
// the glyph (braces and the added / changed / removed bars, 128-unit grid)
// and the palette, both read from the SVG (its first, light, fallbacks).
const SVG = readFileSync(join(root, 'web', 'public', 'icons', 'jsonparity.svg'), 'utf8');
const GLYPH = /<g fill="none"[\s\S]*<\/g>/.exec(SVG)[0];
const LIGHT = [...SVG.matchAll(/\.(\w+) \{ (fill|stroke): var\(--jp-\w+, (#[0-9a-f]+)\); \}/g)]
  .slice(0, 5)
  .map(([, cls, prop, color]) => `.${cls}{${prop}:${color}}`)
  .join('');
const BACKGROUND = /\.background \{ fill: var\(--jp-background, (#[0-9a-f]+)\)/.exec(SVG)[1];

/** The logo as an SVG: its rounded tile (`rx`) or full-bleed, with the
 *  glyph scaled about the centre (maskable icons keep it inside the 80%
 *  safe zone). */
const logo = (size, { rx = 27, scale = 1 } = {}) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 128 128">
  <style>${LIGHT}</style>
  <rect class="background" width="128" height="128" rx="${rx}"/>
  <g transform="translate(64 64) scale(${scale}) translate(-64 -64)">${GLYPH}</g></svg>`;

const ICONS = [
  { file: 'icons/icon-192.png', size: 192, opts: {} },
  { file: 'icons/icon-512.png', size: 512, opts: {} },
  { file: 'icons/icon-maskable-512.png', size: 512, opts: { rx: 0, scale: 0.8 } },
  // iOS rounds the corners itself and shows transparency as black.
  { file: 'icons/apple-touch-icon.png', size: 180, opts: { rx: 0, scale: 0.9 } },
];

const row = (sign, cls, text) => `<div class="row ${cls}"><span class="sign">${sign}</span>${text}</div>`;

const html = `<!doctype html>
<html><head><meta charset="utf-8"><style>
  * { box-sizing: border-box; margin: 0; }
  body {
    width: 1200px; height: 630px; overflow: hidden;
    background: #0f1216; color: #e6edf3;
    font-family: system-ui, -apple-system, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif;
    display: flex; flex-direction: column; justify-content: center; padding: 0 80px;
  }
  .brand { display: flex; align-items: center; gap: 22px; }
  .logo { width: 72px; height: 72px; }
  h1 { font-size: 76px; font-weight: 750; letter-spacing: -0.02em; }
  .tagline { margin-top: 18px; font-size: 34px; color: #9da7b3; }
  .diff { margin-top: 48px; display: grid; grid-template-columns: 1fr 1fr; gap: 20px; }
  .pane {
    background: #161b22; border: 2px solid #3d444d; border-radius: 14px; padding: 18px 22px;
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 25px; line-height: 1.6;
  }
  .row { padding: 0 10px; border-radius: 6px; white-space: pre; }
  .sign { display: inline-block; width: 30px; color: #9da7b3; }
  .rem { background: #49191c; color: #ffa198; }
  .add { background: #12361d; color: #7ee787; }
  .rem .sign, .add .sign { color: inherit; }
  .badge {
    margin-top: 34px; align-self: flex-start; font-size: 24px; color: #7ee787;
    background: #12361d; border-radius: 999px; padding: 6px 20px;
  }
</style></head><body>
  <div class="brand">
    ${logo(72).replace('<svg ', '<svg class="logo" ')}
    <h1>JSON Parity</h1>
  </div>
  <p class="tagline">Compare and diff JSON privately in your browser</p>
  <div class="diff">
    <div class="pane">
      ${row(' ', '', '"id": 42,')}
      ${row('−', 'rem', '"status": "draft",')}
      ${row(' ', '', '"tags": ["json", "diff"]')}
    </div>
    <div class="pane">
      ${row(' ', '', '"id": 42,')}
      ${row('+', 'add', '"status": "published",')}
      ${row(' ', '', '"tags": ["json", "diff"]')}
    </div>
  </div>
  <p class="badge">Runs locally — nothing is uploaded</p>
</body></html>`;

const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1200, height: 630 }, deviceScaleFactor: 1 });
  await page.setContent(html);
  await page.screenshot({ path: out, type: 'png' });
  console.log(`wrote ${out}`);
  for (const { file, size, opts } of ICONS) {
    const icon = await browser.newPage({ viewport: { width: size, height: size }, deviceScaleFactor: 1 });
    // Rounded icons keep transparent corners; full-bleed ones are opaque.
    const fullBleed = opts.rx === 0;
    const bg = fullBleed ? `body{background:${BACKGROUND}}` : '';
    await icon.setContent(`<!doctype html><style>*{margin:0}${bg}svg{display:block}</style>${logo(size, opts)}`);
    const path = join(outDir, file);
    await icon.screenshot({ path, type: 'png', omitBackground: !fullBleed });
    await icon.close();
    console.log(`wrote ${path}`);
  }
} finally {
  await browser.close();
}
