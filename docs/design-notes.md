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
