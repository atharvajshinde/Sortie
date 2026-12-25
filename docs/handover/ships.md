# Handover: branch `ships` (2026-12-25)

Pushed as `claude/sortie-ship-assets-i6wdna`, on top of `ships`, with main merged (the Vale is gone). This file is removed at the merge.
Decisions D-830 to D-839.

## Done, with proof

- Three ships by script (`tools/blender/ships.py`), four levels of detail, listed in `assets/CREDITS.md`.
- Traffic off Nordland on fixed courses, with wake, bow wave, roll, shadow, mirror image, and lamps when the sun is low.
- Solid ships. The warship burns, leans and sinks. Harm is sent online.
- Mission `22_before_the_fjord`. In its test the computer wins 4 of 4, after about 460 s, 5.2 km short of the fjord. Doing nothing loses.
- `cargo fmt --check` and clippy with `-D warnings` pass. All tests of the workspace pass, among them: every course is clear of land, two
  bombs sink the warship, a jet that meets a hull is lost, a late joiner sees the harm, a film ends with the same burning ship.
- Drawn with desktop GL and GLES. Pictures looked at on Potato and High: low, 3 km and high up, by day and at dusk, sinking after 40, 90 and 125 s. Three rounds of corrections:
  - All hull sides were wound inside out. Fixed; the script now checks it.
  - The feathers of the wake ended in a hard edge, and the wake stopped before it had faded.
  - Smoke was a row of balls, spray glowed at dusk, the bow threw a mirror image ahead of itself, hulls had false shadows.
- `--ship-demo` aimed almost a kilometre off. It now hits, seen in the game.
- Frame cost in `docs/perf-log.md`. The traffic adds at most 4 draws and 1,455 triangles in the views measured. Potato in a dive at the warship:
  73 draws, 118,624 triangles, 84.8 MB of textures.

## Left, or worth knowing

- The warship does not shoot, as planned for this round.
- Net protocol 11 to 12 and film format 3 to 4. Another branch may raise the same numbers: at the merge take the next free one.
- Far away (3 km) a ship is only about 20 pixels long at 960x540; that is its true size with this field of view.

## Not tested

- No real graphics card: no real frame times, and flicker of the waterline in motion was not judged.
- Nobody has flown mission 22 by hand. Whether it is fun or fair for a person is open.
- The crash into a hull was tested in the simulation, not looked at.
- Two computers online: only the tests with client and server in one program.

## Try it by hand

```sh
sortie --mission 22_before_the_fjord
sortie --map nordland --loadout strike --ship-demo warship      # also cargo, fishing
sortie --map nordland --sky dusk --free-fly --view -13400,60,-21800,340,-5   # the warship passes
sortie-tools map-views --map nordland --ship 5 --tier high --time 200 --sunk 90 --pose a:110,20,10,275,-6
```

Ships in the list of the map: 0 and 1 cargo, 2 to 4 fishing, 5 warship. With `--ship`, a pose is metres to starboard, height, metres
astern, heading from the bow, pitch.
