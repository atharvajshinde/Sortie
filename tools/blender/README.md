# Sortie Offline 3D Asset Preprocessing Pipeline (`tools/blender/`)

Headless Blender 5.x pipeline for normalizing, rigging, material-consolidating,
and validating sourced **CC0 / CC-BY** aircraft and cockpit models
(`PLAN.md §6.1–6.3`, `docs/decisions.md` D-052).

## Coordinate & Hierarchy Contract (glTF 2.0)

- **Axes:** `+Z` forward (nose), `+Y` up (dorsal), `+X` port (left wing), right-handed.
- **Scale & Origin:** Real-world metres; origin `(0, 0, 0)` at aircraft CG (`cg` empty).
- **Split outputs per aircraft:**
  - `<id>_<tier>_lod{0,1,2,3}.glb` (external airframe): heavy cockpit interior
    stripped to a lightweight proxy tub + pilot silhouette behind tinted canopy
    glass; `≤ 4` materials/draw calls on Potato; `1024²` Potato / `2048²` High
    textures; LOD targets ~25–40k / 8k / 2k / 400 tris.
  - `<id>_cockpit_<tier>.glb` (first-person only): 30–60k tris, `≤ 6` draw calls,
    `2048²` High / `1024²` Potato, separated pivots (`stick`, `throttle`,
    `pedals`, `canopy`), clean `[0, 1]²` UV-mapped display quads (`hud_combiner`,
    `mfd_L`, `mfd_R`, `rwr`, `ded`), and `eye_point_cockpit` empty.

## Scripts

```bash
# 1. Preprocess external airframe (both High & Potato tiers + preview LODs)
blender --background --python tools/blender/preprocess_aircraft.py -- \
  --input assets/raw/f16c/source.glb \
  --spec tools/blender/aircraft_specs.json \
  --aircraft f16c \
  --out-dir assets/prepared/f16c \
  --tier both --split-surfaces --generate-preview-lods

# 2. Preprocess 3D first-person cockpit
blender --background --python tools/blender/preprocess_cockpit.py -- \
  --input assets/raw/f16c/cockpit_source.glb \
  --aircraft f16c \
  --out-dir assets/prepared/f16c \
  --seat assets/raw/shared/ejection_seat.glb \
  --throttle assets/raw/shared/throttle.glb \
  --tier both

# 3. Validate glTF contract, scale, empties & 16-aircraft Potato budget
python3 tools/blender/verify_glb_budget.py \
  --spec tools/blender/aircraft_specs.json \
  --aircraft f16c \
  --dir assets/prepared/f16c

# 4. Render 4-view visual inspection contact sheets into docs/aircraft-gallery/
blender --background --python tools/blender/render_turntable.py -- \
  --input assets/prepared/f16c/f16c_high_lod0.glb \
  --out docs/aircraft-gallery/f16c_lod0.png

blender --background --python tools/blender/render_turntable.py -- \
  --mode cockpit \
  --input assets/prepared/f16c/f16c_cockpit_high.glb \
  --out docs/aircraft-gallery/f16c_cockpit.png
```

Note: `sortie-tools bake` (Rust + `meshopt`) consumes the normalized master
`.glb` files to apply vertex-cache, overdraw, and vertex-fetch optimization plus
seam-preserving `meshopt` LOD simplification and content-hash bundling.
