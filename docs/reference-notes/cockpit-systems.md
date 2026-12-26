# Cockpit systems: sources

Notes behind `data/aircraft/<id>/systems.ron` and `docs/cockpit-simulation-plan.md`, in own words.

**How they were read:** as search extracts on 2026-12-26, not as whole documents. A stage that builds a system should open the
document first and correct the figure here. No manual with a distribution limit was used, and nothing from another simulator.
What is not in the table is an estimate, and `systems.ron` says so.

## What the sources say

| System | Fact | Source |
| --- | --- | --- |
| F-16C electrics | Main generator; a standby one takes over; an emergency one if both fail or the hydraulics do | [1] |
| F-16C emergency unit | Starts by itself when both generators fail or both hydraulic pressures fall. Gives power, and pressure to system A | [2] |
| F-16 emergency unit | Fuel is 70% hydrazine in water | [3] |
| F-16C hydraulics | Systems A and B, each with a pump on the engine, 3,000 psi, both on the flight controls | [4] |
| F-16C start | The jet fuel starter is a small engine that turns the main one through the gearbox, also in flight | [5] |
| F-16C external tanks | 370 US gallons under the wings, 300 under the body | [6] |
| F-15 hydraulics | PC 1, PC 2 and utility; the utility system moves the flight controls when both others fail | [7] |
| F-15C external tanks | 610 US gallons | [8] |
| F/A-18 hydraulics | 3,000 psi at the actuators | [9] |
| F/A-18 start | One engine can start the other with its air (crossbleed) | [10] |
| F/A-18C external tanks | Up to three of 330 US gallons | [11] |
| F-22A electrics | Two generators of 65 kW, 270 volts direct current; the auxiliary power unit drives one of 27 kW | [12] |
| F-22A hydraulics | Two systems, 4,000 psi | [13] |
| F-22A oxygen, tanks | Oxygen made on board; nitrogen fills the empty tanks. External tanks of 600 US gallons | [14], [15] |
| F-35A electrics | 270 volts from a generator with two separate halves | [16] |
| F-35A package | One machine for engine start, cooling and emergency power. Hot air blown into its inlet at the start caused a fire in 2016 | [17], [18] |
| F-35A surfaces | Flaperons, tails and rudders have their own electric pumps | [19] |
| Cabin | Fighters hold 8,000 ft until the difference reaches 5 psi, at about 23,000 ft | [20] |
| No oxygen | Useful time: 20 to 30 min at 18,000 ft, 3 to 5 min at 25,000 ft, 1 to 2 min at 30,000 ft, under 30 s at 40,000 ft; half of it after a sudden loss of pressure | [21] |
| ILS | Glide path normally 3 degrees, usable to 10 nautical miles; localizer to 18. Morse identity with an I in front | [22] |
| TACAN | Needs line of sight, so the range grows with height | [22] |

**Guns and jettison (stage 10)**

- Rounds: F-16C 511 [23], F/A-18C 578 [24], F-22A 480 [25], F-35A 180 of 25 mm [26]. For the F-15C 940 is commonly named, without an official page found.
- A Navy training text describes selective and emergency jettison and that the emergency one empties the pylons [27].

## Looked for and not found

- The power of the generators of the F-16C, F-15C, F/A-18C and F-35A. All are estimates.
- How the fuel is shared between the tanks inside any of the jets, and how fast it is dumped.
- Length, width, weight and drag of the external tanks. Their shapes follow from the volume.
- Which hydraulic system moves gear, brakes, steering, gun and hook.
- Ranges of the radars. The game's own scale is used: 35 km for the F-16C against 1 m².
- How fast an inertial platform drifts. Stage 7 needs it.
- Whether the F/A-18C has an emergency generator. The draft gives it one, so that all jets follow one rule.

## What the ids mean where the label does not say it

The same function has the same id in every jet. These were decided from the panel a control sits on. All are guesses at what the
label stands for, except for the panel itself:

| Jet | Label | Id | Why |
| --- | --- | --- | --- |
| XF-15 | NOZZLE, CANARD, TAIL, SPEED | `camera_*` | On the CAMERAS panel: they film the parts, they do not move them |
| XF-15 | LINK, POWER, STRAIN, CHANNEL | `telemetry_*` | On the TELEMETRY panel; the other CHANNEL and RATE are `recorder_*` |
| XF-15 | TONE | `warning_volume` | Has no missiles to listen to |
| F-15C | SET | `jammer_set` | On the TEWS panel beside the jammer |
| F-15C, XF-15 | RATIO, PITCH (TRIM panel) | `ratio_roll`, `ratio_pitch` | AUTO and EMER; the other PITCH is `cas_pitch` |
| F-15C, F/A-18C, XF-15 | WING(S), CTR | `fuel_wing_tanks`, `fuel_centre_tank` | On the FUEL panel. The XF-15 carries nothing outside, so its tanks are inside |
| F/A-18C | TEST (START panel) | `fire_test` | Beside the APU, not with the lights |
| F/A-18C | BRT (SELECT panel) | `lights_indexer` | Beside HOOK BYP, which makes the indexer lamps flash |
| F/A-18C | MASTER, FLOW (OBOGS panel) | `oxygen_master`, `oxygen_flow` | Not IFF and not cabin air |
| F/A-18C | COM 1, COM 2 | `radio_1_channel`, `radio_2_channel` | The other jets' knobs there set the volume |
| F-22A, F-35A | RADAR, RADIO, LEVEL | `radar_transmit`, `radio_transmit`, `emission_level` | On the EMISSION panel: what the jet may send out |
| F-22A | Yellow key | `ufc_emergency` | Has no label. Meant for the emergency code and guard channel |
| F-35A | HELMET knob, NIGHT | `helmet_camera_brightness`, `helmet_camera` | HELMET BRT already sets the symbols |
| F-22A, F-35A | IPP, APU; F-15C, XF-15 JFS | `apu` | The machine that starts the engines. The F-16C's is on its `starter` switch |

## Sources

1. [USAF accident report, F-16C, 6 May 2023](https://www.afjag.af.mil/Portals/77/AIB-Reports/2023/6May23%20PACAF%20F-16C%20AIB%20Report.pdf)
2. [USAF accident reports](https://www.afjag.af.mil/AIB-Reports/): an F-16CM report that the extract dates to 2024; which one was not checked
3. [MiGFlug: F-16 emergency power unit](https://migflug.com/afterburner/f-16-emergency-power-unit-epu-hydrazine-h-70-explained/)
4. [USAF accident report, F-16CM, Misawa, 20 February 2018](https://www.pacaf.af.mil/Portals/6/180220-PACAF-MisawaAB-Japan-F-16-AIB%20NARRATIVE%20REPORT.pdf); one of two 2018 reports in the search, not checked which held the line
5. [USAF accident report, F-16C, Oshkosh, 28 July 2011](https://www.airandspaceforces.com/PDF/AircraftAccidentReports/Documents/2011/072811_F-16C_Oshkosh.pdf); one of two 2011 reports, not checked which
6. [Aviation Week: larger fuel tank for the F-16](https://aviationweek.com/usaf-eyes-larger-fuel-tank-f-16)
7. [F-15 hydraulic system, f15sim.com](https://www.f15sim.com/operation/f15_hydraulic_system.html): a hobby site; an [Air Force safety magazine of 1985](https://www.safety.af.mil/Portals/71/documents/Magazines/FSM/1980s/198509%20-%20FlyingSafetyMagazine.pdf) names the same systems
8. [F-15C characteristics sheet, February 1992, on Scribd](https://www.scribd.com/document/52513846/F-15C-Eagle-SAC-February-1992): its release for the public was not checked, so only the tank size is used
9. [NASA TP-3647](https://ntrs.nasa.gov/api/citations/19970001360/downloads/19970001360.pdf)
10. NASA Dryden flight test report on changed flight control computers of an F/A-18; which of the NASA reports in the search was not checked
11. [Warrior Lodge](https://warriorlodge.com/pages/mcdonnell-douglas-fa-18-hornet), quoting the Navy fact file
12. [Flight International: common modules take control](https://flightglobal.com/common-modules-take-control/380.article)
13. [GlobalSecurity: F-22 flight controls](https://www.globalsecurity.org/military/systems/aircraft/f-22-fcas.htm)
14. [Machine Design: Raptor rolls into production](https://machinedesign.com/archive/article/21818549/raptor-rolls-into-production)
15. [GlobalSecurity: F-22 fuel tanks](https://www.globalsecurity.org/military/systems/aircraft/f-22-fuel-tanks.htm)
16. [Aviation Today: power by wire](https://www.aviationtoday.com/2001/05/01/power-by-wire/)
17. [Honeywell: power and thermal management system](https://aerospace.honeywell.com/us/en/products-and-services/product/hardware-and-systems/air-and-thermal-systems/thermal-management-systems/power-and-thermal-management-system)
18. [USAF accident report, F-35A, Mountain Home, 23 September 2016](https://www.airandspaceforces.com/AircraftAccidentReports/Documents/2017/09232016_F35_MOUNTAINHOME.pdf)
19. [Moog: F-35 brochure](https://moog.com/content/dam/moog/literature/Aircraft/military_aftermarket/2025/Moog-F35-Brochure.pdf)
20. [ADA426909](https://apps.dtic.mil/sti/pdfs/ADA426909.pdf), on cabin pressure in fighters
21. [FAA: hypoxia](https://www.faa.gov/sites/faa.gov/files/about/office_org/headquarters_offices/avs/II.1.2_Hypoxia.doc)
22. [FAA Aeronautical Information Manual, chapter 1](https://www.faa.gov/air_traffic/publications/atpubs/aim_html/chap1_section_1.html)
23. [General Dynamics OTS: F-16 gun system](https://www.gd-ots.com/wp-content/uploads/2017/11/F-16.pdf)
24. [General Dynamics OTS: F/A-18 C/D gun system](https://www.gd-ots.com/wp-content/uploads/2017/11/F-A-18-C-D.pdf)
25. [USAF fact sheet F-22](https://www.jble.af.mil/Portals/46/F-22%20Fact%20Sheet.pdf)
26. [TWZ: the F-35A's 25 mm gun](https://www.twz.com/air/f-35as-25mm-gun-still-needs-tests-to-verify-it-works)
27. [Navy aviation ordnance training text, page 153](https://tpub.com/aviord321/153.htm)
