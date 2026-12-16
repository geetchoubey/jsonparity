# Building JSON Parity

This document is for people working on JSON Parity itself: how it is put
together, how to build and test it, and how it is deployed. For what the
tool does and how to use it, see [README.md](README.md). To contribute, see
[CONTRIBUTING.md](CONTRIBUTING.md).

## How it works inside

A Rust engine compiled to WebAssembly parses both documents into a flat,
hashed node list and compares them by meaning, not by text: key order is
ignored, numbers are compared by value, escapes are decoded, and array items
are aligned by content or by a key field. Hashing skips identical subtrees,
so the cost depends on how much changed rather than on document size, and
files of hundreds of megabytes stay responsive.

- **Semantic diff**: large integers stay exact (numbers are compared from
  their digits, never through floating point).
- **Arrays**: common prefix/suffix, Myers diff with a patience fallback,
  move detection, and matching by key (Field, Composite or FirstOf),
  including arrays that mix objects and scalars.
- **Inputs**: strict RFC 8259 parsing with precise diagnostics; UTF-8 and
  UTF-16 (with or without BOM). Files are streamed, parsed in 1 MiB steps in
  a Web Worker, and cancelled as soon as they are replaced.

### Architecture

```
Main thread (Preact UI, CodeMirror 6 editors, virtualized results)
        │  postMessage: inputs, options, row/ops requests
        ▼
Web Worker: input pump (File.stream(), transcoding, generations)
        │
        ▼
WASM engine (Rust, crates/core via crates/wasm)
  streaming tokenizer → tape with 128-bit xxh3 subtree hashes (×2 documents)
  resumable diff → ops → row model (pretty-printing, folds) · JSON Patch exporter
```

- One module worker owns the engine and both documents; the page never runs
  WebAssembly. Parsing, diffing and patch export run in steps, and the worker
  yields between steps so a newer input cancels a stale job.
- Every node's hash is computed bottom-up while parsing (objects
  order-independently), so equal subtrees are skipped without being visited
  and identical documents are detected from the root hashes alone.
- The results view never materializes the whole document: the worker formats
  only the rows the page asks for.

### Routes and static content

[How it works](https://jsonparity.com/how-it-works),
[FAQ](https://jsonparity.com/faq) and [Privacy](https://jsonparity.com/privacy)
are routes of the app (How it works in the navbar, all three in the footer,
the "JSON Parity" title back to the tool): moving between them and the tool
never loses inputs, options or results. Each route is also built as its own
HTML file with its full content, title and description, so crawlers and
readers without JavaScript get the same text.

### Privacy implementation

The WebAssembly engine is inlined into the worker bundle. The Content
Security Policy (`connect-src 'none'`) is sent both as a header and as a
`<meta>` tag.

No document data is stored: no `localStorage`, `IndexedDB` or service-worker
cache of inputs. Only diff options and UI preferences are stored, in
`localStorage`. The service worker (`web/src/sw.ts`, about 80 lines, no
framework) caches only the app's own files (pages, scripts, styles, manifest
and icons), fetching them from the same origin on the first visit and when a
new version is deployed; its own script runs under
`default-src 'none'; connect-src 'self'`. A new version waits until the user
chooses "Reload" in the update toast.

The end-to-end suite asserts the privacy promise: no requests after load,
none to any other origin during a session, no CSP violations, no cookies,
and a sentinel string typed into both inputs and run through format,
compare, export and copy never shows up in a request, `localStorage`,
`sessionStorage`, cookies, IndexedDB, Cache Storage, the title or the URL.
With the service worker active (Chromium), the suite checks that it fetched
exactly its precache list, that a whole session makes no requests from the
page or the worker, and that Cache Storage holds exactly the precache list
and no input.

## Performance

Measured on an Apple M4 Pro with the production build, in Chromium and WebKit
(worst of four runs):

| | Target | Measured |
|---|---|---|
| WASM parse + hash, 100 MiB minified JSON | ≥ 200 MB/s | 275 MB/s (Chromium), 302 MB/s (WebKit) |
| Diff of two 100 MB documents, 1% of values changed | < 2 s | 448 ms / 333 ms |
| Live diff of 1 MiB documents after a keystroke (excluding debounce) | < 50 ms | 29 ms / 35 ms |
| Identical 100 MB files → "Identical" banner | < 10 ms | 0.7 ms / 3 ms |
| Keystroke handling | ≤ 16 ms | 2.3 ms / 7 ms |
| WASM binary (wasm-opt, gzip) | ≤ 200 KB | 122 KB |
| Initial JS + WASM transfer, with the service worker (gzip) | ≤ 450 KB | 292 KB |
| Service worker `sw.js` (gzip) | ≤ 3 KB | 0.8 KB |
| `index.html` with its intro and footer (gzip) | ≤ 20 KB | 1.9 KB |

CI enforces the three size budgets (`scripts/check-wasm-size.sh`, `pnpm size`).

## Repository layout

| Path | Contents |
|---|---|
| `crates/core` | `jsonparity-core`: tokenizer, tape, hashing, diff, row model, JSON Patch (pure Rust); criterion benches in `benches/`, cargo-fuzz targets in `fuzz/` |
| `crates/wasm` | `jsonparity-wasm`: the wasm-bindgen facade the worker uses |
| `crates/fixtures-gen` | `jsonparity-fixtures`: seeded fixture generator for tests and benchmarks |
| `web/` | The site: Vite, TypeScript, Preact, CodeMirror 6 (`src/ui`, `src/state`, `src/worker`) |
| `web/index.html`, `web/how-it-works.html`, `web/faq.html`, `web/privacy.html` | The app's routes `/`, `/how-it-works`, `/faq`, `/privacy`: each loads the app and carries its route's content for crawlers and readers without JavaScript |
| `web/404.html` | The static not-found page (no JavaScript) |
| `web/content/` | Route content (`how-it-works`, `faq`, `privacy`), authored once: included into the route's HTML at build time and imported by the app; plus the shared head, header and footer snippets |
| `web/src/routes.ts`, `web/src/ui/RouteView.tsx` | Route metadata (titles, descriptions, canonical URLs; also used by the build) and the in-app router |
| `web/src/sw.ts`, `web/sw-plugin.ts` | The service worker and the Vite plugin that emits it as `/sw.js` with its precache list |
| `web/public/_headers`, `web/site-headers.ts` | Per-path response headers for Cloudflare Pages (CSP, HSTS, COOP/CORP, `/sw.js`, …) and their parser, used by `vite preview` and the tests |
| `web/public/{robots.txt,sitemap.xml,og.png}` | Crawling and the social card image |
| `web/public/{manifest.webmanifest,icons/}` | Web app manifest and icons (`pnpm og` regenerates `og.png` and the icons) |
| `web/e2e/` | Playwright end-to-end suite |
| `corpus/` | JSONTestSuite (vendored, MIT) and hand-written diff pairs |
| `scripts/` | WASM build, size budgets, benchmark data, `og.png` and icon renderer |
| `.github/workflows/`, `.github/dependabot.yml` | CI (with `cargo audit` and `pnpm audit`), nightly fuzzing, deployment; weekly grouped dependency updates |

## Prerequisites

| Tool | Version |
|---|---|
| Rust | 1.99.0 (pinned in `rust-toolchain.toml`; rustup installs it with the `wasm32-unknown-unknown` target, rustfmt and clippy) |
| wasm-bindgen-cli | 0.2.130, matching the pinned `wasm-bindgen` crate: `cargo install wasm-bindgen-cli --version 0.2.130` |
| binaryen (`wasm-opt`) | 134 |
| Node.js | current LTS (22 or later) |
| pnpm | 11 (the version in `web/package.json` `packageManager`; `corepack enable` provides it) |
| Rust nightly + cargo-fuzz | only for fuzzing: `rustup toolchain install nightly`, `cargo install cargo-fuzz` |

## Build, develop and test

```sh
# Rust
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# The WASM engine (writes web/src/generated/, git-ignored), then its size budget
./scripts/build-wasm.sh
./scripts/check-wasm-size.sh               # gzip ≤ 200 KB

# The site
cd web
pnpm install
pnpm dev                                   # http://localhost:5173
pnpm lint
pnpm typecheck
pnpm test                                  # Vitest, with the real WASM engine in Node
pnpm build                                 # production build in web/dist
pnpm size                                  # initial JS + WASM + sw.js gzip ≤ 450 KB (sw.js ≤ 3 KB); index.html gzip ≤ 20 KB
pnpm og                                    # re-render public/og.png (1200×630) and public/icons/ with Playwright
pnpm exec playwright install               # once
pnpm e2e                                   # Playwright: Chromium, Firefox, WebKit
pnpm e2e --project=chromium                # one engine
```

The end-to-end suite runs against the production build served by
`vite preview`, which sends each path the headers `web/public/_headers`
gives it and answers unknown paths with `404.html` (status 404), as
Cloudflare Pages does. Service workers are blocked except in
`e2e/offline.spec.ts` (Chromium).

### Benchmarks

```sh
cargo bench -p jsonparity-core             # criterion: parse and diff, every fixture family
./scripts/fetch-bench-data.sh              # optional: nativejson-benchmark files into bench-data/
```

The fixture generator can also be used directly:
`cargo run -p jsonparity-fixtures -- twitter 1 1048576 [--pretty] [--change-every=100]`.

### Fuzzing

```sh
cd crates/core
cargo +nightly fuzz run tokenize -- -max_total_time=60
cargo +nightly fuzz run diff -- -max_total_time=60
```

CI runs each target for 60 s; a nightly workflow runs them for 30 minutes.

## Deployment (Cloudflare Pages)

The site is static: `web/dist` after a build.

| Setting | Value |
|---|---|
| Build command | `./scripts/build-wasm.sh && cd web && pnpm install --frozen-lockfile && pnpm build` |
| Output directory | `web/dist` |
| Headers | `web/public/_headers`, copied to `dist/_headers`: CSP with `frame-ancestors 'none'` and `manifest-src 'self'`, `Strict-Transport-Security: max-age=31536000; includeSubDomains`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Permissions-Policy: interest-cohort=()`, `Cross-Origin-Opener-Policy` and `Cross-Origin-Resource-Policy: same-origin`; `/sw.js` detaches the page CSP (`! Content-Security-Policy`) for its own and is `no-cache`; `/og.png` is `Cross-Origin-Resource-Policy: cross-origin` so link previews can embed it |
| Not found | `dist/404.html`: Cloudflare Pages serves it with status 404 for unknown paths (no SPA fallback) |

Deployments run from GitHub Actions (`.github/workflows/deploy.yml`) rather
than Cloudflare's own build, because building the engine needs the Rust
toolchain, wasm-bindgen-cli and binaryen. After CI passes on a push to
`main`, the workflow builds the site from the engine CI produced and runs
`wrangler pages deploy web/dist --project-name=jsonparity --branch=main`
(a production deployment). A push to the branch `preview` deploys with
`--branch=preview` instead, a Cloudflare Pages preview at
`preview.jsonparity.pages.dev` (served with `X-Robots-Tag: noindex`), to
check a change such as the headers before it reaches `main`: CI calls the
same workflow as its last job, once every other job has passed. Only CI
that passed for a push to `main` or `preview` deploys; the Cloudflare
secrets are used only by the wrangler step.

### One-time setup

1. **Pages project.** In the Cloudflare dashboard, Workers & Pages → Create
   → Pages → *Direct Upload*, named `jsonparity`, production branch `main`
   (or `npx wrangler pages project create jsonparity --production-branch=main`).
2. **API token.** My Profile → API Tokens → Create Token, with the
   permission *Account → Cloudflare Pages → Edit*, limited to your account.
3. **GitHub secrets.** In the repository, Settings → Secrets and variables
   → Actions: add `CLOUDFLARE_API_TOKEN` (the token) and
   `CLOUDFLARE_ACCOUNT_ID` (shown in the dashboard sidebar). The next push to
   `main` deploys.
4. **Domain.** Add `jsonparity.com` to Cloudflare as a zone (Free plan; if
   it is registered elsewhere, point the registrar's nameservers at
   Cloudflare), set SSL/TLS mode to *Full (strict)*, then in the Pages
   project → Custom domains add `jsonparity.com` and `www.jsonparity.com`.
   Keep the Pages project a *Direct Upload* project: a Git connection would
   make Cloudflare build and deploy a second time.
5. **www → apex redirect (301).** Pages' `_redirects` file can't match on
   the host name, so this is a zone rule: Rules → Redirect Rules → Create
   rule, *When incoming requests match* `Hostname equals www.jsonparity.com`,
   *Then* dynamic redirect to the expression
   `concat("https://jsonparity.com", http.request.uri.path)`, status 301,
   preserve query string. (A Bulk Redirect from `www.jsonparity.com` to
   `https://jsonparity.com` with subpath matching and path suffix preserved
   works too.)
6. **HTTPS.** SSL/TLS → Edge Certificates: enable *Always Use HTTPS*. HSTS
   is already sent by `_headers` (`max-age=31536000; includeSubDomains`); add
   `preload` and submit to hstspreload.org only once every subdomain is
   HTTPS-only.

To check a deployment: `curl -sI https://jsonparity.com/` shows the headers
above, and `curl -sI https://www.jsonparity.com/` answers `301` with
`location: https://jsonparity.com/`.

## Search & analytics

The site runs no client-side analytics; usage comes from server-side
statistics only. One-time manual steps:

1. **Google Search Console:** add a *Domain* property for `jsonparity.com`
   and verify it with the DNS TXT record it gives, added in Cloudflare →
   DNS.
2. **Bing Webmaster Tools:** import the site from Search Console.
3. **Sitemap:** submit `https://jsonparity.com/sitemap.xml` in both.
4. **Traffic:** use the zone's Analytics → Traffic view in Cloudflare
   (aggregate, from request logs; nothing runs in the page).
5. **Keep off** (they inject scripts or cookies, breaking the CSP or the
   no-cookie promise): Pages Web Analytics (the beacon), Rocket Loader,
   Email Address Obfuscation, Bot Fight Mode, and Zaraz.

## License

MIT, see [LICENSE](LICENSE). `corpus/JSONTestSuite` is MIT-licensed by its
authors; see its LICENSE.
