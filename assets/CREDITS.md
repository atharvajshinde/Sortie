# Asset credits

Every asset shipped with Sortie is original work of the Sortie contributors or
licensed CC0 / CC-BY (strictly permissive and compatible with `MIT OR Apache-2.0`;
no GPL, no NC/ND, no game rips), and is listed here with its exact author,
licence, and source URL.

## Built-in Engine Assets

| Asset | Author | Licence | Source |
|-------|--------|---------|--------|
| Built-in 5x8 bitmap font (`crates/sortie-render/src/font.rs`) | The Sortie contributors | MIT OR Apache-2.0 (with the code) | Original design |

## Terrain Data (M2 / Sierra 164 km)

| Asset | Local Path | Author | Licence | Source URL |
|-------|------------|--------|---------|------------|
| **USGS 3DEP Elevation** (core 40.96 km @ 20 m + outer 163.84 km @ 80 m, UTM 11N EPSG:26911) | `data/terrain/sierra/{height,outer_height,normal_ao,outer_normal_ao}.png` | U.S. Geological Survey | U.S. Federal Public Domain (17 U.S.C. 105) | https://elevation.nationalmap.gov/arcgis/rest/services/3DEPElevation/ImageServer |
| **USGS The National Map Imagery** (`USGSImageryOnly`, core 10 m + outer 40 m) | `data/terrain/sierra/{albedo,outer_albedo,landuse,outer_landuse}.png` | U.S. Geological Survey | U.S. Federal Public Domain (17 U.S.C. 105) | https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer |
| **Poly Haven Terrain Micro-Detail** (`aerial_rocks_02`, `aerial_grass_rock`, `sand_01`, `snow_02`) | `data/terrain/sierra/detail.png` | Poly Haven contributors | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://polyhaven.com/textures |

## Hero Aircraft External Models (M4)

| Asset | Local Path | Author | Licence | Source URL |
|-------|------------|--------|---------|------------|
| **F-16C Fighting Falcon** ("General Dynamics F-16C Fighting Falcon"): airframe skin, canopy, tanks, markings. Gear, bays, nozzle, pilot, missiles and textures were made for Sortie by `tools/blender/f16c_external.py` | `assets/raw/f16c/mgg8/` → `data/aircraft/f16c/f16c_{high,potato}_lod*.glb` | `mgg8` (made in Blender with AI assistance) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/general-dynamics-f-16c-fighting-falcon-01-7052-428df58bfd654a3190f6f620d2f7913f |
| **F-15C Eagle** ("F-15A Eagle USAF 76-0020 Duxford"): airframe skin, nozzles, canopy glass. Gear, bays, doors, cockpit tub, pilot, pylons and all textures were made for Sortie by `tools/blender/twin_jets_external.py` | `assets/raw/f15c/mgg8/` → `data/aircraft/f15c/f15c_{high,potato}_lod*.glb` | `mgg8` (made in Blender with AI assistance) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/f-15a-eagle-usaf-76-0020-duxford-524f9394057e46ec8424d4a356f794b7 (file: https://airmuseums.co.uk/hangar/mcdonnell-douglas-f-15-eagle) |
| **F/A-18C Hornet** ("McDonnell Douglas F/A-18 Hornet 163439"): the same parts, by the same script | `assets/raw/fa18c/mgg8/` → `data/aircraft/fa18c/fa18c_{high,potato}_lod*.glb` | `mgg8` (made in Blender with AI assistance) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/mcdonnell-douglas-fa-18-hornet-163439-79f3166d15d44814b1727fb5a285ae1f (file: https://airmuseums.co.uk/hangar/mcdonnell-douglas-f-a-18-hornet) |

## 3D Cockpit Hardware & Ordnance Components (M4 / M5 / M7)

| Asset | Local Path | Author | Licence | Source URL |
|-------|------------|--------|---------|------------|
| **Modern Fighter Ejection Seat** ("Ejection Seat") | `assets/raw/shared/ejection_seat_lm.glb` | `lm9241221` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://sketchfab.com/3d-models/ejection-seat-4073d1a99a264958943948318f5d79f3 (Objaverse mirror `glbs/000-073/4073d1a99a264958943948318f5d79f3.glb`) |
| **HOTAS Flight Control Stick** ("Phaze Flight Stick") | `assets/raw/shared/stick_pquijano.glb` | `PQuijano` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://sketchfab.com/3d-models/phaze-flight-stick-55df0a71f0714e5eaa6ee8e8db52fece (Objaverse mirror `glbs/000-078/55df0a71f0714e5eaa6ee8e8db52fece.glb`) |
| **HOTAS Dual-Engine Throttle Grips** ("F/A-18 Super Hornet Throttle Grips") | `assets/raw/shared/throttle_fa18.glb` | `RightRudder_LeftStick` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://sketchfab.com/3d-models/fa-18-super-hornet-throttle-grips-741c3b6d01314ed6b7897d1103d8b15a (Objaverse mirror `glbs/000-001/741c3b6d01314ed6b7897d1103d8b15a.glb`) |
| **Glass-Cockpit Avionics & Gauges** ("accurate aircraft avionics pack (WIP ver IV)") | `assets/raw/shared/avionics_tonywony.glb` | `TonyWony` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://sketchfab.com/3d-models/accurate-aircraft-avionics-pack-wip-ver-iv-c011fbefd6ae4a8a88fbceefd14d57fa (Objaverse mirror `glbs/000-057/c011fbefd6ae4a8a88fbceefd14d57fa.glb`) |
| **Fighter Ordnance Pack** ("Simple GameReady Weapons for Fighter Jet Games") | `assets/raw/shared/weapons_pack.glb` | `ekmekarasikodlamayan` | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://sketchfab.com/3d-models/simple-gameready-weapons-for-fighter-jet-games-4c231dda5e8a4db39c2f53c3e16f57e9 (Objaverse mirror `glbs/000-067/4c231dda5e8a4db39c2f53c3e16f57e9.glb`) |

## Original Cockpit Model (M5)

| Asset | Local Path | Origin | Licence |
|-------|------------|--------|---------|
| **F-16C Block 50 cockpit** (geometry, textures, labels) | `data/aircraft/f16c/f16c_cockpit_*.glb` | Made for Sortie by `tools/blender/cockpit_f16c.py`; uses none of the downloaded parts above | `MIT OR Apache-2.0`, as Sortie |

Its panel labels are drawn with the font Liberation Sans Bold (SIL Open Font License 1.1). Only the drawn text is in the textures; the font file is not shipped. The display font in `crates/sortie-render/src/stroke_font.rs` is original.

## The Pilot's Body

| Asset | Local Path | Origin | Licence |
|-------|------------|--------|---------|
| **Pilot's body for the F-16C** (clothes, equipment, textures) | `data/aircraft/f16c/f16c_pilot_*.glb` | Made for Sortie by `tools/blender/pilot_f16c.py` | `MIT OR Apache-2.0`, as Sortie |
| **Hands**, posed and given gloves by that script | in the same files | [MakeHuman](https://github.com/makehumancommunity/makehuman) base mesh, skeleton and weights | CC0 1.0 |

## Fonts (M5)

| Font | Local Path | Author | Licence |
|------|------------|--------|---------|
| **B612** Regular and Bold, **B612 Mono** Regular | `data/fonts/src/B612*.ttf` | The B612 Project Authors (https://github.com/polarsys/b612) | [SIL OFL 1.1](../data/fonts/src/OFL-B612.txt) |

`data/fonts/ui_sdf.png` and `ui_sdf.txt` are generated from these files by `sortie-tools bake-font`; the
OFL allows embedding the fonts in software. The fonts are not renamed or modified.

## External stores

`data/stores/stores_high.glb` and `stores_potato.glb` are original Sortie work, generated by `tools/blender/stores.py`
under the project's licence. The lettering is set in Roboto (above).

## Modifications Made

All sourced `.glb` models are normalized (real-world metre scale, `+Z` forward / `+Y` up, CG origin), stripped of unused attributes, separated into §6.2 animated sub-nodes and empties, material-consolidated (`≤ 4` external Potato / `≤ 6` cockpit), texture-packed (`1024²` Potato / `2048²` High), and simplified to multi-LOD meshes via `tools/blender/` and `sortie-tools bake` (`meshopt`).
