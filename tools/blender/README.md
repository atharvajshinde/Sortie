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
  - `<id>_cockpit_<tier>.glb` (first-person only): High ≤ 120k tris, Potato ≤ 35k, `≤ 6` materials,
    `2048²` High / `1024²` Potato, separated pivots (`stick`, `throttle`,
    `pedals`, `canopy`), clean `[0, 1]²` UV-mapped display quads (`hud_combiner`,
    `mfd_L`, `mfd_R`, `rwr`, `ded`), and `eye_point_cockpit` empty.

## The jets' exteriors

`f16c_external.py` and `twin_jets_external.py` build the three exteriors that ship, from the CC0 models by mgg8 listed in
`assets/CREDITS.md`. Those files are downloaded by hand into `assets/raw/<id>/mgg8/source/`. Textures are painted by
`f16c_paint.py` and `twin_jets_paint.py`. `build_all.sh` runs everything and bakes the result into `data/aircraft/`.

`preprocess_aircraft.py` is the older way, for finished models from elsewhere. No shipped jet uses it now.

## Scripts

```bash
# 1. Preprocess external airframe (both High & Potato tiers + preview LODs)
blender --background --python tools/blender/preprocess_aircraft.py -- \
  --input assets/raw/f16c/source.glb \
  --spec tools/blender/aircraft_specs.json \
  --aircraft f16c \
  --out-dir assets/prepared/f16c \
  --tier both --split-surfaces --generate-preview-lods

# 2. Validate glTF contract, scale, empties & 16-aircraft Potato budget
python3 tools/blender/verify_glb_budget.py \
  --spec tools/blender/aircraft_specs.json \
  --aircraft f16c \
  --dir assets/prepared/f16c

# 3. Render 4-view visual inspection contact sheets into docs/aircraft-gallery/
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

## F-16C cockpit (`cockpit_f16c.py`)

The F-16C cockpit is modelled entirely by script, with helpers in
`cockpit_kit.py`. It needs no input files.

```bash
# Full build, both tiers. Add --preview for a 20 s low-quality build.
blender --background --python tools/blender/cockpit_f16c.py -- \
  --out-dir assets/prepared/f16c --tier both
for t in high potato; do
  ./target/release/sortie-tools bake assets/prepared/f16c/f16c_cockpit_$t.glb \
    --id f16c --out data/aircraft/f16c --tier $t --cockpit --lod0 130000
  ./target/release/sortie-tools validate-model \
    data/aircraft/f16c/f16c_cockpit_$t.glb --tier $t --cockpit
done
# Look at it: six directions, optionally with a test picture on the displays.
SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1 \
  ./target/release/sortie-tools cockpit-views --tier high --test-picture --out .scratch/views
```

- `--lod0 130000` keeps `bake` from simplifying the mesh.
- Dial scales and lamp cells in the script must match
  `crates/sortie-render/src/cockpit_dials.rs` and `cockpit_displays.rs`.

## F-15C and F/A-18C cockpits (`cockpit_twins.py`)

Built from the F-16C cockpit's parts, with their own panels, centre stick, two throttles and windscreen bow. The commands
are the same, with `--jet f15c` or `--jet fa18c` for the script and that jet's name everywhere else. A full build takes
4 to 5 minutes for High and 2 to 3 for Potato. `cockpit-views` takes `--aircraft`.

## F-22A and F-35A cockpits (`cockpit_stealth.py`)

From the same parts, with `--jet f22a` or `--jet f35a`. Both have the side stick. The F-35A has no HUD glass: its
`hud_combiner` is an invisible pane (alpha below 0.01, which the game does not draw) that bounds the helmet's symbols.

## F-16C exterior (`f16c_external.py`)

Extract mgg8's model (link in `assets/CREDITS.md`) to `assets/raw/f16c/mgg8/`. `--preview` halves the textures.

```bash
python tools/blender/f16c_external.py \
  --input assets/raw/f16c/mgg8/source/general-dynamics-f-16-fighting-falcon.glb \
  --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir assets/prepared/f16c
for t in high potato; do
  ./target/release/sortie-tools bake assets/prepared/f16c/f16c_${t}_master.glb \
    --id f16c --out data/aircraft/f16c --tier $t
done
./target/release/sortie-tools jet-views gear-half:nose-gear deflect-plus:wing
```

`airframe_kit.py` holds the mesh, UV and glTF helpers and `f16c_paint.py` the textures.

The script also writes `f16c_<tier>_master_lod{1,2,3}.glb`; `bake` uses them instead of simplifying the mesh itself.
Check that they still look like the full model (also run by `just test`):

```bash
SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1 \
  ./target/release/sortie-tools jet-views --check-lods --size 640x360 --tier high
```

## F-22A and F-35A exteriors (`stealth_jets_external.py`)

Shares the helpers of `twin_jets_external.py`; `stealth_jets_paint.py` holds the colours and markings. The links to the two
source models are in `assets/CREDITS.md`. Unpack them first, as `build_all.sh` does.

- Weapon bay doors are `bay_{side,main}_{in,out}_{L,R}`, each with an `_alt` node in the open pose. The F-35A has no side bays.
- The F-22A's nozzle flaps turn with the thrust. The empty `nozzle_half_size` tells the game to draw a flat flame.
- `jet-views` has the poses `bays-open` and `vector-up`.

## The pilot's body (`pilot_f16c.py`)

Makes the body you see in the cockpit (D-320, D-443), with `--jet` and the jet's id. Run `fetch_assets.py` first: the hands need the MakeHuman files.

```sh
blender --background --python-exit-code 3 --python tools/blender/pilot_f16c.py -- \
  --jet f16c --out-dir assets/prepared/f16c --tier both
cp assets/prepared/f16c/f16c_pilot_{high,potato}.glb data/aircraft/f16c/
```
