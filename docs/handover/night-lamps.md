# Handover: night-lamps (25 Dec 2026)

Branch `night-lamps`, with main at 4d84b57 (the Vale gone) merged in. Decisions D-840 to D-847. D-848 and D-849 are free.
Remove this file and the folder `night-lamps/` beside it at the merge.

## Done
- The lamps of the base light jets, stores, people and the cockpit rim. Vehicles had lamplight already. The strongest lamps are picked on the
  processor for each object: four on Medium and High for each pixel, two on Potato for each vertex.
- A lit reheat lights jets, people, vehicles, buildings and the ground. The landing light lights others, not its own jet.
- People cast a shadow in their own shape on Medium and High, from the sun, the moon or the strongest lamp. Potato keeps its blob.
- New in this session: main merged; the reheat's light made narrower (it lit the runway evenly 25 m around); the player's own reheat counts
  from the seat too; the cockpit rim made 2.2 times brighter, because it could not be seen; one wrong test corrected.

## Proof
- `cargo fmt --all --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass.
- `cargo test --workspace --locked`: everything passes, with the reference pictures on GL and GLES. The first full run had one failure,
  in a test for the reheat that had never been run: it asked for a shadow at the height of the flame instead of on the ground.
  After the correction all 256 tests of sortie-render were run again; the other crates were not, as only that test had changed.
- Before (left) and after (right): `night-lamps/potato.jpg` and `night-lamps/high.jpg` show a parked jet, the crew beside a jet, the row of
  jets while the player rolls, a burner and the cockpit. `night-lamps/marshaller.jpg`: the marshaller
  in the taxi light, Potato. `night-lamps/day.jpg`: Potato far, High far, High crew.
- Day: the far view is equal in every pixel on Potato, Medium and High, and the crew view on Potato (`sortie-tools compare`, max 0). On High
  the crew view differs by the wanted shadow of the man.
- Shadows run the same way as the jet's: tried with the sun on the right and behind the camera.
- `--gl es` against GL on the stand at night: mean 0.004 (Potato) and 0.020 (High) of 255.
- Potato on the apron at night: 74 draws, 133,057 triangles, 84.5 MB. All as before, and inside the limits.
- Frame times on llvmpipe are in `docs/perf-log.md`.

## Left
- **Measure on the PC with the graphics card.** Nothing here says whether reheat and landing light stay under 0.3 ms on High. Use `--bench
  --no-vsync --frames 200`, before and after in turn, two runs each: crew at night (all tiers), burner at night (Potato, High), taxi at night
  (High), crew by day (all tiers).
- Lamps shine through things and jets cast no shadow under them (D-844). README's "Not yet" says so.

## Not tested, or seen and left
- A lamp passing over a jet was not watched in motion, only in single pictures. A test checks that the light never jumps along the apron.
- In the taxi picture 60 m along the route the lamps are about 100 m away and light the jet only faintly. The picture "row of jets"
  shows the effect better, but the big tail in it is a parked jet.
- No picture has somebody standing close to a reheat. A test covers the light there.
- Midway between two flood lights nobody has a shadow. That is meant (D-845), and the crew picture shows such a man.
- On Medium the parked jet shows no shadow of its own shape by day, while people now do. Main draws the same.

## Try it by hand
    cargo run --release -p sortie-app -- --tier high --sky starlight --parked
    cargo run --release -p sortie-app -- --tier high --sky starlight --taxi-demo 5
    cargo run --release -p sortie-app -- --tier high --sky starlight --runway     (hold = for the afterburner, V for the flyby)
    cargo run --release -p sortie-app -- --tier high --sky morning --parked       (shadows of people by day)

Do the same with `--tier potato`. The crew view is `--free-fly --view 10008.55,1125.30,7631.42,112.27,-1.93`.
