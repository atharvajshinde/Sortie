# Cockpit feel plan

How to make the first-person view feel like sitting in a fighter: a body under load, glass between the eye and the
world, and the sounds of a cockpit.

Status: 2026-12-23. Approved and built (D-458 to D-462). Feel and sound still to be judged by a player.

## 1. Where we are

| Area | Already there | Missing |
|---|---|---|
| Head | Sinks with G, pushed back by thrust, lags in rolls, buffet, breath | Sideways push, gust jolts, nodding under G, recoil of gun and missiles |
| View angle | 66 degrees, up to 8 wider with speed | Nothing for G; the widening follows only speed, so it is never felt as an event |
| Sight | Grey-out, blackout, red-out | No strain before grey-out |
| Glass | Scratches, dust, reflected cockpit (F-16C, Medium and High) | No distortion at all; the sun causes only a small veil |
| Sound | Engine, airflow, vents, Mach thud | The pilot: breath, straining, heartbeat. The gun is only the outside sound turned down |

Two other sessions work on the same code. "War Thunder sonic boom effects" owns booms, buffet near Mach 1 and rushing
air. "Runway shake and jet intensity" owns runway shake, touchdown, afterburner kick and tremble, view vibration from
buffet, 4.5% wider view in afterburner, and a louder engine. This plan adds none of those again.

## 2. What to build

### A. Glass distortion (Medium and High)

- In `post.frag`, find where each view ray meets the canopy, in cockpit axes, and shift the outside picture there.
  The shift comes from the curve of the glass plus slight waviness. It grows where the glass is steep to the eye: low
  at the sides, near the frame and overhead.
- It belongs to the glass, not the screen: turning or moving the head makes the world swim slightly through it.
- Only the outside bends. The depth buffer tells the cockpit apart, so panels and frame stay straight.
- **None inside the HUD glass, fading in around it.** The HUD is drawn afterwards, so bending the world there would
  spoil gun aiming. Largest shift elsewhere about 0.6% of the picture's height (4 px at 720p, estimated), so target
  markers stay on their targets.
- A shape for each jet: one bubble for the F-16C; windscreen, bow frame and canopy for the F-15C and F/A-18C, with a
  small jump in the picture at the frame.

### B. Glare

- **Dazzle:** looking near the sun washes out contrast with a warm veil that fades in and out as an eye adapts.
- **Glass:** a bright streak across the curve of the canopy, and two faint ghost images of the sun from the inner and
  outer faces. They slide against the sun as the head moves.
- Hidden when the frame, a wing or a mountain covers the sun, so turning makes it flash.
- HUD and displays stay readable: the veil has an upper limit.
- Potato gets only the veil. It has no offscreen picture to bend, and its frame budget does not allow one.

### C. Movement

- **Sideways and fore-aft push** from the real accelerations of the simulation, with a slight overshoot.
- **G onset:** a quick pull drives the head down and nods it forward; it settles, and rebounds on release.
- **Gusts** jolt the head, strongest low and fast. Driven by the simulated wind, not random shaking.
- **Recoil:** a tight rattle while the gun fires, a knock when a missile or bomb leaves.
- The eyes hold the horizon: rotation stays small and position does the work, which feels strong without nausea.

### D. View angle

- Speed widening starts later and rises faster in the cockpit, so high speed low down feels different from cruising.
- Hard G narrows the view by up to 5 degrees as attention tunnels, then releases.
- Total stays within limits, zoom is unaffected, and the HUD stays true at any angle.

### E. Sound inside the cockpit

- **Breath in the mask:** slow in cruise, quicker with G and with a missile inbound. Valve click and hiss.
- **Straining against G:** from about 4 G, held breath and short sharp exchanges every 3 s or so. Noise-based, no voice.
- **Heartbeat** and muffled hearing as sight greys out, returning afterwards.
- **G-suit** hiss as it inflates and drains.
- **Gun and launches through the airframe:** a deep buzz and clunk, not a quieter copy of the outside sound.
- **Wind on the glass** shifts between the ears as the head turns, and gets sharper with speed.
- All synthesised, like the present sounds. No recordings.

### F. Settings

"Canopy glass" (Off, Natural, Strong) and "Pilot sounds" (volume). Movement follows the existing "Camera shake".

## 3. Order of work

Work happens on branch `worktree-cockpit-feel`.

1. **Glass and glare** (A, B). Shaders, `post.rs` and `renderer.rs`; no overlap with the other sessions.
2. **Movement and view angle** (C, D) in `head.rs`, `scan.rs` and `cameras.rs`.
3. **Sound** (E) in a new `pilot_voice.rs`, then its connection in `engine.rs` and `session.rs`. The connection waits
   until both other sessions have committed; then this branch is rebased on theirs.
4. **Settings, tuning together, decisions and performance log.**

## 4. How it is checked

- Unit tests: no distortion inside the HUD glass and never above the limit; the eyes stay inside the canopy at 9 G;
  the same movement at 30 and 240 fps; everything off at 0%; breath rate and loudness follow G.
- Screenshots of all three jets: sun ahead, to the side, behind the frame, low sun, dusk; at least two rounds of
  looking and fixing. Before and after with a straight horizon, to judge the bending.
- Rendered sound files checked for level and clipping. **How it feels and sounds needs the player's own judgement.**
- Frame cost on this computer's GPU: target at most 0.3 ms extra on High at 720p. llvmpipe is not set up here, so
  the reference software renderer stays unmeasured unless it is installed.

## 5. Not included

VR, head tracking hardware, rain or ice on the canopy, and modelled glass panes with scratches for the F-15C and
F/A-18C (their cockpit models have none; they still get distortion and glare).

All strengths are set by eye and will be marked as estimates.
