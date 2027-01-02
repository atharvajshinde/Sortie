# Design notes

The choices that shape Sortie, for people who work on the code. The rules for menus are in [`DESIGN.md`](../DESIGN.md),
the look of the world is in [`art-bible.md`](art-bible.md), and the models and their sources are in
[`reference-notes/`](reference-notes/).

| Choice | Reason |
|---|---|
| OpenGL through `glow`, in the common subset of desktop GL 3.3 and GLES 3.0 | It reaches nearly all old graphics chips and Mesa's software renderer |
| Everything must work on Low (called Potato in the code) first | The oldest machines set the limits: at most 150 draw calls and 150,000 triangles a frame, and 128 MB of textures |
| The flight model runs at 120 steps a second, apart from the frame rate | A flight is the same at 30 and at 144 frames a second |
| `sortie-sim` knows nothing of windows, sound or graphics | The game, the server and the tests share one simulation |
| `libm` for sine, power and the like in the simulation | Every processor gets the same result, which keeps online corrections small |
| Online, the server decides about hits and damage | A changed client cannot invent a hit |
| Aircraft, maps and missions are data files in `data/` | They can be changed without compiling |
| Numbers of aircraft name a public source, or say `estimated` | A reader can check them |
| SI units inside, with the unit in the name (`speed_mps`) | Units are converted only on the screen and in files |
| No game engine, no copyleft code | It keeps the build small and the licence MIT or Apache 2.0. `cargo deny` checks it |
| A store file says `missiles: Indian`; the code knows one heat seeker and one radar missile per jet | The Tejas fires the R-73 and the Derby through the same seats, keys and network messages as the AIM-9 and AIM-120 |
| The inner elevons of the Tejas are the nodes `stabilator_*`, the outer ones `flaperon_*` | A tailless jet needs no new surfaces in the rig, the damage model or the network |

## The Himalayas

![Heights of the map, north up, from green at 1,030 m to white at 7,135 m](media/ground/himalayas_heights.jpg)

The whole map, north up, 163.84 km wide, drawn from the shipped heights by `scripts/fetch_himalayas.py --heights`. The Kashmir
valley with the airport is on the left, Nun and Kun are at the right edge.

| Choice | Reason |
|---|---|
| The fine middle is round Srinagar airport. The coarse outer map has its centre 40.96 km further east | Nun is 115 km east of the airport. With one common centre it would be off the map. Nanga Parbat, 139 km north, does not fit together with the airport |
| `center_x_m` and `center_z_m` of an outer map must be a multiple of half the fine map | The heights of both maps then lie on the same points, so they meet without a step |
| The runway has its published length (3,685 m), heading and height (5,429 ft, 1,654.8 m), and is flat | Every airfield in the game is flat. The real ground climbs about 20 m from the north-west end to the south-east end, so that end is cut into the slope |
| Nun (7,135 m) and Kun (7,077 m) are raised to their published heights | The 30 m height data rounds off sharp tops: it has 7,072 m and 7,038 m |
| `clouds_over_m: 4950` in `terrain.ron` | Fair-weather clouds stand above the highest point of a map. Above Nun that would be 7.5 km, far too high for the valley, so here the tops stand in the clouds |
| A parachute also opens within 1,200 m of the ground | It normally waits for 15,000 ft above the sea, and much of this ground is higher than that. Real seats can be set for high ground; 1,200 m is estimated |
| `number: 13` in `terrain.ron` | Real runway numbers follow the compass. The true heading, 136.5 degrees, would give 14 |
| On Low, the distance bands of the ground are only as wide as each level needs (`LodRanges::tight`) | One very steep tile pushed every level out, and the view from low over the valley had 184,000 triangles. It now has 146,000. The other two maps are not steep enough for this and draw as before |
| Roads, houses and the civil side of the airport come from ODbL sources | No other free source has them. The map data is in files of its own, and `assets/CREDITS.md` names every place that holds such numbers |
| No borders and no names of countries. The base is the game's own | The region is disputed, and the airport is also a military base. Runway, taxiways and the civil side follow open data; the base on the other side is an invented layout and nothing of the real one is shown. The frequency of the landing system is made up, because public sources disagree |

Highest numbers in a few seconds of flight at 1280 × 720 on a Core i5-1235U with Intel Iris Xe, measured on 1 January 2027 with
`--bench --fixed-step`. "Low" is 150 m over the ground at Mach 0.7:

| Low (Potato) | Draw calls | Triangles | Textures | Frame cost |
|---|---|---|---|---|
| Limit | 150 | 150,000 | 128 MB | 16.7 ms |
| Himalayas, runway | 110 | 140,563 | 76 MB | 7.0 ms |
| Himalayas, free flight | 83 | 114,521 | 76 MB | 7.1 ms |
| Himalayas, low | 112 | 146,999 | 76 MB | 7.8 ms |
| Sierra, runway | 106 | 146,987 | 73 MB | 7.5 ms |
| Sierra, low | 115 | 159,173 | 73 MB | 6.7 ms |
| Nordland, runway | 112 | 156,109 | 73 MB | 7.0 ms |
| Nordland, low | 90 | 132,485 | 73 MB | 6.6 ms |

The lines of the Himalayas were measured again on 2 January 2027, with the houses, the land behind the edge and the airport,
while another program was compiling. At 1920 × 1080 on the same PC, three runs each, with little else running:

| | Draw calls | Triangles | GPU | Frames a second |
|---|---|---|---|---|
| High, Himalayas, low | 507 | 931,421 | 11.4 ms | 68 |
| High, Sierra, low | 288 | 570,648 | 11.0 ms | 72 |
| High, Himalayas, 4.5 km up | 268 | 492,973 | 8.5 ms | 90 |
| High, Sierra, 4.5 km up | 166 | 374,629 | 8.0 ms | 96 |
| Medium, Himalayas, low | 332 | 662,599 | 8.1 ms | 90 |
