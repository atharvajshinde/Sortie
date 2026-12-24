#!/usr/bin/env bash
# Collects the website into a folder that any web server can serve.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${1:-target/site}"
mkdir -p "$out"
cp -r website/* "$out/"
cp docs/media/{hero,potato,high,stand}_light.jpg "$out/media/"
cp packaging/io.github.atharvajshinde.Sortie.svg "$out/icon.svg"
echo "Website in $out"
