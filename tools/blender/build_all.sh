#!/usr/bin/env bash
set -euo pipefail

# Builds the exteriors and cockpits of the three jets in Blender 5 and bakes them into data/aircraft/.
#
# First download the three CC0 models by mgg8 (links in assets/CREDITS.md) into assets/raw/<id>/mgg8/source/, and:
#   cargo build --release -p sortie-tools

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
RAW=assets/raw
PARTS="$RAW/shared"
script() { blender --background --python-exit-code 3 --python "tools/blender/$1" -- "${@:2}"; }

python3 tools/blender/fetch_assets.py

for id in f16c f15c fa18c; do
  echo "=== $id ==="
  out="assets/prepared/$id"
  source="$RAW/$id/mgg8/source"
  mkdir -p "$out"
  if [[ "$id" == f16c ]]; then
    script cockpit_f16c.py --out-dir "$out" --tier both
    script pilot_f16c.py --out-dir "$out" --tier both
    cp "$out"/f16c_pilot_{high,potato}.glb data/aircraft/f16c/
  else
    script preprocess_cockpit.py --aircraft "$id" --out-dir "$out" --tier both \
      --seat "$PARTS/ejection_seat_lm.glb" --stick "$PARTS/stick_pquijano.glb" \
      --throttle "$PARTS/throttle_fa18.glb" --avionics "$PARTS/avionics_tonywony.glb"
  fi
  for tier in high potato; do
    target/release/sortie-tools bake "$out/${id}_cockpit_$tier.glb" --id "$id" --out "data/aircraft/$id" --tier "$tier" --cockpit
  done

  # The exteriors borrow the F-16C's baked cockpit, so it comes first.
  if [[ "$id" == f16c ]]; then
    script f16c_external.py --input "$source/general-dynamics-f-16-fighting-falcon.glb" \
      --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir "$out"
  else
    # Blender cannot read the compression of these two downloads.
    download=("$source"/mcdonnell-douglas-*.glb)
    python3 tools/blender/unpack_glb.py "${download[0]}" "$source/unpacked.glb"
    script twin_jets_external.py --jet "$id" --input "$source/unpacked.glb" \
      --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir "$out"
  fi
  for tier in high potato; do
    target/release/sortie-tools bake "$out/${id}_${tier}_master.glb" --id "$id" --out "data/aircraft/$id" --tier "$tier"
    target/release/sortie-tools jet-views --check-lods --aircraft "$id" --tier "$tier"
  done
done
