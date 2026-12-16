// The build id of the diagnostic report (SPEC §15.8, web/build-id.ts).

import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { buildId, buildInputs } from '../build-id.ts';

const dirs: string[] = [];

function fixture(files: Record<string, string>): string {
  const dir = mkdtempSync(join(tmpdir(), 'jp-build-id-'));
  dirs.push(dir);
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, name)), { recursive: true });
    writeFileSync(join(dir, name), text);
  }
  return dir;
}

afterEach(() => {
  for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true });
});

const FILES = {
  'package.json': '{"version":"1.2.3"}',
  'index.html': '<p>app</p>',
  'src/main.tsx': 'boot();',
  'src/main.test.ts': 'test();',
  'src/generated/wasm_bytes.ts': 'export const wasmBase64 = "AA";',
  'content/faq.html': '<details></details>',
  'public/icons/a.svg': '<svg/>',
  'vite.config.ts': 'config',
  'e2e/x.spec.ts': 'spec',
};

describe('buildId', () => {
  it('is <version>+<12 hex> and stable for the same inputs', () => {
    const id = buildId(fixture(FILES));
    expect(id).toMatch(/^1\.2\.3\+[0-9a-f]{12}$/);
    expect(buildId(fixture(FILES))).toBe(id);
  });

  it('covers src (not tests), content, public and the route HTML files', () => {
    expect(buildInputs(fixture(FILES))).toEqual([
      'content/faq.html',
      'index.html',
      'public/icons/a.svg',
      'src/generated/wasm_bytes.ts',
      'src/main.tsx',
    ]);
  });

  it('changes when a shipped file changes, not when a test or tooling file does', () => {
    const id = buildId(fixture(FILES));
    for (const name of ['src/main.tsx', 'content/faq.html', 'public/icons/a.svg', 'index.html', 'src/generated/wasm_bytes.ts']) {
      expect(buildId(fixture({ ...FILES, [name]: 'changed' })), name).not.toBe(id);
    }
    for (const name of ['src/main.test.ts', 'vite.config.ts', 'e2e/x.spec.ts']) {
      expect(buildId(fixture({ ...FILES, [name]: 'changed' })), name).toBe(id);
    }
  });

  it('is the real build id of this checkout', () => {
    expect(buildId()).toMatch(/^\d+\.\d+\.\d+\+[0-9a-f]{12}$/);
  });
});
