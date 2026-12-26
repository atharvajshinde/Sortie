# Cockpit simulation plan (0.7.0)

0.7.0 is about one thing: every switch, gauge, lamp and screen in all six jets has a working system behind it. The aim is to come
close to DCS World in what the player can do and what can go wrong.

Status: 2026-12-26. The user has chosen the subject and that it covers every jet. All 13 stages are built (D-948 to D-1060). Left is what needs a person with a PC: see the end of section 12. The release itself waits for the user. Android is paused.

**Start here in a new session:** read sections 1 to 4, look at the table in section 12 for the first stage that is not done, and
build that stage. Update the table and the status line in the same commit as the work. The branch is
`claude/loving-meitner-tp9qpc`; `main` is still 0.6.0 and does not have this file.

## 1. What "simulated" means here

A control is done when all five hold:

1. Moving it changes something in `sortie-sim`, not only a lamp.
2. The effect depends on the systems that feed it. A pump without power does not pump.
3. The player can see, hear or feel the result.
4. It can fail, and the failure looks like one.
5. A test moves it and checks the result.

Knobs that only set a loudness or a brightness need 1 to 3 and 5. No control may stay `simulated: false`. One that has no sensible
effect in this game (a coding key, a data loader) gets the nearest honest one: a lamp, a test, a status line, or data that is wiped.

**Close to DCS** means depth of systems, procedures, failures and modes. It does not mean a copy:

- Exact menus of the real avionics are not public in full, and copying another simulator's is not allowed.
- F-22A and F-35A: hardly anything about their systems is public. Their cockpits follow general knowledge of modern jets,
  and every such figure is marked as estimated.
- XF-15: fictional. It takes the F-15C's systems plus canards, turning nozzles and test recording.

## 2. Where we are

Counted in `data/aircraft/*/cockpit_controls.ron` on 2026-12-26:

| Jet | Controls | Working, without screen buttons | Screen buttons | Without a function |
|---|---|---|---|---|
| F-16C | 200 | 18, and 6 covers | 40 | 136 |
| F-15C | 169 | 20, and 2 covers | 40 | 107 |
| F/A-18C | 195 | 20, and 3 covers | 40 | 132 |
| F-22A | 189 | 20, and 1 cover | 40 | 128 |
| F-35A | 77 | 19, and 1 cover | 10 | 47 |
| XF-15 | 166 | 17, and 2 covers | 40 | 107 |
| **All** | **996** | | **210** | **657** |

The covers counted here lie over switches that have no function yet. Section 13 names every control without one.

| Area | Already simulated | Missing |
|---|---|---|
| Electrics | None, battery or full; battery and emergency unit run down (`systems.rs`) | Separate generators, buses, breakers, which device hangs on what |
| Start | Starter, fuel, spark, hung start, run-up, one starter for both engines | JFS or APU as a machine, crossbleed, external power, hot start |
| Fuel | One number, `fuel_kg`; starving at negative G; a leak | Tanks, pumps, transfer, balance, external tanks, dumping, refuelling |
| Hydraulics | One pressure for the whole jet | Two systems, who feeds what, accumulators |
| Air and oxygen | Nothing | Cabin pressure, temperature, oxygen, anti-G suit supply |
| Engine | Core speed, afterburner, nozzle, temperature, health | Oil, fire bottles, backup control, anti-ice, bleed air, stalls |
| Flight controls | Normal and direct law, limiters | Trim, autopilot, flap switches, self-test, per-channel failures |
| Navigation | Next point of the mission on the HUD | Steerpoints, TACAN, ILS, alignment, drift, keypads |
| Sensors | One radar for all jets, 35 km, no modes; warning receiver | Modes, antenna control, per-jet radar, jamming, targeting pod |
| Stores | AIM-9, AIM-120, bombs, gun | Stations by hand, jettison, fuses, tanks, launch settings |
| Radio | Crew and wingman speech | Channels, volume, guard, IFF |
| Damage | Structure, fuel leak, smoke, fire, one flag for degraded controls | Hits on named parts of named systems |

## 3. Rules for this work

- **Two ways to fly.** Settings, Flight, "Cockpit systems": `Assisted` (default) and `Full`. In both the same systems run. In Assisted
  the jet's helper sets every switch that the player does not touch, so the game flies as in 0.6.0. In Full nobody helps, and
  failures from wrong handling are on. Automatic start stays available in both.
- **Nothing changes for a jet with everything set right.** The performance and flight tests must keep their present results.
  `with every switch in its flight position` stays the promise at the top of `systems.rs`, and a test keeps it.
- **Same input, same flight.** Systems run in the fixed 120 Hz step with no clock, no random source outside the sim's seed and no hash order.
- **Data, not code, for each jet.** One set of systems in `sortie-sim`; what a jet has is in `data/aircraft/<id>/systems.ron`. Every figure has a
  source or `estimated: true`.
- **Sources.** Only documents that were openly published for everyone: NASA and NTSB reports, makers' brochures, museum and Air Force pages,
  patents, textbooks. No manual with a distribution or export limit, even if a copy is on the web. Nothing from DCS or Falcon BMS: no text,
  data, screen layout or artwork. Notes in own words in `docs/reference-notes/`, with links.
- **No picture from outside.** Screens are drawn by code, as now.
- **Money for frames.** The systems of all jets in a 16-jet fight may take at most 0.10 ms of a frame in total, and the displays no more than today plus
  10%. Both are targets of this plan, to be measured in stage 1 and after every stage.
- The usual project rules hold: `docs/decisions.md` (next number D-948), clippy without warnings, no `unwrap()` outside tests, `DESIGN.md`.

## 4. How it is built

### 4.1 Names for the controls

- Built in stage 0. A dead control was called `ns_12`, a number that changed with the model. Now every control has a lasting id such as `fuel_transfer`.
  The same function has the same id in every jet, although its printed label differs.
- Stops keep their names and differ between jets (`auto`, `norm`, `on`), so a reader in the game goes by the name of the stop, never by its number.
- When a stage gives a control its function, add its id to `SIMULATED` in `cockpit_controls.py` and write the lists again (`--controls-only`).
- The ids are given in the Blender scripts (`cockpit_controls.py`, `cockpit_f16c.py`, `cockpit_twins.py`, `cockpit_stealth.py`), because
  `cockpit_controls.ron` is written by them. `pip install bpy` gives Blender's module here, and the scripts write the same lists with it as before. No full bake has been tried.
- The nodes were renamed inside the `.glb` files instead of baking again, so geometry and textures are the same bytes (D-949).
- The files hold two models a jet, High and Potato. Both need the same names.

### 4.2 Positions

- `Panel` in `sortie-sim` (`systems/panel.rs`, built in stage 1): the position of every control that has a function, one byte each, knobs from 0 to 250. It has
  replaced `Switches`. `panel.on(Switch::Battery)`, `panel.fuel(side)` and the like keep strings and indexes out of the systems.
- To give a control its function, add a row to the table of `switches!` there: id, names of its stops, position in flight, position parked.
- `Role` in `sortie-app/src/cockpit/role.rs` shrinks to what is not a plain position: weapon choice, screens, covers.
- A keyboard or gamepad command moves the same control, so the switch in the cockpit always shows the truth.
- Covers must be open before their switch moves, springs let go, and magnetic switches (starter, autopilot) drop when their condition ends.

### 4.3 The systems

`crates/sortie-sim/src/systems.rs` becomes a folder:

| File | Holds |
|---|---|
| `mod.rs` | `Systems`, order of the steps, link to `step_aircraft` |
| `panel.rs` | Positions and their readers |
| `electrics.rs` | Generators, battery, converters, buses, breakers |
| `fuel.rs` | Tanks, pumps, valves, transfer |
| `hydraulics.rs` | Systems A and B, accumulators, consumers |
| `air.rs` | Bleed air, cabin pressure and temperature, oxygen, suit |
| `start.rs` | JFS, APU, IPP, external power |
| `engine_control.rs` | Oil, backup control, anti-ice, fire and bottles |
| `controls.rs` | Trim, flap switches, channels, self-test |
| `autopilot.rs` | Holds and steering |
| `navigation.rs` | Alignment, drift, steerpoints, TACAN, ILS |
| `defence.rs` | Dispenser, jammer, warning receiver settings |
| `stores_panel.rs` | Stations, fuses, jettison |
| `faults.rs` | What is broken, from damage or wrong handling |
| `helper.rs` | The assistant that sets switches in Assisted |

- **Every device asks one question:** `bus.live(Bus::X)`, `hydraulics.pressure(System::A)`, `air.bleed()`. No device looks at a switch of another system.
- **Order in a step:** faults, electrics, start, engine control, fuel, hydraulics, air, controls, autopilot, navigation, sensors, stores. Loops (a
  pump needs power, the generator needs the engine, the engine needs the pump) use the value of the step before.
- **Slow things run slowly.** Tanks, temperatures and drift run every 12th step (10 Hz), jets offset from each other.
- **Computer pilots** run the same systems with the helper on, so damage hurts them alike. If the budget breaks, jets beyond 20 km fall
  back to a short form.

### 4.4 What it touches elsewhere

| Where | Change |
|---|---|
| `aircraft.rs` | Fuel weight from tanks, balance, control power for each surface, thrust limits |
| `damage.rs`, `breakup.rs` | A hit has a place; the place names the parts in it |
| `sensors.rs`, `missile.rs`, `radar_missile.rs` | Modes, power and settings before a lock or a launch |
| `sortie-render/src/avionics.rs`, `cockpit_displays.rs` | More state, more pages; split the 1,246 lines into one file for each kind of page |
| `sortie-app/src/films.rs` | Film stores control changes as (time, id, position) instead of the 16-bit word. New format version; old films are refused as already happens at a version change |
| `sortie-net` | Now every online jet has its systems running and only the parking brake is sent. Send control changes as reliable events, run systems on the server, return the owner's system state at a low rate. `PROTOCOL_VERSION` goes from 13 to 14 |
| `sortie-script` | Missions can read and set controls, load a fault, and wait for a state |
| `sortie-audio` | Pumps, valves, relays, APU, air flow, warning tones and voice |
| `sortie-input` | Commands for the controls that matter in a fight; all others by mouse |

## 5. Electrics, start and lights

**Electrics**

- Sources: main generator for each engine, standby or emergency generator, battery, external power.
- Buses: main, essential, emergency, battery. Every lamp, screen, pump, valve and radio names its bus in `systems.ron`.
- Load: each device draws power. One generator of a twin carries the essentials and, with the bus tie closed, everything within its limit.
- Generators trip on a fault or overload and can be reset once. Buses come and go with visible effect: screens go dark one group at a time.
- F-16C: the emergency power unit starts by itself or by its switch, uses hydrazine or bleed air, and keeps the flight computer alive.

**Start**

- F-16C: JFS from two bottles, START 1 and 2; bottles refill from the hydraulic system.
- F-15C and XF-15: JFS with its own switch, then each engine, right first.
- F/A-18C: APU with its own switch, crank right, bleed air to the left.
- F-22A: APU. F-35A: IPP, more automatic than all others.
- External power through the ground crew. Fuel too early or weak air gives a hot or hung start that can hurt the engine.

**Lights**

- Position, formation, strobe, flood, instrument and console lights, each on its bus with its own dimmer. Lamp test. Warning lamps keep
  full brightness by day.
- Formation strips and the strobe are visible from outside, for others online too.

## 6. Fuel, hydraulics, air and engine

**Fuel**

- Tanks for each jet: forward and aft or numbered, wing, external. Weight and centre of gravity follow the tanks.
- Pumps feed the engine; with dead pumps gravity still feeds up to an altitude and power limit.
- Transfer order, balance pump or switch, dump with a stop level, bingo setting with its warning, a gauge that shows the tank chosen by the knob.
- A leak empties the tank that was hit. Crossfeed can save the rest or lose it.
- Air refuelling: the door or probe moves and the lights come on. A tanker to connect to is a stretch goal (section 11).

**Hydraulics**

- Two systems (three in the F-15C with utility), each with its engine pump. `systems.ron` says which surface, gear, brake, gun, door and hook hangs on what.
- Losing one slows some surfaces; losing both ends control unless the emergency pump runs.
- Emergency gear, hook and brakes from accumulators with a counted number of uses. Anti-skid can be switched off and tyres then lock.

**Air and oxygen**

- Bleed air from the engines, valves for each source. It feeds cabin pressure, cooling, windscreen, canopy seal and suit.
- Cabin altitude by a published style of schedule. Lost pressure at altitude fogs the canopy for some seconds.
- Oxygen supply, mixture and quantity. Without it above about 3,000 to 4,000 m the pilot fades: colours, tunnel, loss of consciousness, in times that get
  shorter with height. It joins the G effects that exist.
- Hot avionics without cooling shut down after minutes. The canopy ices or fogs without defog.

**Engine**

- Oil pressure and temperature, vibration, fuel flow, inlet and core temperature.
- Digital control with a backup: less thrust, no or limited afterburner, no stall protection.
- Compressor stall from high angle of attack at low speed with fast throttle in backup; relight in flight with wind or starter.
- Anti-ice for engine, probe and windscreen. In icing cloud, without it: thrust loss, false airspeed. The clouds are already in the sim.
- Fire: warning lamp, fuel off, bottle. A fire that is left alone destroys lines nearby, then the jet.

## 7. Flight controls and autopilot

- Trim in three axes, and take-off trim. The fly-by-wire jets trim G or rate as they really do.
- Flap switches, leading-edge lock, probe choice, G and angle limits by stores (F-16C `CAT`), override, automatic ground recovery.
- Self-test before taxi: surfaces move in order and the lamp shows the result. A failed channel can be reset.
- Vectoring obeys its switch (F-22A). The XF-15 has no switch for nozzles or canards: those labels are on its CAMERAS panel.
- Autopilot: hold attitude, altitude, heading; follow steerpoints; automatic throttle for approach in the F/A-18C. It lets go at the stick force, bank and
  angle limits and drops its switch.
- Terrain following only where a jet of this game had it; where a switch exists without it, the switch runs a radar altimeter warning.

## 8. Navigation, radio and the up-front panel

- Inertial alignment: normal or stored heading. Fly before it is ready and the position drifts. Satellite navigation corrects it.
- Steerpoints from the mission, editable: position, height, time over target, mark points. The map and HUD show the chosen one.
- TACAN and ILS from beacons at the airfields of the map, with range, line of sight and a Morse identity.
- Course and heading knobs move the horizontal indicator. Standby instruments run without main power.
- Radio altimeter with a low warning. Clock and stopwatch.
- **F-16C:** keypad (ICP) and data display (DED) with pages STPT, CRUS, TIME, MARK, FIX, A-CAL, ALOW, T-ILS, LIST, COM 1, COM 2, IFF.
- **F-15C, XF-15:** up-front panel with six side keys, menus and data entry.
- **F/A-18C:** up-front panel with five option windows and function keys.
- **F-22A:** its panel with function keys. **F-35A:** touch keys and the wide screen.
- Radios: two sets with channels, volume, guard, secure voice. Tower, wingman and mission speech come over the right channel and are lost on a wrong one.
  In Assisted the channel is always right. Reply of the IFF decides whether friends see you as a friend on their radar.

## 9. Radar, screens, defence and stores

**Radar and sensors**

- Each jet gets its own radar: range, scan width, bars, turn rate, in `systems.ron`. It continues stage 3 of `docs/radar-plan.md`.
- Modes: search with several targets, track while scan, single target, close combat (HUD, vertical, boresight). Antenna height and width by hand.
- Targets flying across the beam can hide in the ground clutter. Jamming shows a direction without a range until close in.
- Ground modes: ranging, ground map from the real terrain, moving targets at sea and on roads.
- Targeting pod or built-in sensor for jets that carry one: picture from the game's own renderer in a small target, laser for the bombs. High and Medium only;
  Potato shows a drawn symbol.
- Data link: contacts that wingmen see.

**Screens**

- Every page has the button labels it obeys, on every jet's own layout. Brightness, contrast, symbols and gain work.
- Pages: horizontal situation, radar, stores, engine, fuel, hydraulics and electrics, flight controls, faults with a list, checklists, warning receiver, map, sensor, test.
- F-16C: format choice and swap by its buttons. F/A-18C: TAC and SUPT menus, the lower display with its 20 buttons. F-22A: threat and lower display with 20
  buttons each. F-35A: free division of its wide screen.
- HUD: power, brightness, declutter, velocity vector and height choices from their switches; reticle by hand.

**Defence**

- Dispenser: counts, programs, modes manual, semi and automatic. Jammer: warm-up, standby, transmit, and it gives the jet away.
- Warning receiver: volume, priority, launch, height filter, symbol for each radar. Missile warning where the jet has it.
- Decoy and jammer obey the ground and master arm locks.

**Stores**

- Station by station: ready, hung, empty, selected. Weapon needs power, cooling (AIM-9 seeker) or warm-up time.
- Bombs: number, spacing, fuse, release by the computer or by hand. Selective, emergency and ground jettison with everything that falls off.
- Gun: rounds, rate, hydraulic or electric drive. Doors of the bays by hand in F-22A and F-35A.
- External tanks as a load for every jet that carries them, with drag, weight and fuel transfer.

## 10. Failures, warnings and procedures

- Each jet has a map of its inside: boxes in body axes, each with parts (left generator, pump B, forward tank, radar, flight computer channel 2). A bullet or
  fragment that crosses a box can break them. One hit, one cause, visible consequences.
- Wrong handling breaks things too in Full: overheated starter, overspeed flaps, over-temperature, landing gear above its speed.
- Random failures: off by default; a setting and missions can switch them on.
- Master caution, warning lamps, fault list and spoken warnings follow the systems. Pressing the caution lamp acknowledges, it does not repair.
- The checklist card grows from the start to the whole flight: before taxi, before take-off, descent, landing, shutdown, and emergencies. For a
  failure it offers the right page. The key that does the next step stays.
- Training missions: electrics and start, fuel, navigation, radar, defence, emergencies. One for each subject, flown in any jet where it makes sense.

## 11. Order of the work

Each stage covers all six jets before it counts as done. F-16C first in each stage, since it has the most controls. Each stage ends with a jet that
flies, passes every test and could be released.

| Stage | Content | Done when |
|---|---|---|
| 0 | Sources and notes for each system; lasting ids for all 657 controls; `systems.ron` draft for each jet | A test finds no `ns_` id and the same id in both models |
| 1 | `Panel`, new film format, timing measured | All flights of the tests end as before |
| 2 | Setting Assisted / Full, helper, electrics, start machines, lights | Every electrical device goes out with its bus, in a test for each jet |
| 3 | Fuel, external tanks | Fuel is neither made nor lost: sum of tanks, burn, leak and dump agrees |
| 4 | Hydraulics, gear, brakes | Losing each system gives the list of losses in `systems.ron` |
| 5 | Air, oxygen, engine, ice, fire | Cold start, relight, fire and lost pressure each flown in a test |
| 6 | Trim, flight control panel, autopilot | Autopilot holds height within 30 m for 10 minutes in every jet |
| 7 | Navigation, up-front panels, radios | A flight over five steerpoints and an ILS landing on instruments alone, flown by test |
| 8 | Screens split into files; new pages, brightness and layout for each jet | Every screen button of every jet changes its page or is unlabelled |
| 9 | Radar modes, sensor, data link, defence | Fights of the missions still end within their present limits in Assisted |
| 10 | Stores panel, jettison, fuses, bay doors | Every store of every jet can be released, jettisoned, and refuses without power |
| 11 | Failures by place of the hit, warnings, checklists | Each part of each jet broken once by a test, with its lamp and its consequence |
| 12 | Online: control events, systems on the server, protocol 14 | Two jets online with different switch positions agree on both sides under loss and delay |
| 13 | Sound, training missions, README, website, release | Section 12 checklist |

**Stretch, only if all else is done:** tanker aircraft and connecting to it, landing on a ship, failures of single breakers, a kneeboard with notes.

**Risks**

| Risk | Answer |
|---|---|
| Too large for one release | Stages stand alone. If the user wants a release earlier, cut after a finished stage, never in the middle |
| Beginners get lost | Assisted is the default and is tested as the way most people fly |
| Old missions break | The helper sets the switches; every mission is flown by the computer in the tests |
| Flight model drifts | Performance tests run after every stage; figures may not move |
| Names in the models | Section 4.1 has two ways |
| Wrong facts about the real jets | Sources in the notes, `estimated` where there is none, and no claim of accuracy in the texts |
| Touch screens | The new switches are reached by tapping in the cockpit; no other Android work until the user asks |

**Decisions made for the user, to be changed on request:** Assisted is the default; random failures are off; computer pilots use the same systems;
old films cannot be played; the online version changes, so 0.6.0 and 0.7.0 cannot play together.

## 12. Progress and release checklist

| Stage | State | Commit | Notes |
|---|---|---|---|
| 0 | Done | see `git log` | Ids, notes in `docs/reference-notes/cockpit-systems.md`, `systems.ron` for each jet with `systems/spec.rs`. The flight does not read `systems.ron` yet |
| 1 | Done | see `git log` | `systems/panel.rs`, film format 6. Every state of a cold start and of a fight is the same to the last bit as before, in all six jets. Setting and helper moved to stage 2 (D-954) |
| 2 | Done | see `git log` | `systems/{electrics,start,helper}.rs`; the flight reads `systems.ron`. 581 controls are still without a function. Of the lists in section 13, electrics leave FLCS PWR, MAX PWR and TEST of the F-16C (stages 4, 5 and 11), GPS and DL (stages 7 and 9) |
| 3 | Done | see `git log` | `systems/fuel.rs`; loadout `long_range` with full tanks for the F-16C, F-15C, F/A-18C and F-22A. 559 controls are still without a function. Left for later: a bingo setting has no control of its own, so it comes with the up-front panels (stage 7); dropping tanks, those in the F-16C's body mesh too, with the stores panel (stage 10); no slipway door is modelled, only the F/A-18C's probe moves outside |
| 4 | Done | see `git log` | `systems/hydraulics.rs`: up to three systems, brakes with accumulator and channels, tyres, emergency release, launch bar, horn. 549 controls are still without a function. Left for later: a hit does not yet empty the system it struck (stage 11, and stage 12 for online games, where the server would have to tell the client); the launch bar is not modelled outside; the F-16C's FLCS PWR, MAX PWR and TEST wait for stages 5, 6 and 11 |
| 5 | Done | see `git log` | `systems/air.rs` and `systems/engine_care.rs`. 465 controls are still without a function. Left for later: gauges for oil temperature, vibration and oil pressure need the engine pages (stage 8); a sound for the suit test (stage 13); online the oxygen and fire switches do nothing until stage 12 |
| 6 | Done | see `git log` | `systems/flight_control.rs`. 415 controls are still without a function. The autopilot has the key `9`, since only the F-16C and the F/A-18C have a switch for it. Left for later: a chosen heading for HDG SEL and a set height for the radar altimeter (stage 7), voice for ALTITUDE (stage 13) |
| 7 | Done | see `git log` | `systems/{navigation,radios,up_front}.rs`, beacons in `terrain.ron`. In a test every jet flies five steerpoints with the autopilot and lands on TACAN and the landing system alone. 217 controls are still without a function. Left for later: the F-35A has no keys of its own, so its pages come with the free division of its touch screen, and the course needle with the page of the horizontal situation (both stage 8; until then the HUD marks the chosen heading); WX of the F-16C and the volume of TF (stages 8 and 9); HOT MIC, IFF ANT SEL (stage 9); whether friends in an online game see a jet that does not answer (stage 12) |
| 8 | Done | see `git log` | `displays.ron` of each jet says what the 5 or 20 buttons of a screen do; `cockpit_displays/` is split into files. Eight new pages: horizontal situation with course needle, map, fuel, flight controls, faults, checklist, threats, self-test. F/A-18C and F-22A have live lower screens and the F-22A a live threat screen. A test pushes every button on every page and menu of every jet. 88 controls are still without a function. Left for later: the page of the sensor and the raster picture on the HUD, WX of the F-16C, the cameras of the F-35A (stage 9); the F-35A cannot type a frequency or a channel, since its cockpit has no digits |
| 9 | Done | see `git log` | `systems/{radar,defence}.rs`, `echo.rs`, the page of the camera (`sensor.rs` of the renderer) and `session/sensors.rs`. Seven radar modes, data link, dispenser, jammer, warning receiver with symbols and its own sound, ground map, ships that move, camera and laser, picture on the HUD of the F-16C, night camera of the F-35A. 38 controls are still without a function. Not built: vehicles that move on roads, since the game has none; bombs that follow the laser. Left for later: which of these switches go over the network (stage 12) |
| 10 | Done | see `git log` | `systems/armament.rs`, `session/weapons.rs`, `session/test_kit.rs`. Power, cooling and warm-up, two bombs with spacing and fuse, release by the computer, three ways of jettison, hooks that hang, doors by hand, a gun for each jet, and the F-16C's tanks come off. **No control is without a function any more.** A test throws every kind of store off every loadout of every jet, and shows that it stays on without power. Left for later: what makes a hook hang (stage 11), the same switches online (stage 12), a sound for a jettison (stage 13) |
| 11 | Done | see `git log` | `systems/faults.rs`, `session/procedures.rs`. A map of parts in each jet, hits and warheads that break the right one, wrong handling, random failures, faults, lamps and master caution, 15 pages of checklists, functions for missions. Tests break each part of each jet once and look for what no longer works, the caution, the line in the list and the lamp. Left for later: faults online (stage 12), spoken warnings (stage 13) |
| 12 | Done | see `git log` | `sortie-net/src/cockpit.rs`, `systems/exchange.rs`, protocol 14. Every switch, the systems, faults, jettison, dispenser and jammer work online; lamps and identity are seen by others. Tests let two jets with different switches agree on a good, a bad and a hostile link, break parts on the server, and work the cockpit of the app against a server. **Not tried between two real computers.** |
| 13 | Done | see `git log` | The jet speaks (10 calls), the instructor has 31 new lines, and starter turbine, fuel pumps and cabin air are heard. Six training flights, each won by a test. Pages of all jets looked at on all three quality levels, which led to sharper letters (D-1060). README, website and version 0.7.0. **Nobody has listened to the new sounds and voices, and there is no release yet.** |

Before the release, each item for all six jets:

- [x] No control with `simulated: false` (the count in the test `ids_say_what_a_control_does` is 0)
- [x] Every control moved by a test, with its effect checked (`session/every_control.rs`: whatever a pilot sees, hears or feels must differ)
- [x] Cold start by clicks in Full and in Assisted, and the lists up to shutdown in Full (`panel.rs`, `procedures.rs`; by tests, not by a person)
- [x] Every emergency page of the checklist worked through after its part broke (`the_key_works_through_every_list`; by a test, not by a person)
- [x] Pictures of every screen page looked at on all three quality levels
- [x] `docs/perf-log.md` has the cost of systems and screens
- [x] Films, online play and the missions pass (the automatic tests; no game between two real computers)
- [x] Texts say what is estimated

Not checked yet, because it needs a person with a PC:

- Listening to the jet's voice, the instructor's new lines and the three new cockpit sounds.
- The frame rate in the cockpit on a real graphics card; every figure so far is from software rendering.
- An online game between two computers over the new protocol 14.
- Flying a cold start, a landing and an emergency by hand.

Checks that a session without a graphics card cannot do: frame rate on a real card, sound by ear, comfort of the mouse on small switches. The user has only cloud
sessions and a phone at the moment, so these stay open until someone with a PC tries a build.

## 13. Every control without a function

Printed labels as in `cockpit_controls.ron`, sorted by the system that will drive them. Covers are left out; they belong to their switch. `x2` marks a label
that appears twice; stage 0 finds which is which by its place in the cockpit. 
Stage 0 has given each an id, listed in `cockpit_controls.ron`; some guesses here were wrong and are corrected
(`docs/reference-notes/cockpit-systems.md` says why).

### F-16C (136)

- **Electrics and start:** EPU/GEN; FLCS PWR; ON; OFF; MAX PWR; MAL & IND; TEST
- **Lights:** ANTI-COLL; FLASH; FORM; MASTER; AR LT; INSTR; DATA; FLOOD CON; FLOOD INS; MAL IND
- **Fuel:** FUEL QTY; FUEL XFR
- **Hydraulics, gear, brakes:** BRAKES; SKID; DN REL; HORN SIL
- **Air and oxygen:** TEMP; SOURCE; OXY QTY; OXYGEN EMER; OXYGEN DILUTER; OXYGEN SUPPLY; ANTI-G TEST
- **Engine:** ENG CONT; AB RESET; FIRE & OHT; ANTI-ICE; Throttle FRICTION
- **Flight controls and autopilot:** PITCH; ROLL; ADV MODE; ADV MODE TF; ROLL TRIM; YAW TRIM; TRIM/AP; PITCH TRIM wheel; ALT FLAPS; FLYUP; FLCS; LE FLAPS; BIT; PROBE; CAT
- **Navigation and up-front:** 1 T-ILS; 2 ALOW; 3; 4 STPT; 5 CRUS; 6 TIME; 7 MARK; 8 FIX; 9 A-CAL; LIST; 0 M-SEL; ENTR; RCL; SEQ / RTN data control; F-ACK; WX; ILS / TCN; HDG; CRS; INSTR; Attitude indicator PITCH TRIM; INS; GPS; UFC; MMC; RDR ALT; CAUT RST
- **Radar, HUD and screens:** RET DEPR; BRT; CONT; FLIR; GAIN; FCR; VV/VAH; ATT/FPM; DED DTA; DEPR RT; CAS; ALT; DAY; MFD; DL; Left display, GAIN; Left display, SYM; Left display, BRT; Left display, CON; Right display, GAIN; Right display, SYM; Right display, BRT; Right display, CON; Fuel flow panel knob
- **Defence:** SHIP; T; Threat warning DIM; RF; ECM ENBL; JMR; MWS; CMDS MODE
- **Stores:** A-G; LASER; ALT REL; EMER JETT; GND JETT; L HDPT; R HDPT; ST STA
- **Radio and sound:** COM1; COM2; IFF; IFF IDENT; COMM 1; COMM 2; SEC V; MSL; TF; THREAT; INTERCOM; TACAN; ILS; HOT MIC; IFF ANT SEL; ANT SEL; ZERO; PLAIN; VMS

### F-15C (107)

- **Electrics and start:** R GEN; L MASTER; R MASTER; JFS; EMER GEN; EXT PWR
- **Lights:** NOSE LT; LAMP; FORMATION; ANTI-COLL; VERT TAIL; INSTR; FLOOD; WARN; CHART
- **Fuel:** FUEL QTY; WING; CTR; DUMP; SLIPWAY
- **Hydraulics, gear, brakes:** ANTI-SKID
- **Air and oxygen:** TEMP; FLOW; SOURCE; MODE; WINDSHLD; OXYGEN EMER; OXYGEN 100%; OXYGEN SUPPLY; ANTI-G TEST
- **Engine:** FIRE EXTINGUISHER; L EEC; R EEC; L ENG; R ENG; PITOT; Throttle FRICTION
- **Flight controls and autopilot:** T/O TRIM; RATIO; PITCH x2; YAW; ROLL; BIT; FLY-UP
- **Navigation and up-front:** F-ACK; Up-front left key 1; Up-front left key 2; Up-front left key 3; Up-front right key 1; Up-front right key 2; Up-front right key 3; 1; 2; 3; 4; 5; 6; 7; 8; 9; 0; CLR; SHF; MENU; Attitude indicator PITCH TRIM; HDG; CRS; STEER; INS; UPDATE; WAYPOINT; ENTER
- **Radar, HUD and screens:** POWER; RANGE; ELEV; MODE; Left display, GAIN; Left display, SYM; Left display, BRT; Left display, CON; Right display, GAIN; Right display, SYM; Right display, BRT; Right display, CON
- **Defence:** MODE (CMD panel); DISP; RWR; ICS; EWWS; SET
- **Stores:** EMER JETT
- **Radio and sound:** I/P; IFF IDENT; RADIO 1; RADIO 2; CREW; MSL; TEWS; ILS; TCN; MASTER; MODE 1; MODE 3; MODE 4; REPLY
- **Seat:** SEAT ADJ

### F/A-18C (132)

- **Electrics and start:** R GEN; GEN TIE; APU
- **Lights:** FORMATION; STROBE; ID LT; INSTR; FLOOD; WARN; CHART; BRT
- **Fuel:** PROBE; WINGS; CTR; DUMP
- **Hydraulics, gear, brakes:** BRAKE; LAUNCH BAR; HOOK BYP
- **Air and oxygen:** OBOGS; FLOW; MASTER; MODE; TEMP; SUIT; PRESS; DEFOG; WINDSHLD; OXYGEN EMER; OXYGEN 100%; OXYGEN SUPPLY; ANTI-G TEST
- **Engine:** ENG FUEL; TEST (fire); ENGINE; PITOT; Throttle FRICTION
- **Flight controls and autopilot:** A/P; FLAP; RUD TRIM; RESET; T/O TRIM; BIT
- **Navigation and up-front:** F-ACK; 1; 2 N; 3; 4 W; 5; 6 E; 7; 8 S; 9; CLR; 0; ENT; Option key 1; Option key 2; Option key 3; Option key 4; Option key 5; TCN; ILS; D/L; BCN; INS
- **Radar, HUD and screens:** RADAR; FLIR; Left display, GAIN; Left display, SYM; Left display, BRT; Left display, CON; Right display, GAIN; Right display, SYM; Right display, BRT; Right display, CON; Lower display, button 1 to 20; Lower display, GAIN; Lower display, SYM; Lower display, BRT; Lower display, CON
- **Defence:** DISP; ECM; ALE; XMIT; RCV; STBY
- **Stores:** A/G; EMER JETT; SEL JETT; AUX REL; LASER; CTR; LI; RI; LO; RO
- **Radio and sound:** ILS x2; TCN; IFF; IFF IDENT; COM 1; COM 2; ICS; RWR; WPN; RELAY; G XMIT; CRYPTO; MODE; FILL; VOLUME; ZEROIZE

### F-22A (128)

- **Electrics and start:** APU; R GEN
- **Lights:** FORMATION; ANTI-COLL; REFUEL; FLOOD; CONSOLE; DISPLAY; KEYS; WARN
- **Fuel:** AIR REFUEL; TANKS; DUMP
- **Hydraulics, gear, brakes:** ANTI-SKID
- **Air and oxygen:** TEMP; FLOW; SUIT; OXYGEN EMER; OXYGEN 100%; OXYGEN SUPPLY; ANTI-G TEST
- **Engine:** FIRE EXTINGUISHER; PROBES; ENGINES; Throttle FRICTION
- **Flight controls and autopilot:** BIT; VECTOR; YAW TRIM; RESET; STICK; HAND; OVRD; RECOVER
- **Navigation and up-front:** F-ACK; 1; 2; 3; 4; 5; 6; 7; 8; 9; 0; NAV; TCN; ILS; ENT; CLR; Yellow key; LOAD
- **Radar, HUD and screens:** Left display, GAIN; Left display, SYM; Left display, BRT; Left display, CON; Right display, GAIN; Right display, SYM; Right display, BRT; Right display, CON; Threat display, button 1 to 20; Threat display, GAIN; Threat display, SYM; Threat display, BRT; Threat display, CON; Lower display, button 1 to 20; Lower display, GAIN; Lower display, SYM; Lower display, BRT; Lower display, CON
- **Defence:** MODE; JMR; RADAR; RADIO; LEVEL
- **Stores:** JETT; SEL JETT; SIDE; MAIN
- **Radio and sound:** COM; IFF; IFF IDENT; RADIO 1; RADIO 2; MSL; WARN; GUARD; SECURE; LINK; ZEROIZE
- **Seat:** SEAT ADJ

### F-35A (47)

- **Electrics and start:** IPP; MASTER (engine)
- **Lights:** FORMATION; ANTI-COLL; FLOOD; PANEL
- **Fuel:** AIR REFUEL; TANKS; DUMP
- **Air and oxygen:** TEMP; FLOW; SUIT; OXYGEN EMER; OXYGEN 100%; OXYGEN SUPPLY; ANTI-G TEST
- **Engine:** FIRE EXTINGUISHER; ENGINE; Throttle FRICTION
- **Flight controls and autopilot:** BIT; RESET; STICK; HAND; OVRD; RECOVER
- **Navigation and up-front:** LOAD
- **Radar, HUD and screens:** Touch key FCR; Touch key TSD; Touch key SMS; Touch key ASR; Touch key DAS; Touch key EW; HELMET x2; NIGHT
- **Defence:** RADAR; LEVEL
- **Stores:** JETT; SEL JETT; WPN BAY
- **Radio and sound:** MASTER; VOICE; MSL; GUARD; SECURE; ZEROIZE
- **Seat:** SEAT ADJ

### XF-15 (107)

- **Electrics and start:** R GEN; L MASTER; R MASTER; JFS; EMER GEN; EXT PWR
- **Lights:** NOSE LT; LAMP; FORMATION; ANTI-COLL; VERT TAIL; INSTR; FLOOD; WARN; CHART
- **Fuel:** FUEL QTY; WING; CTR; DUMP; SLIPWAY
- **Hydraulics, gear, brakes:** ANTI-SKID
- **Air and oxygen:** TEMP; FLOW; SOURCE; MODE; WINDSHLD; OXYGEN EMER; OXYGEN 100%; OXYGEN SUPPLY; ANTI-G TEST
- **Engine:** FIRE EXTINGUISHER; L EEC; R EEC; L ENG; R ENG; PITOT; Throttle FRICTION
- **Flight controls and autopilot:** T/O TRIM; RATIO; PITCH x2; YAW; ROLL; BIT; FLY-UP
- **Navigation and up-front:** F-ACK; Up-front left key 1; Up-front left key 2; Up-front left key 3; Up-front right key 1; Up-front right key 2; Up-front right key 3; 1; 2; 3; 4; 5; 6; 7; 8; 9; 0; CLR; SHF; MENU; Attitude indicator PITCH TRIM; HDG; CRS; STEER; INS; UPDATE; WAYPOINT; ENTER
- **Screens:** Left display, GAIN; Left display, SYM; Left display, BRT; Left display, CON; Right display, GAIN; Right display, SYM; Right display, BRT; Right display, CON
- **Test recording:** NOZZLE, CANARD, TAIL, SPEED (cameras); RECORD; EVENT; CHANNEL x2; RATE; LINK; POWER; STRAIN
- **Radio and sound:** I/P; IFF IDENT; RADIO 1; RADIO 2; TOWER; CHASE; TONE; ILS; TCN; MASTER; MODE 1; MODE 3; REPLY
- **Seat:** SEAT ADJ
