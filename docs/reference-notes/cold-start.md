# Starting a cold jet

Notes behind `sortie-sim/src/systems.rs` and the `start:` block of each `aircraft.ron`.

## What the sources say

No technical order or NATOPS manual was read. What is public and could be found is second hand: simulator checklists and
forum posts, read as search extracts on 2026-12-23. Every figure below is therefore marked `estimated` in the data.

| Fact | Figure found | Used here | Source |
| --- | --- | --- | --- |
| F-16: fuel on (throttle to idle) | 20% rpm at the least | 20% | [1], [2] |
| F-16: starter lets go | about 50 to 55% rpm | 55% | [1], [3] |
| F100 engine, F-15: starter lets go | 50% core speed | 55% | [4] |
| F-15: throttle to idle | 20% rpm | 20% | [5] |
| F-16: emergency power unit | 10 to 15 min; elsewhere 17 min | 10 min | [6], [7] |

Not confirmed by anything found, so plain estimates:

- the F/A-18C's 10% rpm for the fuel, and every figure of the F-22A and F-35A
- the seconds that cranking and running up take
- the height above which the starter does not work (6,100 m)
- how long the battery lasts (10 min)
- the core speeds that drive the generator (50%) and give full hydraulic pressure (40%)

## The model

1. **Battery.** Feeds lamps, engine gauges, the spark and the flight computer. If it is empty, the ground crew brings a power
   cart after 20 s.
2. **Starting unit.** Jet fuel starter, auxiliary power unit or integrated power package, with a switch of its own in every jet but the
   F-16C. It must run up first; the F-15C's needs one of two pressure bottles for each try.
   **Starter.** Brings the core to the crank speed in a fixed time and holds it there. It stops at 55% rpm, after 60 s, or
   without battery.
3. **Fuel.** Lights if there is spark and the core turns fast enough. Too early, the start hangs: it burns, but does not
   speed up until the fuel is cut.
4. **Run-up.** From light-off to idle at a steady rate. Then the engine is the ordinary one.
5. **Generator.** From 50% rpm, feeds the screens, HUD, radar and weapons, and charges the battery.
6. **Hydraulics.** Pressure follows core speed, up in 3 s and down in 8 s. Surfaces, nosewheel and gear need it; the surfaces of the F-35A are electric.

In the air a dead engine turns in the wind, more with Mach number, and the emergency unit feeds flight controls,
up-front panel and lamps for 10 min. Screens, HUD, radar and weapons come back with the engine (D-956).

## What is simpler than the real jet

- One starter serves both engines of a twin, so they start in turn. With "Cockpit systems" at Assisted the helper runs the starting
  unit; at Full the pilot does.
- The checklist starts the right engine first, as the F-15 procedure in [5] does. That is second hand, and the same order
  for the other twins is a guess. By hand either may come first.
- One running engine gives full pressure to the hydraulic systems that it drives (`systems.ron`).
- The F-16's generator has no switch of its own in the real jet; the game adds one so that the step can be seen.
- No inertial alignment, no flight control test, no hot start.

## Sources

1. [Falcon BMS checklist, uploaded to Scribd](https://www.scribd.com/document/680876018/Print-t-o-Bms1f-16cm-1cl-1)
2. [DCS forum: a question about the starting procedure](https://forum.dcs.world/topic/284645-a-question-about-the-starting-procedure)
3. [Falcon BMS forum: ramp start](https://forum.falcon-bms.com/post/4502)
4. [NASA report on the F100 engine](https://ntrs.nasa.gov/citations/19840010135); which of the NASA reports in the search held the line was not checked
5. [DCS forum: F-15 engine start sequence](https://forum.dcs.world/topic/319004-f-15-engine-start-sequence)
6. [MiGFlug: F-16 emergency power unit](https://migflug.com/afterburner/f-16-emergency-power-unit-epu-hydrazine-h-70-explained/)
7. [US Air Force photo caption, Shaw AFB](https://www.shaw.af.mil/News/Photos/igphoto/2001809785/)
