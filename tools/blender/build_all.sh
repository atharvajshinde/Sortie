#!/usr/bin/env bash
set -euo pipefail

# End-to-end offline Blender 5.x asset build for Sortie's three hero fighters
# (F-16C, F-15C, F/A-18C): external LOD0-LOD3 + 3D cockpits + budget check + gallery.

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

python3 tools/blender/fetch_assets.py

declare -A SOURCES=(
  [f16c]="assets/raw/f16c/source_manilov_f16.glb"
  [f15c]="assets/raw/f15c/source_manilov_f15.glb"
  [fa18c]="assets/raw/fa18c/source_manilov_f18.glb"
)

for id in f16c f15c fa18c; do
  echo "=== Building $id external + cockpit ==="
  blender --background --python tools/blender/preprocess_aircraft.py -- \
    --input "${SOURCES[$id]}" \
    --spec tools/blender/aircraft_specs.json \
    --aircraft "$id" \
    --out-dir "assets/prepared/$id" \
    --tier both --split-surfaces --generate-preview-lods

  if [[ "$id" == f16c ]]; then
    # The F-16C cockpit is modelled by script and uses no downloaded parts.
    blender --background --python-exit-code 3 --python tools/blender/cockpit_f16c.py -- \
      --out-dir "assets/prepared/$id" --tier both
    blender --background --python-exit-code 3 --python tools/blender/pilot_f16c.py -- \
      --out-dir "assets/prepared/$id" --tier both
  else
    blender --background --python tools/blender/preprocess_cockpit.py -- \
      --aircraft "$id" \
      --seat assets/raw/shared/ejection_seat_lm.glb \
      --stick assets/raw/shared/stick_pquijano.glb \
      --throttle assets/raw/shared/throttle_fa18.glb \
      --avionics assets/raw/shared/avionics_tonywony.glb \
      --out-dir "assets/prepared/$id" \
      --tier both
  fi

  python3 tools/blender/verify_glb_budget.py \
    --spec tools/blender/aircraft_specs.json \
    --aircraft "$id" \
    --dir "assets/prepared/$id"

  blender --background --python tools/blender/render_turntable.py -- \
    --input "assets/prepared/$id/${id}_high_lod0.glb" \
    --out "docs/aircraft-gallery/${id}_high_lod0.png" \
    --label "${id^^} High LOD0 (manilov.ap, CC-BY 4.0)"

  blender --background --python tools/blender/render_turntable.py -- \
    --input "assets/prepared/$id/${id}_potato_lod1.glb" \
    --out "docs/aircraft-gallery/${id}_potato_lod1.png" \
    --label "${id^^} Potato LOD1 (manilov.ap, CC-BY 4.0)"

  blender --background --python tools/blender/render_turntable.py -- \
    --mode cockpit \
    --input "assets/prepared/$id/${id}_cockpit_high.glb" \
    --out "docs/aircraft-gallery/${id}_cockpit_high.png" \
    --label "${id^^} 3D Cockpit High (CC-BY 4.0)"
done
