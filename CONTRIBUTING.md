# Contributing to JSON Parity

Thanks for your interest in JSON Parity. Bug reports, ideas, documentation
fixes and code are all welcome.

## Reporting bugs and asking for features

Open an [issue](https://github.com/geetchoubey/jsonparity/issues/new). For a
bug, include:

- the browser and its version, and the operating system;
- what you did, what you expected, and what happened instead;
- a small example that shows the problem. JSON Parity runs entirely in your
  browser, but an issue is public, so please remove anything private from
  the example before you paste it.

For a feature idea, describe the problem you are trying to solve before the
solution. Larger changes are easier to agree on in an issue before anyone
writes code.

## Security issues

Please don't report security problems in a public issue. Use GitHub's
private reporting instead: the repository's **Security** tab, then **Report
a vulnerability**.

## Development setup

[BUILDING.md](BUILDING.md) describes the toolchain (Rust, wasm-bindgen,
Node.js and pnpm), the repository layout, the build and the test commands.

## Before you open a pull request

Run the checks for the part of the codebase you changed:

```sh
# Rust engine (crates/)
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Site (web/), after ./scripts/build-wasm.sh
cd web
pnpm lint
pnpm typecheck
pnpm test
pnpm e2e                      # end-to-end suite (Playwright)
```

Continuous integration runs these checks on every pull request. A change
that alters how documents are compared should come with a case in
`corpus/pairs/` (see [corpus/README.md](corpus/README.md)), and a change to
the results view should keep its row snapshots up to date.

## Principles

JSON Parity is built around a few promises. Please keep them in mind:

- **Privacy.** Documents never leave the browser. Don't add network requests,
  analytics, cookies, third-party scripts or web fonts, and don't store
  document contents anywhere, including the URL, `localStorage` or the
  service worker's cache. The page's Content Security Policy
  (`connect-src 'none'`) enforces this, and the end-to-end suite checks it.
- **Correct comparison.** Equal meaning means no difference: key order,
  number formatting and string escapes don't count, and big integers stay
  exact. Changes to these rules need tests that show the new behavior.
- **Small dependencies.** Please discuss any new runtime dependency in an
  issue first. The engine is pure Rust with few dependencies, and the site's
  initial download has a size budget that CI enforces.

## Pull requests

- Keep each pull request focused on one change, and explain the reason for it
  in the description.
- Write commit messages in the form `type(scope): summary`, as in
  `fix(core): ...` or `feat(web): ...`. The types used are `feat`, `fix`,
  `docs`, `refactor`, `test`, `build` and `chore`.
- Update the documentation (README, BUILDING.md or the in-app help pages in
  `web/content/`) when behaviour that users or contributors rely on changes.
- Tests and checks should pass before review.

## License

JSON Parity is released under the MIT License (see [LICENSE](LICENSE)).
By contributing, you agree that your contribution is released under the same
license. Vendored third-party material, such as `corpus/JSONTestSuite`, keeps
its own licence.
