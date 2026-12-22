# Bolt-on weapons plan

Branch `weapons-stores`, based on `f16c-model`. It adds external stores to the scripted F-16C (D-171) without
changing that model: no aircraft `.glb` and no aircraft build script is touched.

## Status

Working: four loadouts bolt onto the jet at every quality level and cast shadows; the hangar's Loadout page and
`--loadout` choose one; weight and drag follow what is carried; the four AIM-9Ms of `dogfight` fire and leave their own rails.

Not connected: the AIM-120C and Mk 82 are carried, with their weight and drag, but cannot be released. There is no AIM-120C
guidance, HUD mode or stores page for either. Bomb fall and impact prediction exist and are tested (`bombs.rs`) but nothing
calls them. The default loadout is therefore `dogfight`, not `intercept`. A missile fired from a pylon still starts at the
wingtip, and missiles in flight are drawn as before.

## Goal

The player picks a loadout, sees it on the jet, fires or drops each store from its own station, and sees that
station go empty. Weight and drag follow what is carried.

## What the model already offers

Axes are the model's: +X port, +Y up, +Z nose. Values are read from `f16c_high_lod0.glb`.

| Hardpoint | Position (m) | State on the model | Use |
|---|---|---|---|
| 1, 9 | ±4.815, -0.11, -1.3 | AIM-9M and rail, part of the model | unchanged |
| 2, 8 | ±3.25, -0.36, -1.1 | pylon with an empty rail, underside at y = -0.405 | AIM-120C or AIM-9M |
| 3, 7 | ±1.88, -0.50, -0.3 | fuel tank, part of the model | unchanged |
| 4, 6 | ±0.62, -0.88, 2.5 | sensor pods, part of the model | unchanged |
| 5 | 0, -0.95, -0.2 | bare belly at y = -0.91 | bolt-on rack, 2 × Mk 82 |

The numbers are the model's own and do not match the real F-16 station numbers.

Centreline limits: the main gear doors hinge at x = ±0.86 and their free edge swings through a 0.88 m arc. A
triple rack's shoulder bombs would be hit by it; two bombs side by side at x = ±0.15 clear it by about 7 cm. With
the struts compressed the ground is about 0.4 m below them.

## Design

1. **Data** (`data/aircraft/f16c/stores.ron`): hardpoints, store masses and drag areas with sources, and loadouts.
   A test compares the hardpoints with the empties in the model, so the two cannot drift apart.
2. **Models** (`tools/blender/stores.py` -> `data/stores/stores_{high,potato}.glb`): AIM-9M, AIM-120C, Mk 82 and
   the rack, original work built from published dimensions, one texture atlas, three LODs. Only numpy and Pillow.
3. **Simulation** (`sortie-sim`): `stores.rs` tracks what hangs where, its mass and drag. `missile.rs` gains
   active-radar guidance. `bombs.rs` holds free-fall bombs and the predicted impact point.
4. **Rendering** (`sortie-render/stores.rs`): one skinned mesh per loadout, one bone per station, drawn with the
   aircraft's matrix-palette shaders. That is one extra draw call per jet however much it carries. Released stores
   are drawn from the same models. Stores cast into both High shadow maps.
5. **Cockpit and controls**: weapon modes AIM-120 (`MRM`) and `CCIP` on the HUD, both on the stores page, a
   Stores choice on the hangar's Loadout page, `--loadout <id>`. No new keys: `M` selects, `Enter` releases.

| Loadout | Outer pylons | Centreline |
|---|---|---|
| `light` | empty | none |
| `dogfight` (default for now) | 2 × AIM-9M | none |
| `intercept` | 2 × AIM-120C | none |
| `strike` | 2 × AIM-120C | 2 × Mk 82 |

All of them keep the two wingtip AIM-9Ms and the cannon.

### Behaviour

- **AIM-120C** needs a radar lock to launch. It flies on updates from the launching jet while that jet's radar
  sees the target, on dead reckoning if it does not, and on its own seeker once close. A target flying across the
  beam below the missile hides from the seeker. Flares do not affect it.
- **Mk 82** falls ballistically. The HUD shows where it would land now. It does not arm if released too low, and
  its blast does not spare the jet that dropped it.

## Acceptance

1. The aircraft `.glb` files are byte-identical to `f16c-model`.
2. Every store sits on its station and clears the gear, doors and ground: checked by number and by eye.
3. Tests: each store leaves its own station once; mass and drag fall with it; AIM-120C hits, dead-reckons, loses a
   notching target and ignores flares; the CCIP point matches where the bomb lands; runs are deterministic.
4. Potato: at most one more draw call per jet, still at most 150 draws and 150 k triangles with 16 loaded jets.
5. Existing tests, golden images, `clippy -D warnings` and `fmt` pass.

## Left out

AI jets keep their two AIM-9Ms, so mission balance does not change. Ground targets, jettison, roll trim for uneven loads,
chaff, rockets, guided bombs, droppable tanks, and stores for the F-15C and F/A-18C are later work.
