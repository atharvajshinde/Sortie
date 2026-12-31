#!/usr/bin/env bash
# Copies a finished build into an installation folder. Every package uses this.
# Usage: packaging/install.sh <folder with the programs> <prefix, such as /tmp/stage/usr>
set -euo pipefail
[[ $# -eq 2 ]] || { echo "usage: install.sh <programs> <prefix>" >&2; exit 2; }
root=$(dirname "$(dirname "$(readlink -f "$0")")")
programs=$1 prefix=$2
id=io.github.atharvajshinde.Sortie

install -Dm755 -t "$prefix/bin" "$programs/sortie" "$programs/sortie-server"
mkdir -p "$prefix/share/sortie"
cp -r --no-preserve=mode,ownership "$root/data/." "$prefix/share/sortie/"
install -Dm644 -t "$prefix/share/applications" "$root/packaging/$id.desktop"
install -Dm644 -t "$prefix/share/metainfo" "$root/packaging/$id.metainfo.xml"
install -Dm644 -t "$prefix/share/icons/hicolor/scalable/apps" "$root/packaging/$id.svg"
install -Dm644 -t "$prefix/share/licenses/sortie" \
    "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$root/NOTICE" "$root/assets/CREDITS.md"
python3 "$root/packaging/third_party.py" > "$prefix/share/licenses/sortie/THIRD-PARTY.txt"
