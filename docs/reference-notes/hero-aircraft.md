# Modern Hero Aircraft — Published Data Catalogue

Under Decision D-004 and D-051, Sortie focuses on **modern-age tactical jet fighters**. Three iconic aircraft form the initial hero roster, selected for aerodynamic/mission diversity and the availability of authoritative, publicly released NASA/USAF flight-test and wind-tunnel data.

All internal simulation units are SI (metres, kilograms, seconds, radians, newtons).

---

## 1. Hero #1 (Primary): General Dynamics / Lockheed Martin F-16C Fighting Falcon (Block 50)

**Role:** Single-engine lightweight multirole fighter, relaxed static stability with digital quad-redundant fly-by-wire (FLCS), high thrust-to-weight, 9 G airframe.

### Authoritative Public Sources
- **NASA Technical Paper 1538** — Nguyen, Ogburn, Gilbert, Kibler, Brown & Deal (1979), *Simulator Study of Stall/Post-Stall Characteristics of a Fighter Airplane With Relaxed Longitudinal Static Stability*. Complete public wind-tunnel 6-DOF aerodynamic force & moment dataset (`CL`, `CD`, `Cm`, `CY`, `Cl`, `Cn` vs. alpha `-10°..+45°` and beta `-30°..+30°`, plus control-surface and dynamic derivatives).
- **Stevens & Lewis**, *Aircraft Control and Simulation* (2nd/3rd ed.) — standard textbook implementation of the NASA TP-1538 F-16 model.
- **USAF Technical Order TO 1F-16CM-1-1** (Flight Manual / Performance Data, public declassified Block 50 figures) and **USAF Fact Sheet** — F110-GE-129 thrust, weights, fuel capacity, speed/climb/ceiling figures.

### Key Dimensions & Mass (Block 50, F110-GE-129)
| Parameter | Value (SI) | Reference |
|---|---|---|
| Length | `15.06 m` | USAF Fact Sheet |
| Wingspan (excl. missiles) | `9.45 m` (`9.96 m` with wingtip AIM-9) | USAF Fact Sheet |
| Height | `5.09 m` | USAF Fact Sheet |
| Wing reference area `S` | `27.87 m²` (300 ft²) | NASA TP-1538 |
| Mean aerodynamic chord `c̄` | `3.45 m` (11.32 ft) | NASA TP-1538 |
| Aspect ratio | `3.2` | Derived (`b²/S`) |
| Empty weight | `8 570 kg` (Block 50) | USAF published |
| Internal fuel capacity | `3 175 kg` (7 000 lb) | USAF published |
| Combat weight (50% fuel + 2× AIM-9) | `~10 500 kg` | Standard clean A/A reference |
| Max takeoff weight (MTOW) | `19 187 kg` | USAF published |
| Moments of inertia (combat, est. from TP-1538 scaled to Block 50) | `Ixx ≈ 12 875`, `Iyy ≈ 75 674`, `Izz ≈ 85 552 kg·m²` | NASA TP-1538 |

### Propulsion — General Electric F110-GE-129
| Parameter | Value (SI) | Reference |
|---|---|---|
| Sea-level static military (dry) thrust | `76 300 N` (17 155 lbf) | GE / USAF |
| Sea-level static afterburner thrust | `129 400 N` (29 100 lbf) | GE / USAF |
| Dry TSFC | `2.15 × 10⁻⁵ kg/(N·s)` (~0.76 lb/lbf·hr) | Published GE F110 |
| Afterburner TSFC | `5.55 × 10⁻⁵ kg/(N·s)` (~1.96 lb/lbf·hr) | Published GE F110 |

### Validation Performance Targets (Clean A/A Combat Weight ~10 500 kg)
| Metric | Published Target | Tolerance |
|---|---|---|
| Max level speed at sea level (AB) | `~408 m/s` (Mach 1.20, ~795 kt) | ±5% |
| Max level speed at 12 000 m (AB) | `~590 m/s` (Mach 2.00) | ±5% |
| Sea-level initial climb rate (AB) | `~255 m/s` (50 000 ft/min) | ±5% |
| Service ceiling | `> 15 240 m` (50 000+ ft) | Hard floor |
| Clean 1 G minimum speed at the 25° AoA limit, sea level, 10,497 kg | `62.2 m/s` (121 kt) | From NASA TP-1538: CL 1.557; ±5% |
| Sea-level sustained turn rate (combat wt, M 0.85, AB) | at most `17.5 deg/s` | Kinematics: 9 G at 289 m/s. An earlier note said 21–22, which 9 G only allows below about 240 m/s |
| Takeoff ground roll (dry/AB, clean) | `~450–650 m` | ±10% |

### Armament
- Internal **M61A1 Vulcan** 20 mm 6-barrel rotary cannon (511 rounds, 6 000 rpm, muzzle velocity 1 050 m/s).
- 9 hardpoints (2 wingtip rails + 6 underwing + 1 centreline): AIM-9M/X Sidewinder, AIM-120C AMRAAM, Mk 82/84 bombs, external tanks.
- Chaff / flare countermeasure dispensers (60 chaff + 60 flares).

---

## 2. Hero #2: McDonnell Douglas / Boeing F-15C Eagle

**Role:** Twin-engine all-weather air-superiority heavy fighter. High wing area, twin vertical tails, Mach 2.5 class speed and climb champion.

### Key Dimensions & Performance (Published USAF / NASA Dryden Data)
| Parameter | Value (SI) |
|---|---|
| Length / Wingspan / Wing area | `19.43 m` / `13.05 m` / `56.5 m²` |
| Empty weight / Internal fuel | `12 700 kg` / `6 100 kg` |
| Combat weight (50% fuel + A/A) | `~16 500 kg` |
| Engines | `2 × Pratt & Whitney F100-PW-220` (`2 × 64.9 kN` dry, `2 × 105.7 kN` AB) |
| Max speed (altitude) | `Mach 2.5` (`~737 m/s` at 12 km) |
| Max speed (sea level) | `Mach 1.2` (`~408 m/s`) |
| Sea-level climb rate | `> 254 m/s` (50 000+ ft/min) |
| Service ceiling | `19 800 m` (65 000 ft) |
| Gun | Internal M61A1 20 mm Vulcan (940 rounds) |

---

## 3. Hero #3: McDonnell Douglas / Boeing F/A-18C Hornet

**Role:** Twin-engine carrier-capable multirole strike fighter. Large leading-edge extensions (LERX), twin canted vertical tails, exceptional low-speed / high-AoA controllability (up to 55°+ AoA in NASA HARV tests), reinforced tricycle gear + tailhook.

### Key Dimensions & Performance (Published USN / NASA HARV Data)
| Parameter | Value (SI) |
|---|---|
| Length / Wingspan / Wing area | `17.07 m` / `11.43 m` / `37.16 m²` |
| Empty weight / Internal fuel | `10 433 kg` / `4 930 kg` |
| Combat weight (50% fuel + A/A) | `~13 500 kg` |
| Engines | `2 × General Electric F404-GE-400` (`2 × 48.9 kN` dry, `2 × 78.7 kN` AB) |
| Max speed (altitude) | `Mach 1.8` (`~531 m/s` at 12 km) |
| Sea-level climb rate | `~228 m/s` (45 000 ft/min) |
| Service ceiling | `15 240 m` (50 000 ft) |
| Gun | Internal M61A1 20 mm Vulcan (578 rounds) |

---

## 4. What the three flight models reach

Measured by the headless flight test at combat weight, against the targets in each `aircraft.ron` (limit 5%, take-off
roll 15%). Entries marked * are estimates or come from our own lift curve, not from a published figure.

| Metric | F-16C | F-15C | F/A-18C |
|---|---|---|---|
| Top speed at sea level, m/s | 404 of 408 | 405 of 408 | 365 of 367* |
| Top speed at 12 km, m/s | 580 of 590 | 737 of 737 | 531 of 531 |
| Climb at sea level, m/s | 267 of 255 | 255 of 254 | 223 of 228 |
| Clean stall, m/s | 59.9 of 62.2 | 57.5 of 59.4* | 65.4 of 67.6* |
| Take-off roll, m | 457 of 520 | 296 of 275 | 381 of 430* |
| Sustained turn at Mach 0.85, deg/s | 16.7 | 17.0 | 13.1 |

Sources for the new jets: F/A-18 aerodynamic fits, Chakraborty, Seiler and Balas (AIAA 2009),
https://dept.aem.umn.edu/~AerospaceControl/V&VWebpage/Papers/AIAA09Conf.pdf; F/A-18 mass and actuators, NASA TM-107601,
https://ntrs.nasa.gov/citations/19920024293; F-15-like size, mass and actuators, NASA CR-186019,
https://ntrs.nasa.gov/citations/19920003846.
