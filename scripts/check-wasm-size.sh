#!/usr/bin/env bash
# WASM size budget (SPEC §20): the optimized binary, gzipped, must be
# at most 200 KB (200,000 bytes). Run after scripts/build-wasm.sh.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
wasm="${1:-$root/web/src/generated/jsonparity_wasm_bg.wasm}"
budget=200000

raw=$(wc -c < "$wasm" | tr -d ' ')
gz=$(gzip -9 -c "$wasm" | wc -c | tr -d ' ')
echo "WASM: ${raw} bytes raw, ${gz} bytes gzip -9 (budget ${budget})"
if [ "$gz" -gt "$budget" ]; then
  echo "error: WASM gzip size ${gz} exceeds the ${budget}-byte budget" >&2
  exit 1
fi
