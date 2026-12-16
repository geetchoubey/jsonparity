#!/usr/bin/env bash
# Downloads the nativejson-benchmark files used by the native (criterion)
# benchmarks into bench-data/ (git-ignored, never vendored). SPEC §20.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
dest="$root/bench-data"
base="https://raw.githubusercontent.com/miloyip/nativejson-benchmark/master/data"

mkdir -p "$dest"
for name in twitter.json citm_catalog.json canada.json; do
  if [[ -s "$dest/$name" ]]; then
    echo "have $name"
    continue
  fi
  echo "fetching $name"
  curl --fail --silent --show-error --location "$base/$name" --output "$dest/$name.tmp"
  mv "$dest/$name.tmp" "$dest/$name"
done
ls -l "$dest"
