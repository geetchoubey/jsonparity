// The build id shown in the diagnostic report (SPEC §15.8):
// `<package.json version>+<12 hex digits>`, a SHA-256 of the bundle's
// inputs. A content hash, not the commit: it changes exactly when the
// shipped files change (a docs-only commit gives the same id, so no
// spurious update toast), and CI and deploy.yml, building the same
// checkout with the same engine, get the same id.
//
// `node build-id.ts` prints it (deploy.yml maps it to the commit).

import { createHash } from 'node:crypto';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative, sep } from 'node:path';
import { pathToFileURL } from 'node:url';

const WEB_DIR = import.meta.dirname;

/** Directories whose files are bundle inputs. */
const INPUT_DIRS = ['src', 'content', 'public'];

/** Unit tests are not shipped. */
const isInput = (rel: string): boolean => !/\.test\.tsx?$/.test(rel) && !rel.split('/').some((p) => p.startsWith('.'));

function walk(dir: string, out: string[]): void {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) walk(path, out);
    else if (entry.isFile()) out.push(path);
  }
}

/** The bundle inputs, as paths relative to `webDir` with `/` separators:
 *  `src/**` (but tests, including `src/generated/`, the engine),
 *  `content/**`, `public/**` and the route HTML files. */
export function buildInputs(webDir: string = WEB_DIR): string[] {
  const files: string[] = [];
  for (const dir of INPUT_DIRS) {
    const path = join(webDir, dir);
    if (statSync(path, { throwIfNoEntry: false })?.isDirectory()) walk(path, files);
  }
  for (const entry of readdirSync(webDir)) if (entry.endsWith('.html')) files.push(join(webDir, entry));
  return files
    .map((f) => relative(webDir, f).split(sep).join('/'))
    .filter(isInput)
    .sort();
}

/** `<version>+<sha256 of the inputs' names and contents, 12 hex digits>`. */
export function buildId(webDir: string = WEB_DIR): string {
  const pkg = JSON.parse(readFileSync(join(webDir, 'package.json'), 'utf8')) as { version?: string };
  const hash = createHash('sha256');
  for (const rel of buildInputs(webDir)) {
    hash.update(`${rel}\0`);
    hash.update(readFileSync(join(webDir, rel)));
    hash.update('\0');
  }
  return `${pkg.version ?? '0.0.0'}+${hash.digest('hex').slice(0, 12)}`;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log(buildId());
}
