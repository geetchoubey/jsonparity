#!/usr/bin/env bash
# Initial transfer budget (SPEC §20): all JS of the production build (the
# page bundle, the worker with the inlined WASM and the service worker
# sw.js), gzipped, must be at most 450 KB (450,000 bytes), with sw.js alone
# at most 3 KB (3,000 bytes); index.html, with its static content, at most
# 20 KB (20,000 bytes) gzipped. Run after `pnpm build` in web/.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
dist="${1:-$root/web/dist}"
budget=450000

sw_budget=3000
sw=$(gzip -9 -c "$dist/sw.js" | wc -c | tr -d ' ')
echo "sw.js: ${sw} bytes gzip -9 (budget ${sw_budget})"
if [ "$sw" -gt "$sw_budget" ]; then
  echo "error: sw.js gzip size ${sw} exceeds the ${sw_budget}-byte budget" >&2
  exit 1
fi

total=$sw
for f in "$dist"/assets/*.js; do
  gz=$(gzip -9 -c "$f" | wc -c | tr -d ' ')
  echo "$(basename "$f"): ${gz} bytes gzip -9"
  total=$((total + gz))
done
echo "Total initial JS + WASM (with sw.js): ${total} bytes gzip -9 (budget ${budget})"
if [ "$total" -gt "$budget" ]; then
  echo "error: initial JS + WASM gzip size ${total} exceeds the ${budget}-byte budget" >&2
  exit 1
fi

html_budget=20000
html=$(gzip -9 -c "$dist/index.html" | wc -c | tr -d ' ')
echo "index.html: ${html} bytes gzip -9 (budget ${html_budget})"
if [ "$html" -gt "$html_budget" ]; then
  echo "error: index.html gzip size ${html} exceeds the ${html_budget}-byte budget" >&2
  exit 1
fi
