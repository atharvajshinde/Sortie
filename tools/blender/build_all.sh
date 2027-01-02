#!/usr/bin/env bash
set -euo pipefail

# Builds the exteriors and cockpits of the seven jets in Blender 5 and bakes them into data/aircraft/.
#
# First download the six CC0 models by mgg8 (links in assets/CREDITS.md) into assets/raw/<id>/mgg8/source/, and:
#   cargo build --release -p sortie-tools

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
RAW=assets/raw
script() { blender --background --python-exit-code 3 --python "tools/blender/$1" -- "${@:2}"; }

python3 tools/blender/fetch_assets.py

script ships.py --out data/ships/ships.glb

for id in f16c f15c fa18c f22a f35a tejas xf15; do
  echo "=== $id ==="
  out="assets/prepared/$id"
  source="$RAW/$id/mgg8/source"
  # The fictional XF-15 is a reworked F-15C and starts from the same download, unpacked before it.
  [[ "$id" == xf15 ]] && source="$RAW/f15c/mgg8/source"
  mkdir -p "$out"
  if [[ "$id" == f16c ]]; then
    script cockpit_f16c.py --out-dir "$out" --tier both
  elif [[ "$id" == f22a || "$id" == f35a ]]; then
    script cockpit_stealth.py --jet "$id" --out-dir "$out" --tier both
  elif [[ "$id" == tejas ]]; then
    script cockpit_tejas.py --out-dir "$out" --tier both
  else
    script cockpit_twins.py --jet "$id" --out-dir "$out" --tier both
  fi
  script pilot_f16c.py --jet "$id" --out-dir "$out" --tier both
  cp "$out/${id}"_pilot_{high,potato}.glb "$out/cockpit_controls.ron" "data/aircraft/$id/"
  for tier in high potato; do
    target/release/sortie-tools bake "$out/${id}_cockpit_$tier.glb" --id "$id" --out "data/aircraft/$id" --tier "$tier" --cockpit --lod0 130000
  done

  # The exteriors borrow the F-16C's baked cockpit, so it comes first. The Tejas shows its own.
  if [[ "$id" == f16c ]]; then
    script f16c_external.py --input "$source/general-dynamics-f-16-fighting-falcon.glb" \
      --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir "$out"
  elif [[ "$id" == xf15 ]]; then
    # It paints its four liveries itself, because each is a whole scheme and not a coat over the first.
    script altair_external.py --input "$source/unpacked.glb" \
      --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir "$out" --liveries "data/aircraft/$id/liveries"
  elif [[ "$id" == tejas ]]; then
    python3 tools/blender/unpack_glb.py "$source/hal-tejas.glb" "$source/unpacked.glb"
    script tejas_external.py --input "$source/unpacked.glb" \
      --cockpit data/aircraft/tejas/tejas_cockpit_potato.glb --out-dir "$out"
  else
    # Blender cannot read the compression of these four downloads.
    exterior=twin_jets_external.py
    download=("$source"/mcdonnell-douglas-*.glb)
    if [[ "$id" == f22a || "$id" == f35a ]]; then
      exterior=stealth_jets_external.py
      download=("$source"/lockheed-martin-*.glb)
    fi
    python3 tools/blender/unpack_glb.py "${download[0]}" "$source/unpacked.glb"
    script "$exterior" --jet "$id" --input "$source/unpacked.glb" \
      --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir "$out"
  fi
  for tier in high potato; do
    target/release/sortie-tools bake "$out/${id}_${tier}_master.glb" --id "$id" --out "data/aircraft/$id" --tier "$tier"
    target/release/sortie-tools jet-views --check-lods --aircraft "$id" --tier "$tier"
  done

  # The liveries are painted over the finished pictures of the exterior.
  [[ "$id" == xf15 ]] || python3 tools/blender/liveries.py --jet "$id"
done
