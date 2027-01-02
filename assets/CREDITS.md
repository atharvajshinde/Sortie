# Asset credits

Every asset shipped with Sortie is original work of the Sortie contributors or
licensed CC0 / CC-BY (strictly permissive and compatible with `MIT OR Apache-2.0`;
no GPL, no NC/ND, no game rips), and is listed here with its exact author,
licence, and source URL. One source has its own free licence, which is neither CC0
nor CC-BY: the heights of the [Himalayas](#terrain-data-himalayas).

## Built-in Engine Assets

| Asset | Author | Licence | Source |
|-------|--------|---------|--------|
| Built-in 5x8 bitmap font (`crates/sortie-render/src/font.rs`) | The Sortie contributors | MIT OR Apache-2.0 (with the code) | Original design |

## Marks on the opening card

Written to `data/marks/` by `tools/marks/flatten.py`: the notation of the paths is changed, the shapes are not. They are drawn in
white. They say where Sortie is hosted, how it is licensed and what it is written in. Sortie is not affiliated with or endorsed
by any of their owners, and `MIT OR Apache-2.0` does not cover the marks.

| Mark | Local Path | Owner | Terms | Source URL |
|------|------------|-------|-------|------------|
| **GitHub** | `data/marks/github.svg` | GitHub, Inc. | Trademark of GitHub; outline file from Simple Icons, [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://github.com/logos |
| **Open Source Initiative** | `data/marks/open_source.svg` | Open Source Initiative | The OSI logo trademark is the trademark of Open Source Initiative; outline file from Simple Icons, CC0 1.0 | https://opensource.org/logo-usage-guidelines |
| **Rust** | `data/marks/rust.svg` | Rust Foundation | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); trademark of the Rust Foundation | https://github.com/rust-lang/rust-artwork |

## Marks on the end card of the trailer

The owners' own files, unchanged, in `scripts/trailer_marks/`. `scripts/trailer.py` draws them smaller on the last card of the videos, the black
Rust logo on a light disc. The game does not ship them. Neither owner is affiliated with Sortie or endorses it, and
`MIT OR Apache-2.0` does not cover the marks.

| Mark | Local Path | Owner | Terms | Source URL |
|------|------------|-------|-------|------------|
| **Rust** | `scripts/trailer_marks/rust-logo-blk.svg` | Rust Foundation | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/); trademark of the Rust Foundation | https://www.rust-lang.org/static/images/rust-logo-blk.svg |
| **Open Source Initiative** | `scripts/trailer_marks/osi_greyscale_for_use_on_dark_backgrounds_logo_0.png` | Open Source Initiative | Trademark of the Open Source Initiative, used by its guidelines | https://opensource.org/about/brand-and-trademark-guidelines |

## Ground materials, roads and streams (both maps)

All of it is changed: recoloured, packed or drawn as distances by the scripts named.

| Asset | Local Path | Attribution | Licence | Source URL |
|-------|------------|-------------|---------|------------|
| **Poly Haven surfaces** (`rock_face_03`, `rocks_ground_01`, `dry_ground_rocks`, `sparse_grass`, `forrest_ground_01`, `gravelly_sand`, `snow_02`, `aerial_rocks_01`), by `scripts/fetch_materials.py` | `data/terrain/materials.png` | Poly Haven contributors | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://polyhaven.com/textures |
| **TIGER/Line 2023** (roads, Sierra), by `scripts/fetch_ways.py` | `data/terrain/sierra/ways.png` | U.S. Census Bureau | U.S. Federal Public Domain (17 U.S.C. 105) | https://www.census.gov/geographies/mapping-files/time-series/geo/tiger-line-file.html |
| **National Hydrography Dataset** (streams, Sierra), by the same script | `data/terrain/sierra/ways.png` | U.S. Geological Survey | U.S. Federal Public Domain (17 U.S.C. 105) | https://www.usgs.gov/national-hydrography |
| **N50 Kartdata** (roads and streams, Nordland), by the same script | `data/terrain/nordland/ways.png` | ©Kartverket | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://www.kartverket.no |

## Packs "HD Terrain" (not in this repository)

Made by `scripts/hd/`. Each pack carries these lines inside, and the game shows them under Settings > Packs. A small sample of
the Sierra pack lies in `crates/sortie-terrain/tests/data/`.

| Asset | Pack | Attribution | Licence | Source URL |
|-------|------|-------------|---------|------------|
| **3DEP** 1 m lidar (CA_SierraNevada_B22, CA_FEMAR9Southeast_D24) and 1/3 arc-second heights | Sierra | U.S. Geological Survey | U.S. Federal Public Domain (17 U.S.C. 105) | https://www.usgs.gov/3d-elevation-program |
| **The National Map: Orthoimagery** (`USGSImageryOnly`) | Sierra | U.S. Geological Survey | U.S. Federal Public Domain (17 U.S.C. 105) | https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer |
| **USA Structures**, simplified to boxes | Sierra | FEMA, Oak Ridge National Laboratory, U.S. Geological Survey | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://www.arcgis.com/home/item.html?id=0ec8512ad21e4bb987d7e848d14e7e24 |
| **NHM terrain model**, resampled | Nordland | ©Kartverket | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://www.kartverket.no |
| **N50 Kartdata** (buildings), simplified to boxes | Nordland | ©Kartverket | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://www.kartverket.no |

## Terrain Data (Sierra 164 km)

| Asset | Local Path | Author | Licence | Source URL |
|-------|------------|--------|---------|------------|
| **USGS 3DEP Elevation** (core 40.96 km @ 20 m + outer 163.84 km @ 80 m, UTM 11N EPSG:26911) | `data/terrain/sierra/{height,outer_height,normal_ao,outer_normal_ao}.png` | U.S. Geological Survey | U.S. Federal Public Domain (17 U.S.C. 105) | https://elevation.nationalmap.gov/arcgis/rest/services/3DEPElevation/ImageServer |
| **USGS The National Map Imagery** (`USGSImageryOnly`, core 10 m + outer 40 m) | `data/terrain/sierra/{albedo,outer_albedo,landuse,outer_landuse}.png` | U.S. Geological Survey | U.S. Federal Public Domain (17 U.S.C. 105) | https://basemap.nationalmap.gov/arcgis/rest/services/USGSImageryOnly/MapServer |
| **Poly Haven Terrain Micro-Detail** (`aerial_rocks_02`, `aerial_grass_rock`, `sand_01`, `snow_02`) | `data/terrain/sierra/detail.png` | Poly Haven contributors | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://polyhaven.com/textures |

## Terrain Data (Nordland)

All of it is changed: levelled, recoloured and, along the land edges of the map, given an invented shore
(`scripts/fetch_nordland.py`). Each attribution below is the wording its licence page asks for.

| Asset | Local Path | Attribution | Licence | Source URL |
|-------|------------|-------------|---------|------------|
| **NHM terrain model** (heights, core 20 m + outer 80 m, EPSG:25833) | `data/terrain/nordland/{height,outer_height,normal_ao,outer_normal_ao}.png` | ©Kartverket | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://www.kartverket.no |
| **Sentinel-2 cloudless 2016** (colour, core 10 m + outer 40 m) | `data/terrain/nordland/{albedo,outer_albedo,landuse,outer_landuse}.png` | EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) (2016 only; later years are non-commercial and are not used) | https://cloudless.eox.at |
| **ESA WorldCover 2021 v200** (land cover and water) | `data/terrain/nordland/{landuse,outer_landuse,albedo,outer_albedo,height,outer_height}.png` | © ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://esa-worldcover.org |
| **Poly Haven Terrain Micro-Detail** (same file as Sierra) | `data/terrain/nordland/detail.png` | Poly Haven contributors | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://polyhaven.com/textures |

## Terrain Data (Himalayas)

All of it is changed: levelled, recoloured, two summits raised to their published heights and the land far behind the
edges of the map eased into a plain (`scripts/fetch_himalayas.py`). At the airport, the runway, the taxiways and the outlines of
the civil buildings follow OpenStreetMap; those numbers, in `crates/sortie-core/src/{airfield,srinagar}.rs` and
`scripts/fetch_himalayas.py`, are under the ODbL 1.0. Heights and looks of those buildings are estimated. The base on the other
side of the runway is invented and does not show the real one. Roads, railway, streams, houses and bridges come from databases under the ODbL 1.0. They are kept in files of their
own, which are under the ODbL 1.0 too, as is `landuse.png`, where the ground under the houses is marked. Heights, walls and
roofs of the houses are invented.

| Asset | Local Path | Attribution | Licence | Source URL |
|-------|------------|-------------|---------|------------|
| **Copernicus DEM GLO-30** (heights, core 20 m + outer 80 m, EPSG:32643; GLO-90 behind the edge) | `data/terrain/himalayas/{height,outer_height,normal_ao,outer_normal_ao,far_height,far_normal}.png` | produced using Copernicus WorldDEM-30 © DLR e.V. 2010-2014 and © Airbus Defence and Space GmbH 2014-2018 provided under COPERNICUS by the European Union and ESA; all rights reserved | [Copernicus DEM licence](https://documentation.dataspace.copernicus.eu/APIs/SentinelHub/Data/DEM.html): free, and allows copying, sharing and changing, with the notice beside and the one below. **Not CC0 or CC BY** | https://copernicus-dem-30m.s3.amazonaws.com |
| **Sentinel-2 L2A, nine scenes of 19 September 2022** (colour) | `data/terrain/himalayas/{albedo,outer_albedo,far_color}.png` | Contains modified Copernicus Sentinel data 2022 | [Free, full and open](https://sentinels.copernicus.eu/documents/247904/690755/Sentinel_Data_Legal_Notice) | https://registry.opendata.aws/sentinel-2-l2a-cogs/ |
| **Microsoft Global ML Building Footprints** (place and size of the houses) | `data/terrain/himalayas/{houses.bin,landuse.png}` | Microsoft | [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/) | https://github.com/microsoft/GlobalMLBuildingFootprints |
| **OpenStreetMap** (roads, railway, streams, bridges; runway, taxiways and civil buildings of the airport) | `data/terrain/himalayas/{ways.png,houses.bin,terrain.ron}`, `crates/sortie-core/src/{airfield,srinagar}.rs` | © OpenStreetMap contributors | [ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/) | https://www.openstreetmap.org/copyright |
| **Sentinel-2 cloudless 2016** (colour under a few clouds and behind the edge) | `data/terrain/himalayas/{albedo,outer_albedo,far_color}.png` | EOxCloudless https://cloudless.eox.at by EOX IT Services GmbH (Contains modified Copernicus Sentinel data 2016) | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) (2016 only; later years are non-commercial and are not used) | https://cloudless.eox.at |
| **ESA WorldCover 2021 v200** (land cover and water) | `data/terrain/himalayas/{landuse,outer_landuse,albedo,outer_albedo,height,outer_height}.png` | © ESA WorldCover project 2021 / Contains modified Copernicus Sentinel data (2021) processed by ESA WorldCover consortium | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) | https://esa-worldcover.org |
| **Radio beacon, length and height of the runway** | `data/terrain/himalayas/terrain.ron` | OurAirports | Public domain | https://ourairports.com/data/ |
| **Poly Haven Terrain Micro-Detail** (same file as Sierra) | `data/terrain/himalayas/detail.png` | Poly Haven contributors | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://polyhaven.com/textures |

The organisations in charge of the Copernicus programme by law or by delegation do not incur any liability for any use of the
Copernicus WorldDEM-30. Anyone who passes these heights on must pass on both notices.

## Stars (sky plan S5)

| Asset | Local Path | Author | Licence | Source URL |
|-------|------------|--------|---------|------------|
| **Star table**: places, magnitudes and colours, fetched by `tools/stars/fetch.mjs` | `data/sky/stars.csv` | Wikidata contributors | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://www.wikidata.org |

## Hero Aircraft External Models

| Asset | Local Path | Author | Licence | Source URL |
|-------|------------|--------|---------|------------|
| **F-16C Fighting Falcon** ("General Dynamics F-16C Fighting Falcon"): airframe skin, canopy, tanks, markings. Gear, bays, nozzle, pilot, missiles and textures were made for Sortie by `tools/blender/f16c_external.py` | `assets/raw/f16c/mgg8/` → `data/aircraft/f16c/f16c_{high,potato}_lod*.glb` | `mgg8` (made in Blender with AI assistance) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/general-dynamics-f-16c-fighting-falcon-01-7052-428df58bfd654a3190f6f620d2f7913f |
| **F-15C Eagle** ("F-15A Eagle USAF 76-0020 Duxford"): airframe skin, nozzles, canopy glass. Gear, bays, doors, cockpit tub, pilot, pylons and all textures were made for Sortie by `tools/blender/twin_jets_external.py` | `assets/raw/f15c/mgg8/` → `data/aircraft/f15c/f15c_{high,potato}_lod*.glb` | `mgg8` (made in Blender with AI assistance) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/f-15a-eagle-usaf-76-0020-duxford-524f9394057e46ec8424d4a356f794b7 (file: https://airmuseums.co.uk/hangar/mcdonnell-douglas-f-15-eagle) |
| **F/A-18C Hornet** ("McDonnell Douglas F/A-18 Hornet 163439"): the same parts, by the same script | `assets/raw/fa18c/mgg8/` → `data/aircraft/fa18c/fa18c_{high,potato}_lod*.glb` | `mgg8` (made in Blender with AI assistance) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/mcdonnell-douglas-fa-18-hornet-163439-79f3166d15d44814b1727fb5a285ae1f (file: https://airmuseums.co.uk/hangar/mcdonnell-douglas-f-a-18-hornet) |
| **F-22A Raptor** ("Lockheed Martin F-22A Raptor 09-4191"): airframe skin, canopy, fins, nozzle outline. Gear, gear and weapon bays, doors, leading-edge flaps, moving nozzle flaps, pilot and all textures were made for Sortie by `tools/blender/stealth_jets_external.py` | `assets/raw/f22a/mgg8/` → `data/aircraft/f22a/f22a_{high,potato}_lod*.glb` | `mgg8` | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/lockheed-martin-f-22a-raptor-09-4191-a2da04dadf534b5ebe0c31ca082241a4 (file: https://airmuseums.co.uk/models/aircraft/lockheed-martin-f-22-raptor.glb) |
| **F-35A Lightning II** (from "F-35B Lightning II RAF 617 Squadron"): the same parts, by the same script. **The shape was changed**: the source is the B version, so the raised back behind its cockpit was lowered and smoothed, its lift-fan doors and RAF markings were left out, and a gun fairing was added | `assets/raw/f35a/mgg8/` → `data/aircraft/f35a/f35a_{high,potato}_lod*.glb` | `mgg8` | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/f-35b-lightning-ii-raf-617-squadron-1161f64164ce481189ce67d39502c068 (file: https://airmuseums.co.uk/models/aircraft/lockheed-martin-f-35-lightning-ii.glb) |
| **Tejas Mk 1** ("HAL Tejas LA-5017"): airframe skin, canopy, fin, elevons, refuelling probe. Gear, bays, doors, slats, moving nozzle, pylons and all textures were made for Sortie by `tools/blender/tejas_external.py` and `tejas_paint.py`. Its colours were judged by eye from photographs, and its serials are invented | `assets/raw/tejas/mgg8/` → `data/aircraft/tejas/tejas_{high,potato}_lod*.glb` | `mgg8` | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | https://sketchfab.com/3d-models/hal-tejas-la-5017-bd69f4f4ffe34ac59f2b2b2abd0f9b2e |
| **XF-15 Altair** (fictional, from the same "F-15A Eagle USAF 76-0020 Duxford" as the F-15C). **The shape was changed**: the gun, pylons and markings were left out, and canards, their shoulders, swivelling round nozzles and close-up detail were made for Sortie by `tools/blender/altair_external.py` and `altair_paint.py`. Its constellation is drawn from the star table above | `assets/raw/f15c/mgg8/` → `data/aircraft/xf15/xf15_{high,potato}_lod*.glb`, `data/aircraft/xf15/liveries/*.png` | `mgg8` (made in Blender with AI assistance) | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) | the F-15C's source above |

## Original Cockpit Models

| Asset | Local Path | Origin | Licence |
|-------|------------|--------|---------|
| **F-16C Block 50 cockpit** (geometry, textures, labels) | `data/aircraft/f16c/f16c_cockpit_*.glb` | Made for Sortie by `tools/blender/cockpit_f16c.py` | `MIT OR Apache-2.0`, as Sortie |
| **F-15C and F/A-18C cockpits** (geometry, textures, labels) | `data/aircraft/{f15c,fa18c}/*_cockpit_*.glb` | Made for Sortie by `tools/blender/cockpit_twins.py`, with parts of the F-16C cockpit | `MIT OR Apache-2.0`, as Sortie |
| **F-22A and F-35A cockpits** (geometry, textures, labels) | `data/aircraft/{f22a,f35a}/*_cockpit_*.glb` | Made for Sortie by `tools/blender/cockpit_stealth.py`, with parts of the other cockpits | `MIT OR Apache-2.0`, as Sortie |
| **Tejas Mk 1 cockpit** (geometry, textures, labels). Two photographs (Wikimedia Commons, "Tejas Cockpit image 1" and "2", Udayblr, CC BY-SA 4.0) were looked at to learn what is where; nothing of them is in the game | `data/aircraft/tejas/*_cockpit_*.glb` | Made for Sortie by `tools/blender/cockpit_tejas.py`, with parts of the other cockpits | `MIT OR Apache-2.0`, as Sortie |
| **XF-15 Altair cockpit** (geometry, textures, labels, data plate) | `data/aircraft/xf15/*_cockpit_*.glb` | Made for Sortie by `tools/blender/cockpit_twins.py`, from the F-15C cockpit | `MIT OR Apache-2.0`, as Sortie |

The panel labels are drawn with the font Liberation Sans Bold (SIL Open Font License 1.1). Only the drawn text is in the textures; the font file is not shipped. The display font in `crates/sortie-render/src/stroke_font.rs` is original.

## Liveries

| Asset | Local Path | Origin | Licence |
|-------|------------|--------|---------|
| **Aggressor, display, leader and black liveries of the fighters.** Squadrons, codes and badges are invented | `data/aircraft/{f16c,f15c,fa18c,f22a,f35a,tejas}/liveries/*.png` | Made for Sortie by `tools/blender/liveries.py`, over the jets' own pictures. Lettering in B612, listed under Fonts | `MIT OR Apache-2.0`, as Sortie |

## The Pilot's Body

| Asset | Local Path | Origin | Licence |
|-------|------------|--------|---------|
| **Pilot's bodies for the seven jets** (clothes, equipment, textures) | `data/aircraft/{f16c,f15c,fa18c,f22a,f35a,tejas,xf15}/*_pilot_*.glb` | Made for Sortie by `tools/blender/pilot_f16c.py` | `MIT OR Apache-2.0`, as Sortie |
| **Hands**, posed and given gloves by that script | in the same files | [MakeHuman](https://github.com/makehumancommunity/makehuman) base mesh, skeleton and weights | CC0 1.0 |

## People of the airbase

| Asset | Local Path | Origin | Licence |
|-------|------------|--------|---------|
| **Six people** (clothes, equipment, textures, poses) | `data/people/` | Made for Sortie by `tools/blender/people.py` | `MIT OR Apache-2.0`, as Sortie |
| **Bodies** they are built from | in the same files | [MakeHuman](https://github.com/makehumancommunity/makehuman) base mesh, skeleton, weights and body shapes | CC0 1.0 |

## Ejection

| Asset | Local Path | Origin | Licence |
|-------|------------|--------|---------|
| **Helmet, visor and oxygen mask** of the pilot | in the files of `data/escape/` | ["Fighter pilot helmet with attached oxygen mask"](https://sketchfab.com/3d-models/16aee17eb67c41e4a44f297163730c72) by Chenzoss. Changed: loose hose, cable and strap cut off, triangles reduced, pictures repainted from the original ones | [CC-BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| **Ejection seat** | in the same files | ["Ejection Seat"](https://sketchfab.com/3d-models/4073d1a99a264958943948318f5d79f3) by LM3D. Changed: nuts left out, triangles reduced, painted for Sortie | [CC-BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| **The rest of the pilot, survival kit, raft and life preserver** (clothes, equipment, textures) | `data/escape/` | Made for Sortie by `tools/blender/escape.py` | `MIT OR Apache-2.0`, as Sortie |
| **Body** the pilot is built from | in the same files | [MakeHuman](https://github.com/makehumancommunity/makehuman) base mesh, skeleton, weights and body shapes | CC0 1.0 |

## Fonts

| Font | Local Path | Author | Licence |
|------|------------|--------|---------|
| **B612** Regular and Bold, **B612 Mono** Regular | `data/fonts/src/B612*.ttf` | The B612 Project Authors (https://github.com/polarsys/b612) | [SIL OFL 1.1](../data/fonts/src/OFL-B612.txt) |
| **Archivo** (website only) | `website/fonts/archivo.woff2` | The Archivo Project Authors (https://github.com/Omnibus-Type/Archivo) | [SIL OFL 1.1](../website/fonts/OFL-Archivo.txt) |

`data/fonts/ui_sdf.png` and `ui_sdf.txt` are generated from these files by `sortie-tools bake-font`; the
OFL allows embedding the fonts in software. The fonts are not renamed or modified.

## External stores

`data/stores/stores_high.glb` and `stores_potato.glb` are original Sortie work, generated by `tools/blender/stores.py`
under the project's licence. The lettering is set in B612 (above).

## Ships

| Asset | Path in repo | Source | License |
|---|---|---|---|
| **Cargo ship, coastal fishing boat and warship** (four levels of detail each, colours per vertex, no pictures) | `data/ships/ships.glb` | Made for Sortie by `tools/blender/ships.py` | `MIT OR Apache-2.0`, as Sortie |

They are our own designs. None is a real ship, and none carries a name, a number, a flag or an insignia.

## Ground crew and start-up sounds

The crew member, the wheel chocks and the taxi line are shapes made in code (`crates/sortie-render/src/scenery/crew.rs`,
`ramp.rs`). The start-up, switch and taxi sounds are synthesised (`crates/sortie-audio/src/start_voice.rs`, `switches.rs`).
No recording, model or picture was used. All of it is under the project's licence.

## Music of the race with the moon

`data/missions/21_moon_shadow/film.mp3` is computed by `scripts/film_music.py` from sines and noise. No recording, sample or known melody was
used. It is under the project's licence.

## Voices on the radio

Computer speech, made with [Piper](https://github.com/OHF-Voice/piper1-gpl) by `scripts/radio_voices.py`. All of it is changed: filtered to sound
like a radio, or for the jet, blended and set in level. No model and no part of Piper is shipped.

| Asset | Local Path | Attribution | Licence | Source URL |
|-------|------------|-------------|---------|------------|
| **Controller, instructor and the jet's own voice**: voice model `en_US-libritts-high`, five speakers averaged for each voice | `data/radio/control/`, `data/radio/jet/` | LibriTTS corpus by Heiga Zen et al. (Google), from LibriVox recordings; voice model (MIT) from rhasspy/piper-voices | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) (corpus) | https://www.openslr.org/60/ and https://huggingface.co/rhasspy/piper-voices/tree/main/en/en_US/libritts/high |
| **Wingman**: voice model `en_US-joe-medium` | `data/radio/wingman/` | Nabu Casa Voice Datasets; voice model (MIT) from rhasspy/piper-voices | [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) (recordings) | https://github.com/OHF-Voice/voice-datasets and https://huggingface.co/rhasspy/piper-voices/tree/main/en/en_US/joe/medium |

## Airbase

Buildings, vehicles, flight line equipment, signs and markings are shapes made in code (`crates/sortie-render/src/airbase/`). No
model, picture, real unit's insignia or maker's mark was used. All of it is under the project's licence.

## Modifications Made

All sourced `.glb` models are normalized (real-world metre scale, `+Z` forward / `+Y` up, CG origin), stripped of unused attributes, separated into §6.2 animated sub-nodes and empties, material-consolidated (`≤ 4` external Potato / `≤ 6` cockpit), texture-packed (`1024²` Potato / `2048²` High), and simplified to multi-LOD meshes via `tools/blender/` and `sortie-tools bake` (`meshopt`).
