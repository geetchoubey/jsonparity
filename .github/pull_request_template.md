## What and why

<!-- One focused change. Say what it does and why it is needed. Link the issue if there is one. -->

## Type

PR title follows `type(scope): summary`, for example `fix(core): ...` or `feat(web): ...`.

- [ ] `feat`
- [ ] `fix`
- [ ] `docs`
- [ ] `refactor`
- [ ] `test`
- [ ] `build`
- [ ] `chore`

## Checks run

Run the checks for the part of the codebase you changed.

Rust engine (`crates/`):

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`

Site (`web/`), after `./scripts/build-wasm.sh`:

- [ ] `pnpm lint`
- [ ] `pnpm typecheck`
- [ ] `pnpm test`
- [ ] `pnpm e2e`

## Privacy and principles

- [ ] No new network requests, analytics, cookies, third-party scripts or web fonts
- [ ] No document contents stored (URL, `localStorage`, service worker cache)
- [ ] Equal meaning still means no difference (key order, number formatting and string escapes do not count)
- [ ] Any new runtime dependency was discussed in an issue first

## Conditional

- [ ] This changes how documents are compared: a case was added in `corpus/pairs/` (see [corpus/README.md](../corpus/README.md))
- [ ] This changes the results view: row snapshots are updated
- [ ] User- or contributor-facing behaviour changed: README, BUILDING.md or `web/content/` is updated

## Release

PRs go to `preview` first. `main` is updated only by a PR from `preview`.
