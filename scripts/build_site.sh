#!/usr/bin/env bash
# Collects the website into a folder that any web server can serve.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-target/site}"
mkdir -p "$out/media" "$out/fonts"
cp website/* "$out/"
cp docs/media/*.jpg "$out/media/"
cp packaging/io.github.atharvajshinde.Sortie.svg "$out/icon.svg"
cp data/fonts/src/B612-*.ttf data/fonts/src/OFL-B612.txt "$out/fonts/"
echo "Website in $out"
