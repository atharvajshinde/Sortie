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
    textures; LOD targets 8k / 2k / 400 tris. LOD0 has at most 40k on Potato and no limit on High.
  - `<id>_cockpit_<tier>.glb` (first-person only): High ≤ 120k tris, Potato ≤ 35k, `≤ 6` materials,
    `2048²` High / `1024²` Potato, separated pivots (`stick`, `throttle`,
    `pedals`, `canopy`), clean `[0, 1]²` UV-mapped display quads (`hud_combiner`,
    `mfd_L`, `mfd_R`, `rwr`, `ded`), `eye_point_cockpit` empty, and one `ctl_` node for each control (see below).

## The jets' exteriors

`f16c_external.py` and `twin_jets_external.py` build the three exteriors that ship, from the CC0 models by mgg8 listed in
`assets/CREDITS.md`. Those files are downloaded by hand into `assets/raw/<id>/mgg8/source/`. Textures are painted by
`f16c_paint.py` and `twin_jets_paint.py`. `build_all.sh` runs everything and bakes the result into `data/aircraft/`.

`preprocess_aircraft.py` is the older way, for finished models from elsewhere. No shipped jet uses it now.

## The ejection

`escape.py` builds the pilot, the seat, the survival kit, the raft and the life preserver into `data/escape/`, with `escape_gear.py` for the
shapes, `escape_models.py` for the helmet and the seat, and `escape_paint.py` for the pictures. Helmet and seat are models from Sketchfab
(links in `assets/CREDITS.md`): download both as `.glb` by hand to `assets/raw/escape/helmet.glb` and `seat.glb` first. It uses the pipeline of `people.py` and the same CC0 body. The parachute is not a model: the
game works out its cloth (`crates/sortie-render/src/jumper/cloth.rs`). `sortie-tools escape-views` shows the result in every phase.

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
  cp assets/prepared/f16c/cockpit_controls.ron data/aircraft/f16c/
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

## Cockpit controls (`cockpit_controls.py`)

Each cockpit script also writes `cockpit_controls.ron`, the list of every switch, knob, button and lever a hand can move
(D-620 to D-626). Copy it to `data/aircraft/<id>/` together with the models; `build_all.sh` does. The comment at the top
of the file explains the fields and says where that jet differs from the real one. The file is the same for both tiers.

- `--controls-only` writes just this list, in about 10 seconds, without baking.
- A switch is named where it is placed: `s.toggle(x, y, "PARK@parking_brake", ...)` prints `PARK` and makes the node
  `ctl_parking_brake`. Without `@` it becomes the next `ctl_ns_<number>`. Adding one in the middle therefore renumbers
  those after it.
- `Sub.toggle`, `guarded`, `knob`, `button`, `rocker`, `lever`, `cutoff` and `lamp_button` in `cockpit_f16c.py` make the
  moving kinds, for all five jets. The stops of the simulated ones are in `STOPS`.
- The model is exported at the first stop of every control. Shadows are baked with levers and covers held clear of the panel,
  so that no shadow stays behind when they move.
- `validate-model --cockpit` reads the list beside the model and compares the two. So does a test in `sortie-assets`
  (`cargo test -p sortie-assets cockpit_controls`).

```bash
# Look at them from close by, all at their second stop (0 is at rest, 1 the second, 2 the third if there is one).
SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1 \
  ./target/release/sortie-tools cockpit-views --aircraft f16c --tier high --controls 1 --out .scratch/controls
```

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

## Nozzles that move (`moving_nozzles.py`)

`twin_jets_external.py` calls it for the F-15C and the F/A-18C.

- Each petal is a node, `nozzle_petal_{L,R}_<k>`, exported narrow, with an `_alt` node in the wide pose. The F-15C has 15
  on each side and the F/A-18C 12, as their engines do. The radii at both ends are estimates.
- The petals move on every level of detail. The two farthest models have two triangles for each.
- The empty `nozzle_exit_radii` holds the narrow radius in x and the wide one in y, metres. The game sizes the flame by it.
- A jet may have 72 moving parts in all (`MAX_BONES`), and the F-15C uses 67.
- `jet-views` shows them in the poses `clean` (narrow), `nozzle-open`, `afterburner` and `one-engine`.

## F-22A and F-35A exteriors (`stealth_jets_external.py`)

Shares the helpers of `twin_jets_external.py`; `stealth_jets_paint.py` holds the colours and markings. The links to the two
source models are in `assets/CREDITS.md`. Unpack them first, as `build_all.sh` does.

- Weapon bay doors are `bay_{side,main}_{in,out}_{L,R}`, each with an `_alt` node in the open pose. The F-35A has no side bays.
- The F-22A's nozzle flaps turn with the thrust. The empty `nozzle_half_size` tells the game to draw a flat flame.
- `jet-views` has the poses `bays-open` and `vector-up`.
- `stealth_jets_detail.py` adds the small parts that only High shows: saw-toothed door edges, bay frames, pipes, launchers,
  vents, sensor windows, hatches and bolts, nozzle tiles. Parts made while `Model.close` is set are left out of Potato and
  of all far models. Those passed to `plain` share one swatch of colour per material, so the skin keeps its texels.
- Baking either jet again moves its texture layout. Run `liveries.py` for it afterwards if it has added liveries.

## Liveries (`liveries.py`)

Paints the added liveries of a jet from its shipped lod0 models (D-581). It needs Python with numpy and Pillow, not
Blender, and takes a minute or two for a jet. Run it again whenever the exterior of the jet is baked again.

```sh
python3 tools/blender/liveries.py --jet f16c                  # all, both tiers
python3 tools/blender/liveries.py --jet f16c --only black --out .scratch/f16c
SDL_VIDEODRIVER=offscreen LIBGL_ALWAYS_SOFTWARE=1 \
  ./target/release/sortie-tools jet-views --aircraft f16c --livery black --livery leader clean:side clean:rear-quarter
```

To add a livery to a jet:

1. Write a function for its colours next to `aggressor` and `black` in `liveries.py`, and add it to `LOOKS`. Colours that differ
   from jet to jet are chosen there by `jet.name`. Use invented units, codes and badges only.
2. Run the script. It writes `data/aircraft/<jet>/liveries/<id>_high.png` and `<id>_potato.png`.
3. Add an entry to `data/aircraft/<jet>/liveries.ron`. An id has at most 16 characters of `a-z 0-9 - _`. `roughness` below 1 is
   glossier. `wingmen` names what the rest of the squadron wears, if not the same.
4. Look at it with `jet-views` on both tiers, from all sides, with the gear out (`gear-half:nose-gear`) and the surfaces
   moved (`deflect-plus:wing`).

To add liveries to a new jet:

1. The jet must be in `JETS` in `crates/sortie-net/src/fleet.rs`. Without a `liveries.ron` it has only its standard paint.
2. Add a class for it to `liveries.py`, and to `JETS` there. Jets painted by `twin_jets_paint.py` derive from `Twin`. The class
   gives the places on the airframe, in metres from the centre of gravity: nose, tail, half span, fins, nozzles, and
   where code, number, badge and star go. `old_grey` must be the grey that the paint script really used, or the new
   paint keeps a shadow of the old camouflage.
3. Run the script and check the share of "painted skin" it prints: about 80% on the three jets here.
4. Copy a `liveries.ron` from another jet, look at every livery as above, and run `cargo test -p sortie-assets`. The game, the
   Hangar and online play need no change.

`docs/aircraft-gallery/liveries.jpg` shows them all.

## The pilot's body (`pilot_f16c.py`)

Makes the body you see in the cockpit (D-320, D-443), with `--jet` and the jet's id. Run `fetch_assets.py` first: the hands need the MakeHuman files.

```sh
blender --background --python-exit-code 3 --python tools/blender/pilot_f16c.py -- \
  --jet f16c --out-dir assets/prepared/f16c --tier both
cp assets/prepared/f16c/f16c_pilot_{high,potato}.glb data/aircraft/f16c/
```

## The ships (`ships.py`)

Makes the cargo ship, the fishing boat and the warship with four levels of detail each (D-832). It prints the triangles of each level.
The solid boxes in `crates/sortie-core/src/ships.rs` must follow a change of the sizes; a test in `sortie-render` compares them.

```sh
blender --background --python-exit-code 3 --python tools/blender/ships.py -- --out data/ships/ships.glb
```

Without Blender, its Python module does the same: `pip install bpy`, then `python tools/blender/ships.py -- --out data/ships/ships.glb`.
