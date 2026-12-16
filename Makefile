# Convenience targets for the scripts and checks described in BUILDING.md
# and CONTRIBUTING.md. Run `make help` for the list.
#
# Compatible with GNU Make 3.81 (the version macOS ships).

SHELL := /bin/bash
.DEFAULT_GOAL := help

WEB := web
PNPM ?= pnpm

.PHONY: help
help: ## Show this list of targets
	@grep -E '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | \
	  awk 'BEGIN {FS = ":.*## "} {printf "  \033[36m%-16s\033[0m %s\n", $$1, $$2}'

# ---- Engine (Rust / WebAssembly) ------------------------------------------

.PHONY: wasm
wasm: ## Build the WASM engine into web/src/generated (scripts/build-wasm.sh)
	./scripts/build-wasm.sh

.PHONY: wasm-size
wasm-size: ## Check the WASM size budget (scripts/check-wasm-size.sh; run after wasm)
	./scripts/check-wasm-size.sh

.PHONY: fmt
fmt: ## Format the Rust code (cargo fmt --all)
	cargo fmt --all

.PHONY: fmt-check
fmt-check: ## Check Rust formatting without changing files
	cargo fmt --all --check

.PHONY: clippy
clippy: ## Run clippy with warnings as errors
	cargo clippy --workspace --all-targets -- -D warnings

.PHONY: test-rust
test-rust: ## Run the Rust test suite
	cargo test --workspace

.PHONY: bench
bench: ## Run the criterion benchmarks (cargo bench -p jsonparity-core)
	cargo bench -p jsonparity-core

.PHONY: bench-data
bench-data: ## Download the optional benchmark data into bench-data/ (scripts/fetch-bench-data.sh)
	./scripts/fetch-bench-data.sh

.PHONY: fuzz-tokenize
fuzz-tokenize: ## Fuzz the tokenizer for 60 s (needs nightly + cargo-fuzz)
	cd crates/core && cargo +nightly fuzz run tokenize -- -max_total_time=60

.PHONY: fuzz-diff
fuzz-diff: ## Fuzz the diff for 60 s (needs nightly + cargo-fuzz)
	cd crates/core && cargo +nightly fuzz run diff -- -max_total_time=60

# ---- Site (web/) -----------------------------------------------------------

.PHONY: install
install: ## Install web dependencies (pnpm install)
	cd $(WEB) && $(PNPM) install

.PHONY: dev
dev: ## Start the Vite dev server on http://localhost:5173
	cd $(WEB) && $(PNPM) dev

.PHONY: build
build: ## Production build into web/dist (pnpm build)
	cd $(WEB) && $(PNPM) build

.PHONY: lint
lint: ## Lint the site (pnpm lint)
	cd $(WEB) && $(PNPM) lint

.PHONY: typecheck
typecheck: ## Type-check the site (pnpm typecheck)
	cd $(WEB) && $(PNPM) typecheck

.PHONY: test-web
test-web: ## Run the Vitest suite (pnpm test)
	cd $(WEB) && $(PNPM) test

.PHONY: e2e
e2e: ## Run the Playwright end-to-end suite (pnpm e2e)
	cd $(WEB) && $(PNPM) e2e

.PHONY: e2e-install
e2e-install: ## Install the Playwright browsers (pnpm exec playwright install)
	cd $(WEB) && $(PNPM) exec playwright install

.PHONY: size
size: ## Check the initial download budget on web/dist (scripts/check-bundle-size.sh; run after build)
	./scripts/check-bundle-size.sh

.PHONY: og
og: ## Re-render public/og.png and the icons with Playwright (pnpm og)
	cd $(WEB) && $(PNPM) og

# ---- Combined -------------------------------------------------------------

.PHONY: check-rust
check-rust: fmt-check clippy test-rust ## Rust checks: fmt, clippy, tests

.PHONY: check-web
check-web: wasm lint typecheck test-web ## Site checks: lint, typecheck, unit tests (builds the engine first)

.PHONY: check
check: check-rust wasm check-web e2e ## Every CI check, in order (builds the engine first)

.PHONY: release
release: wasm wasm-size build size ## Build the engine and site, then check both size budgets

.PHONY: clean
clean: ## Remove the generated engine, the site build and test output
	rm -rf web/src/generated web/dist web/test-results web/playwright-report web/bench-results
