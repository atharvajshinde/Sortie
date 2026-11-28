# Hero aircraft: candidates and published performance data

Milestone M0 research note for `PLAN.md` §6.4 (three hero aircraft: one US, one German and one British single-engine fighter) and §7.1 (the automated flight-test runner checks max level speed at several altitudes, climb, stall clean and dirty, sustained turn, take-off roll and glide against published data, ±5 % hard and ±2 % target).

**Status:** research only. The final choice still needs confirmation from the project owner (PLAN §6.4: "confirm with me in M0").

## Conventions used in this note

- SI comes first, with the original units in parentheses, for example `11.28 m (37 ft 0 in)`. Speeds are true airspeed (TAS) unless marked IAS.
- Every figure carries a source key in square brackets, for example `[WF-15342]`. The full titles and URLs are in [Sources](#sources).
- **(derived)** marks a value computed here from cited figures, such as aspect ratio from span and area, or CD0 from a drag area. Plain unit conversions are not marked.
- **not found** means this research pass did not find the figure in a citable source. Nothing has been estimated to fill those gaps.
- **Conditions matter.** Each speed or climb figure names its power setting, weight and fuel grade where the source gives them. Figures taken at different conditions must not be compared as if they disagreed.
- Most primary documents here were read from transcriptions or scans on `wwiiaircraftperformance.org` (and its mirror `wwiiaircraftperformance.com`), `kurfurst.org` and NTRS. The hosting site is not the source; the cited report is. Before a number is locked into an `aircraft.ron` acceptance test, check it against the scanned original (most pages link a PDF or JPEG of the original).
- No data from Linux Air Combat was used.

### Data quality ratings

- **A:** several consistent primary flight tests.
- **B:** one primary source plus secondary support, or several primary sources that disagree by more than the ±5 % gate.
- **C:** mostly secondary sources.

---

## Summary matrix

| Candidate | Nation | Engine type | Rating | Main strengths | Main weaknesses |
|---|---|---|---|---|---|
| **P-51D Mustang** | US | Liquid-cooled V-12 (Packard Merlin V-1650-7), 2-stage 2-speed | **A** | Full Wright Field test (speed and climb at every rating); NAA calculations agree within about 2 %; pilot's manual with stall chart; Loftin gives CD0 and (L/D)max | Laminar NAA/NACA 45-100 section coordinates not found; empty weight conflicts between sources |
| P-47D Thunderbolt | US | Radial (R-2800-63/-59), turbo-supercharged, water injection | A− | Several Wright Field tests with 44-1 fuel | Many sub-variants and power ratings; airfoil (Seversky S-3) is poorly documented; geometry collected only at summary level |
| **Spitfire LF Mk IX** | UK | Liquid-cooled V-12 (Merlin 66), 2-stage 2-speed | **A** | Six or more A&AEE, RAE and Rolls-Royce tests agree within about 3 %; Pilot's Notes give stall speeds at three weights; NACA measured geometry and tail areas (Mk VA airframe) | IX-specific length, height and track not found; airfoil designation conflicts (2213/2209.4 vs 2212/2208) |
| Spitfire F Mk XIV | UK | Griffon 65, 2-stage 2-speed | B | A&AEE prototype test (JF.319) | Prototype engine was not the production Griffon 65; production-aircraft tests not obtained in this pass |
| Spitfire Mk V | UK | Merlin 45/46/50, 1-stage 1-speed | A− | Many A&AEE tests (W.3134 and others) | Much slower than the 1944 opponents; a poor match for the P-51D and Bf 109 G-6 era |
| Hawker Tempest V | UK | Napier Sabre IIA/IIB (H-24 sleeve-valve) | B | A&AEE JN.731 and RAE JN.763 tests | Boost ratings vary (+9, +11, +12 lb); geometry and weights not found in this pass |
| **Bf 109 G-6** | DE | Liquid-cooled inverted V-12 (DB 605A), 1-stage, variable-speed supercharger | **B** | Messerschmitt flight test (G-6 trop), Messerschmitt type table, GL/C-E2 data sheet, Rechlin G-1 card, Hoerner's published drag analysis (CD0) | 1.42 ata figures are mostly calculated (GL/C-E2 "Rechnung"); sea-level speeds spread about 4 % between documents; no stall-speed table |
| Bf 109 G-10/G-14/K-4 | DE | DB 605D/AS + MW50 | C/B | Messerschmitt calculations (K-4 Leistungen) | Few surviving flight tests; boost-clearance history (1.80/1.98 ata) is disputed |
| Fw 190 A-8 | DE | Radial (BMW 801 D-2), 1-stage 2-speed | B | GL/C-E2 sheet, several Focke-Wulf charts, Langenhagen flight reports | Sea-level speed ranges from 146 to 160 m/s (327–359 mph) across sources, more than 9 % |

---

## 1. North American P-51D Mustang (US), recommended

Variant studied: **P-51D with a Packard V-1650-7** and a Hamilton Standard four-blade 11 ft 2 in propeller, on 100/130 grade fuel at 67 in Hg war emergency rating (WER). The reference airframe is Wright Field test aircraft AAF 44-15342 [WF-15342].

### 1.1 Geometry

| Item | Value | Source |
|---|---|---|
| Wingspan | 11.28 m (37 ft) | [AN01-60JE-1] §I-1; [LOFTIN] Table III gives 37.0 ft |
| Wing area | 21.65 m² (233 ft²) | [LOFTIN] Table III |
| Aspect ratio | 5.86 (Loftin); 5.88 computed from 37 ft and 233 ft² **(derived)** | [LOFTIN] |
| Airfoil, root / tip | NAA/NACA 45-100 / NAA/NACA 45-100 | [LEDNICER] |
| Length | 9.83 m (32 ft 3 in) | [AN01-60JE-1] §I-1; [LOFTIN] gives 32.3 ft |
| Height, tail down | 3.71 m (12 ft 2 in) | [AN01-60JE-1] §I-1 |
| Tail areas | not found | — |
| Wheel track / wheelbase | not found | — |
| Flap travel | 0–50° with placard limits (exact flap/IAS table is legible only in part) | [AN01-60JE-1] Fig. 22 |
| Tail-wheel steering | ±6° steerable with the stick aft, full-swivel with the stick forward | [AN01-60JE-1] §I-3, §II-9 |

### 1.2 Masses and loads

| Item | Value | Condition | Source |
|---|---|---|---|
| Empty weight | 3,232 kg (7,125 lb) | — | [LOFTIN] Table III |
| Empty weight (conflict) | 3,463 kg (7,635 lb) | NASM gives this unlabelled for its P-51D-30; Ingenium labels it "weight, empty" | [NASM], [INGENIUM] |
| Combat take-off (test) | 4,427 kg (9,760 lb) | Full ammunition; 184 US gal (697 L) wing fuel; 25 of 85 gal in the fuselage tank; 21 gal (79.5 L) oil; bomb racks fitted | [WF-15342] |
| Fighter gross (calculation) | 4,359 kg (9,611 lb) | 180 US gal (681 L) fuel; wing loading 41.2 lb/ft² | [NAA-46-130] |
| Typical max gross | 4,581 kg (10,100 lb) | "varied … depending upon external armament and fuel" | [LOFTIN] |
| Max gross (conflict) | 5,488 kg (12,100 lb) | — | [INGENIUM] |
| Landing (calculation) | 4,115 kg (9,071 lb) | Fighter condition less ½ fuel | [NAA-46-130] |
| Internal fuel | Wings 2 tanks, 697 L (184 US gal) total; fuselage 322 L (85 US gal) | — | [AN01-60JE-1] §I-7, [WF-15342] |
| External fuel | 2 × 284 L (75 US gal) combat tanks; 2 × 416 L (110 US gal) also tested | — | [AN01-60JE-1] §I-7, [WF-15342] |
| Oil | 79.5 L (21 US gal) | — | [WF-15342] |
| Armament | Six .50 cal machine guns | — | [AN01-60JE-1] §I-1 |
| Ammunition | Round count and weight not found | — | — |
| CG (test) | 27.63 % MAC gear down; 27.89 % MAC gear up | 9,760 lb | [WF-15342] |
| CG range limits | not found | — | — |

### 1.3 Engine and propeller

| Item | Value | Source |
|---|---|---|
| Engine | Packard V-1650-7, 2-stage 2-speed supercharger, Bendix PD-18-A1 injection carburettor | [WF-15342], [AN01-60JE-1] |
| Take-off | 3000 rpm, 61 in Hg | [AN01-60JE-1] engine limitations plate |
| War emergency (5 min) | 3000 rpm, 67 in Hg | [AN01-60JE-1] |
| Military (15 min) | 3000 rpm, 61 in Hg | [AN01-60JE-1] |
| Max continuous | 2700 rpm, 46 in Hg | [AN01-60JE-1] |
| Max cruise | 2400 rpm, 36 in Hg | [AN01-60JE-1] |
| Max diving rpm | 3240 | [AN01-60JE-1] |
| Brake horsepower vs altitude | Not tabulated in the sources read. A V-1650-3/-7 power-curve chart is hosted at [V1650-CURVE] but was not digitised in this pass. Loftin gives P0 = 1,111 kW (1,490 hp) | [LOFTIN] |
| Fuel grade | 100 octane (grade 100/130) | [AN01-60JE-1] limitations plate |
| Propeller | Hamilton Standard four-blade, hydraulic constant-speed, 3.40 m (11 ft 2 in); pitch 23° low to 65° high; not featherable per secondary sources | [AN01-60JE-1] §I-6e |
| Blade design | Hamilton Standard Dwg K6523A-24 (test aircraft) | [WF-15342] |
| Rotation | Clockwise seen from the cockpit (right-hand tractor) **(derived)**. Inferred from the take-off rudder trim of "5° to the right" in [AN01-60JE-1] §II-10, which counters a left swing. No explicit statement found. | — |

### 1.4 Performance

**Level speed, Wright Field test** [WF-15342]. Conditions: 9,760 lb, clean apart from wing bomb racks, NACA standard atmosphere.

| Altitude | WER (3000 rpm, 67 in Hg) | Military (3000 rpm, 61 in Hg) | Normal rated (2700 rpm, 46 in Hg) |
|---|---|---|---|
| Sea level | 167.6 m/s (375 mph) | 162.3 m/s (363 mph) | 144.4 m/s (323 mph) |
| 1,524 m (5,000 ft) | 177.0 m/s (396 mph) | 170.8 m/s (382 mph) | 152.9 m/s (342 mph) |
| 3,048 m (10,000 ft) | 186.4 m/s (417 mph), low-blower critical altitude | 179.3 m/s (401 mph) | 161.8 m/s (362 mph) |
| 4,572 m (15,000 ft) | 183.7 m/s (411 mph) | 183.7 m/s (411 mph) | 170.8 m/s (382 mph) |
| 6,096 m (20,000 ft) | 188.2 m/s (421 mph), high blower | 183.3 m/s (410 mph) | 171.7 m/s (384 mph) |
| 7,620 m (25,000 ft) | 195.8 m/s (438 mph) | 191.3 m/s (428 mph) | 180.6 m/s (404 mph) |
| 7,925 m (26,000 ft) | **197.6 m/s (442 mph)**, high-blower critical altitude | — | — |
| 8,534 m (28,000 ft) | — | 195.8 m/s (438 mph); the report summary says 439 | — |
| 8,961 m (29,400 ft) | — | — | 187.8 m/s (420 mph) |
| 9,144 m (30,000 ft) | 191.8 m/s (429 mph) | 191.8 m/s (429 mph) | 186.0 m/s (416 mph) |
| 10,668 m (35,000 ft) | 181.9 m/s (407 mph) | 181.9 m/s (407 mph) | 173.5 m/s (388 mph) |

Other critical altitudes from the same report: military, low blower 184.6 m/s (413 mph) at 4,023 m (13,200 ft); normal rated, low blower 173.0 m/s (387 mph) at 4,938 m (16,200 ft) [WF-15342].

**Level speed, North American calculation** [NAA-46-130]. Conditions: 9,611 lb. The report says the calculation is in "good agreement" with flight test.

| Rating | Sea level | Low blower, critical altitude | High blower, critical altitude |
|---|---|---|---|
| WER 67 in Hg | 164.5 m/s (368 mph) | 185.1 m/s (414 mph) @ 3,444 m (11,300 ft) | 196.7 m/s (440 mph) @ 7,468 m (24,500 ft) |
| Military 61 in Hg | 158.7 m/s (355 mph) | 184.2 m/s (412 mph) @ 4,054 m (13,300 ft) | 194.5 m/s (435 mph) @ 7,986 m (26,200 ft) |
| Normal 46 in Hg (the hosting page transcribes this as 3000 rpm; the manual's max-continuous rating is 2700 rpm, so check the original) | 139.5 m/s (312 mph) | 169.9 m/s (380 mph) @ 4,633 m (15,200 ft) | 182.8 m/s (409 mph) @ 8,687 m (28,500 ft) |

**Climb, Wright Field test, WER** [WF-15342]. Conditions: 9,760 lb at the start.

| Altitude | Rate of climb | Time from SL |
|---|---|---|
| 0–1,463 m (0–4,800 ft) | 18.3 m/s (3,600 ft/min) | 0 → 1.3 min |
| 3,048 m (10,000 ft) | 14.9 m/s (2,925 ft/min) | 2.9 min |
| 4,572 m (15,000 ft) | 11.6 m/s (2,275 ft/min) | 4.8 min |
| 4,877–5,791 m (16,000–19,000 ft), high blower | 16.3 m/s (3,200 ft/min) | 5.3–6.2 min |
| 6,096 m (20,000 ft) | 15.5 m/s (3,050 ft/min) | 6.6 min |
| 7,620 m (25,000 ft) | 12.1 m/s (2,375 ft/min) | 8.4 min |
| 9,144 m (30,000 ft) | 8.6 m/s (1,700 ft/min) | 10.9 min |
| 10,668 m (35,000 ft) | 5.1 m/s (1,000 ft/min) | 14.6 min |
| 12,192 m (40,000 ft) | 1.7 m/s (325 ft/min) | 22.2 min |
| Service ceiling | 12,680 m (41,600 ft) | 28.0 min |
| Absolute ceiling | 12,924 m (42,400 ft) | — |

**Climb, North American calculation** [NAA-46-130]:

- WER: 17.3 m/s (3,410 ft/min) at sea level; 17.8 m/s (3,510 ft/min) at 2,286 m (7,500 ft); 13.6 m/s (2,680 ft/min) at 6,462 m (21,200 ft).
- Military: 15.4 m/s (3,030 ft/min) at sea level.
- Time to 6,096 m (20,000 ft): 6.4 min at WER, 7.0 min at military, 10.7 min at normal power.
- Service ceiling: 11,247 m (36,900 ft) at 3000 rpm.

**Conflict:** the NAA calculation's service ceiling (11,247 m) is lower than the Wright Field test (12,680 m). The two documents probably use different power or ceiling definitions; this is unresolved.

**Stall, take-off, landing and other figures**

| Item | Value | Condition | Source |
|---|---|---|---|
| Stall, flaps 0°, gear up | about 43.4 m/s (97 mph) IAS at 4,082 kg (9,000 lb); the line runs from about 88 mph at 7,400 lb to about 101 mph at 9,700 lb | Power-off chart Fig. 24, "no external load"; read off the chart by eye, ±1 mph **(derived)** | [AN01-60JE-1] Fig. 24 |
| Stall, flaps 40°, gear down | about 40.7 m/s (91 mph) IAS at 4,082 kg (9,000 lb); flaps 20° and 30° lie between the two | Same chart **(derived)** | [AN01-60JE-1] Fig. 24 |
| Stall note | "Airplane stalls at approximately 10 mph higher IAS than previous P-51 airplanes, due to a change in the airspeed system." This is a position-error effect, so IAS stall values need the pitot correction before they are compared with simulated CAS. | — | [AN01-60JE-1] Fig. 24 |
| Stall (calculation) | 42.6 m/s (95.4 mph); landing speed 49.5 m/s (110.7 mph) | 9,071 lb; the source does not say whether this is IAS or TAS | [NAA-46-130] |
| Stall (summary) | 44.7 m/s (100 mph) | 10,100 lb | [LOFTIN] |
| Stall character | "comparatively mild … rolls rather slowly … very little tendency to drop into a spin" | — | [AN01-60JE-1] §II-18 |
| Take-off, no wind | Ground run 317 m (1,040 ft); 524 m (1,720 ft) to clear 15 m (50 ft) | 9,611 lb, flaps 20° procedure | [NAA-46-130] |
| Landing, no wind | Ground run 463 m (1,520 ft); 686 m (2,250 ft) over 15 m (50 ft) | 9,071 lb | [NAA-46-130] |
| Sustained turn | not found | — | — |
| Roll rate | A chart exists ([P51D-ROLL]; NACA Report 868 summary chart [NACA868-CHART]) but was not digitised | — | — |
| Zero-lift drag coefficient | CD0 = 0.0163; drag area f = 0.353 m² (3.80 ft²) | Estimated from performance data by Loftin's Appendix C method. An RAeS paper reports Loftin's method underestimates CD0 by a similar amount (it gives 0.0148 for the Mustang III using RAE data) | [LOFTIN], [RAES-HIST] |
| (L/D)max | 14.6, which implies a best glide ratio of about 14.6:1 with the propeller feathered; the P-51D propeller cannot feather, so the real power-off glide ratio is lower **(derived)** | — | [LOFTIN] |
| Max diving speed | 225.8 m/s (505 mph) IAS; gear-down limit 76.0 m/s (170 mph) IAS | — | [AN01-60JE-1] placards |
| Compressibility | Dive tests to Mach 0.85 on 44-14134 exist ([P51D-DIVE]) but were not digitised in this pass | — | — |
| Speed loss with stores | At 2700 rpm, 46 in Hg: 2 × 110 gal tanks −20.1 m/s (−45 mph) at 1,524 m (5,000 ft) and −21.0 m/s (−47 mph) at 7,620 m (25,000 ft). 2 × 500 lb bombs −16.1 / −14.8 m/s (−36 / −33 mph). 2 × 250 lb bombs −11.2 / −10.3 m/s (−25 / −23 mph) | — | [WF-15342] |

**Quality rating: A.** A complete primary flight test at three power ratings and two blower gears matches a manufacturer calculation within about 2 % at the critical altitudes. Weights, CG and power settings are all stated, and the pilot's manual and NASA SP-468 support the data. The only significant spread is the sea-level speed: 167.6 m/s (375 mph) in the test against 164.5 m/s (368 mph) in the calculation, 1.9 %.

**Geometry for modelling:** good. Surviving airframes are plentiful, the outline drawings are public and the published dimensions are consistent. The NAA/NACA 45-100 section ordinates were not found in this pass.

---

## 2. Republic P-47D Thunderbolt (US), alternative

Summary-level only; not recommended (see §8).

| Item | Value | Source |
|---|---|---|
| Wingspan / length | 12.50 m (41 ft) / 10.67 m (35 ft) | [WF-26167] |
| Wing area | 27.87 m² (300 ft²); aspect ratio 5.60 **(derived)** | [WF-26167] |
| Airfoil, root / tip | Seversky S-3 (12 %) / Seversky S-3 (5 %) | [LEDNICER] |
| Test weight | 6,001 kg (13,230 lb), full combat weight with internal fuel, 15 gal water and ammunition ballast; CG 29.9 % MAC | [WF-26167] |
| Engine | P&W R-2800-63 with water injection and A-23 turbo regulator; 2700 rpm for all data | [WF-26167] |
| Propeller | Curtiss Electric four-blade, blade design 836-2C2-18; diameter not stated | [WF-26167] |
| Fuel | Grade 44-1 (100/150) | [WF-26167] |
| Max speed | 198.5 m/s (444 mph) @ 7,071 m (23,200 ft) at 70 in Hg with water; 196.3 m/s (439 mph) @ 7,681 m (25,200 ft) at 65 in Hg with water; 192.2 m/s (430 mph) @ 7,742 m (25,400 ft) at 65 in Hg dry; 186.9 m/s (418 mph) @ 9,022 m (29,600 ft) at 56 in Hg; 184.2 m/s (412 mph) at 52 in Hg (summary says 9,571 m / 31,400 ft, section V says 9,723 m / 31,900 ft) | [WF-26167] |
| Climb | 16.6 m/s (3,260 ft/min) @ 3,048 m (10,000 ft) at 65 in Hg with water; 11.8 m/s (2,330 ft/min) @ 3,658 m (12,000 ft) at 56 in Hg | [WF-26167] |
| Service ceiling | 11,582 m (38,000 ft) at 2700 rpm | [WF-26167] |
| Other tests | P-47D 43-75035 (R-2800-59, 64 in Hg with water), P-47D-10 water-injection test (11 Oct 1943), 17 June 1944 progress report (445 mph at 21,500 ft, 70 in Hg), NACA TN 2899 (F-47D-30 flight test). All hosted on wwiiaircraftperformance.org; not read in this pass | [WWIIAP-P47] |
| Stall, take-off, turn, empty weight | not found in this pass | — |

**Quality rating: A−.** Several primary Wright Field tests exist. The catch is that each power rating (52, 56, 64, 65 or 70 in Hg, wet or dry, 100/130 or 44-1 fuel) is effectively a different aircraft, so one configuration must be pinned.

**Geometry:** good overall, but the Seversky S-3 section is rarely documented.

---

## 3. Supermarine Spitfire LF Mk IX (UK), recommended

Variant studied: **Spitfire LF Mk IX with a Merlin 66** (Bendix-Stromberg injection carburettor), Rotol four-blade propeller, standard full-span C wing. Combat rating is +18 lb/in² at 3000 rpm on 100 octane; +25 lb/in² on 150 grade is a documented 1944 option [AAEE-JL165]. The pilot's notes say most aircraft had clipped tips, so full-span versus clipped is a modelling decision; see §8.

### 3.1 Geometry

The NACA measured these on a **Spitfire VA** [NACA-L-334]. The Mk IX keeps the same wing planform and tail, but has a longer nose (Merlin 60-series), a C or E wing armament layout and, on later aircraft, a broad-chord pointed rudder. So the wing and tailplane figures carry over to the IX, but length, height and rudder area do not.

| Item | Value | Source |
|---|---|---|
| Wingspan (full-span tips) | 11.25 m (36 ft 11 in) [NACA-L-334]; secondary sources give 11.23 m (36 ft 10 in) | [NACA-L-334], [ZENO-SPIT2] |
| Wing area | 22.48 m² (242 ft²) | [NACA-L-334] |
| Aspect ratio | 5.62 | [NACA-L-334] |
| Airfoil, root / tip | NACA 2212 / NACA 2208 [NACA-L-334]. **Conflict:** [LEDNICER] gives NACA 2213 / NACA 2209.4 for all Merlin and Griffon marks | [NACA-L-334], [LEDNICER] |
| Planform | Elliptical | [NACA-L-334] |
| Dihedral | 6.0° (leading edge) | [NACA-L-334] |
| Incidence (from thrust axis) | Root +2.1°, tip 0°; washout 2.1° **(derived)** | [NACA-L-334] |
| Mean aerodynamic chord | 2.16 m (7 ft 1 in); leading edge of MAC 0.12 m (4.8 in) aft of the root leading edge | [NACA-L-334] |
| Flaps | Split trailing edge, total area 1.45 m² (15.6 ft²), span 5.44 m (17 ft 10 in), travel 85° | [NACA-L-334] |
| Ailerons | Metal-covered on the VA test aircraft; each 2.11 m (6 ft 10¾ in) long, 0.88 m² (9.45 ft²), balance area 0.23 m² (2.45 ft²) | [NACA-L-334] |
| Stabilizer | 1.87 m² (20.1 ft², including 2.15 ft² inside the fuselage); max chord 0.77 m (2 ft 6.2 in); incidence 0° | [NACA-L-334] |
| Elevator | Span 3.20 m (10 ft 6 in); area aft of hinge 1.23 m² (13.26 ft²); horn balance 0.11 m² (1.16 ft²); trim tab 0.078 m² (0.84 ft²) | [NACA-L-334] |
| Fin / rudder (Mk VA) | Fin 0.43 m² (4.61 ft²), offset 0°; rudder 0.78 m² (8.38 ft²). Later Mk IX rudder area not found | [NACA-L-334] |
| Length / height (Mk IX) | not found. The Mk VA is 9.12 m (29 ft 11 in) long and 3.33 m (10 ft 11 in) high (datum level); the IX is longer | [NACA-L-334] |
| Wheel track / wheelbase | not found | — |
| Clipped-wing span and area | Secondary only: 32 ft 2 in / 231 ft² reported in search results; not verified | — |

### 3.2 Masses and loads

| Item | Value | Condition | Source |
|---|---|---|---|
| Tare (F IX AB.197, Merlin 61) | 2,608 kg (5,749 lb), including 5 × 17.5 lb tail ballast | — | [AB197-WL] |
| Flying weight (AB.197) | 3,377 kg (7,445 lb) | 2 × 20 mm + 4 × .303; 85 gal fuel; 8.5 gal oil | [AB197-WL] |
| Training load | 3,243 kg (7,150 lb) | Full main tanks, no ammunition or external stores | [AP1565J] §42 |
| Normal full load | 3,538 kg (7,800 lb) | Full main tanks, full ammunition, 45 gal blister drop tank | [AP1565J] §42 |
| Maximum | 3,946 kg (8,700 lb) | Full main and rear fuselage tanks, full ammunition, 90 gal drop tank; take-off and gentle manoeuvres only | [AP1565J] §42, §52 |
| Max landing weight | 3,379 kg (7,450 lb) | — | [AP1565J] §52 |
| Data-card weight | 3,379 kg (7,450 lb) | "Mean weight" for the LF IX data card | [SPIT-MK9-PAGE] Aircraft Data |
| Main fuel | Top 218 L (48 imp gal) + bottom 168 L (37 imp gal) = 386 L (85 imp gal); 95 gal on some rear-view aircraft | — | [AP1565J] §2 |
| Rear fuselage tanks | 341 L (75 imp gal), or 300 L (66 gal) in rear-view fuselages; restricted use | — | [AP1565J] §2 |
| Drop tanks | 30, 45 or 90 imp gal blister tanks | — | [AP1565J] §2 |
| Oil | 38.6 L (8.5 imp gal) | — | [AB197-WL] |
| CG | 4.0 in to 4.8 in aft of datum; AB.197 Load 1 at 4.4 in aft; gear retraction moves the CG 0.4 in aft | — | [AB197-WL] |
| Ammunition weight | not found itemised | — | — |

### 3.3 Engine and propeller

| Item | Value | Source |
|---|---|---|
| Engine | Merlin 66: 2-stage 2-speed supercharger with intercooler, Bendix-Stromberg injection carburettor; MS/FS gear change automatic | [AP1565J] §1, §21 |
| Take-off (to 1,000 ft) | 3000 rpm, +18 lb/in² (+12 on Merlin 61/63) | [AP1565J] §51 |
| Climbing (1 h) | 2850 rpm, +12 lb/in² | [AP1565J] §51 |
| Max continuous | 2650 rpm, +7 lb/in² | [AP1565J] §51 |
| Combat (5 min) | 3000 rpm, +18 lb/in² (+15 on Merlin 61/63) | [AP1565J] §51 |
| Combat, 150 grade | 3000 rpm, +25 lb/in²; service approval 10 March 1944 | [AAEE-JL165], [SPIT-MK9-PAGE] |
| Power | 1,283 kW (1,720 bhp) @ 1,753 m (5,750 ft) MS; 1,189 kW (1,595 bhp) @ 4,877 m (16,000 ft) FS | [SPIT-MK9-PAGE] (Air Ministry data card, LF IX) |
| Full power-vs-altitude curve | A Merlin 66 HP chart and engine data card (14-3-44) are hosted on [SPIT-MK9-PAGE] but were not digitised | — |
| Propeller | Rotol four-blade hydraulic constant-speed [AP1565J] §1(iii). Diameter on Merlin 70 tests: 3.28 m (10 ft 9 in) with 0.477:1 reduction gear [AAEE-EN524]. LF IX diameter not stated | [AP1565J], [AAEE-EN524] |
| Rotation | Clockwise seen from the cockpit **(derived)**, from "there is a tendency to swing to the left" on take-off [AP1565J] §39(ii) | — |
| Fuel grade | 100 octane [AP1565J] §51; 150 grade for +25 lb [AAEE-JL165] | — |

### 3.4 Performance

**Level speed at +18 lb/in², 3000 rpm (LF IX, Merlin 66)**

| Source and aircraft | Sea level | MS gear, full-throttle height | FS gear, full-throttle height | Other |
|---|---|---|---|---|
| A&AEE BS.543, 4 Mar 1943 [AAEE-BS543] | 150.2 m/s (336 mph) | 171.7 m/s (384 mph) @ 3,292 m (10,800 ft) | 181.9 m/s (407 mph) @ 6,706 m (22,000 ft) | 176.6 m/s (395 mph) @ 9,144 m (30,000 ft) |
| A&AEE MA.648, S.U. injection pump, 31 Mar 1944 [AAEE-MA648] | — | 169.4 m/s (379 mph) @ 2,865 m (9,400 ft) | 183.7 m/s (411 mph) @ 6,401 m (21,000 ft) | — |
| Supermarine, BS.310 with Merlin 66, Dec 1942 [SPIT-MK9-PAGE] | — | 166.3 m/s (372 mph) @ 2,499 m (8,200 ft) | 180.6 m/s (404 mph) @ 5,944 m (19,500 ft) | — |
| Rolls-Royce JL.165 [RR-JL165] | 147.5 m/s (330 mph) | 164.1 m/s (367 mph) @ 3,048 m (10,000 ft) | 177.5 m/s (397 mph) @ 6,096 m (20,000 ft) | — |
| Air Ministry data card, LF IX [SPIT-MK9-PAGE] | — | 171.7 m/s (384 mph) @ 3,200 m (10,500 ft) | 180.6 m/s (404 mph) @ 6,401 m (21,000 ft) | 7,450 lb |

**RAE level-speed table, Spitfire IX Merlin 66, Oct 1944** [RAE-AIRCLEANER]. Conditions: 3000 rpm, +18 lb/in² or full throttle, air-cleaner housing blanked off (the cleanest case).

| Altitude | M gear | S gear |
|---|---|---|
| Sea level | 152.3 m/s (340.8 mph) | — |
| 914 m (3,000 ft) | 158.2 m/s (353.9 mph) | — |
| 1,829 m (6,000 ft) | 164.5 m/s (368.0 mph) | — |
| 2,743 m (9,000 ft) | 170.8 m/s (382.1 mph) | 165.2 m/s (369.6 mph) |
| 3,658 m (12,000 ft) | 173.0 m/s (386.9 mph) | 170.5 m/s (381.5 mph) |
| 4,572 m (15,000 ft) | 173.1 m/s (387.3 mph) | 176.0 m/s (393.8 mph) |
| 5,486 m (18,000 ft) | 172.7 m/s (386.3 mph) | 181.5 m/s (406.0 mph) |
| 6,401 m (21,000 ft) | 171.2 m/s (383.0 mph) | 186.8 m/s (417.8 mph) |
| 7,315 m (24,000 ft) | 169.3 m/s (378.8 mph) | **187.2 m/s (418.8 mph)** |
| 8,230 m (27,000 ft) | — | 186.5 m/s (417.3 mph) |
| 9,144 m (30,000 ft) | — | 184.4 m/s (412.6 mph) |
| 10,058 m (33,000 ft) | — | 181.0 m/s (404.9 mph) |
| 10,973 m (36,000 ft) | — | 174.9 m/s (391.2 mph) |

The report also gives the losses with the air cleaner: up to −7.4 m/s (−16.5 mph) at 10,973 m with the elements open to the intake. The RAE aircraft is faster than BS.543 by about 3 % at the FS full-throttle height. The aircraft weight is not given in the summary.

**Level speed at +25 lb/in², 150 grade (JL.165)**

- Rolls-Royce [RR-JL165]: 158.3 m/s (354 mph) at sea level, MS gear; 164.1 m/s (367 mph) @ 975 m (3,200 ft); 168.5 m/s (377 mph) @ 3,048 m (10,000 ft) FS; 177.5 m/s (397 mph) @ 4,389 m (14,400 ft); 7,234 lb.
- A&AEE [AAEE-JL165]: 162.7 m/s (364 mph) @ 853 m (2,800 ft) MS; 173.9 m/s (389 mph) @ 4,206 m (13,800 ft) FS. A&AEE estimates the gain from +18 to +25 lb at about 13.4 m/s (30 mph) below full-throttle height.
- Secondary sources say JL.165 was about 15 mph slower than average in the A&AEE trial. Treat it as a low-side sample.

**Climb**

| Source | Values |
|---|---|
| BS.543, +18 lb [AAEE-BS543] | 23.5 m/s (4,620 ft/min) at SL; 23.9 m/s (4,700 ft/min) @ 2,134 m (7,000 ft) MS; 19.6 m/s (3,860 ft/min) @ 5,486 m (18,000 ft) FS; 10.8 m/s (2,125 ft/min) @ 9,144 m. Time to 3,048 / 6,096 / 9,144 m (10,000 / 20,000 / 30,000 ft): 2.15 / 4.75 / 8.4 min. Service ceiling 12,466 m (40,900 ft); estimated absolute ceiling 12,588 m (41,300 ft) |
| BS.310 with Merlin 66, Supermarine [SPIT-MK9-PAGE] | 24.6 m/s (4,850 ft/min) @ 1,829 m (6,000 ft) MS; 22.9 m/s (4,500 ft/min) @ 5,029 m (16,500 ft) FS |
| JL.165, +25 lb, Rolls-Royce [RR-JL165] | 29.2 m/s (5,740 ft/min) at SL; 25.8 m/s (5,080 ft/min) at 1,524 and 3,048 m; 22.7 m/s (4,470 ft/min) at 4,572 m; 18.9 m/s (3,720 ft/min) at 6,096 m; 15.0 m/s (2,950 ft/min) at 7,620 m; 11.2 m/s (2,200 ft/min) at 9,144 m |
| JL.165, +25 lb, A&AEE [AAEE-JL165] | 25.8 m/s (5,080 ft/min) up to 152 m (500 ft) MS; 22.0 m/s (4,335 ft/min) @ 3,475 m (11,400 ft) FS radiator flaps open, 24.1 m/s (4,750 ft/min) with them shut |
| Recommended climbing speed | 80.5 m/s (180 mph) IAS, sea level to operating height [AP1565J] §40 |

**Stall, handling and limits**

| Item | Value | Source |
|---|---|---|
| Stall, engine off, IAS, aircraft **without** rear-view fuselage and **with clipped wings** | Gear and flaps up: 40.2 m/s (90 mph) at 7,150 lb; 41.6 m/s (93 mph) at 7,800 lb; 44.7 m/s (100 mph) at 8,700 lb. Gear and flaps down: 33.5–35.3 m/s (75–79 mph) at 7,150 lb; 35.8 m/s (80 mph) at 7,800 lb; 37.6 m/s (84 mph) at 8,700 lb | [AP1565J] §42 |
| Full-span wing correction | "On aircraft with full span wings these speeds are reduced (at all loads) by some 3–6 mph" | [AP1565J] §42 |
| Rear-view fuselage, clipped | Up 42.5 m/s (95 mph) / down 37.1–37.6 m/s (83–84 mph) at 7,150 lb; 51.4–52.3 m/s (115–117 mph) up at 8,700 lb. The 7,800 lb entries are garbled in the OCR, so read them from the scan | [AP1565J] §42 |
| Stall warning | Tail buffet about 4.5 m/s (10 mph) IAS before the stall; at the stall either wing and the nose drop gently | [AP1565J] §41 |
| Max diving speed | 201.2 m/s (450 mph) IAS from SL to 20,000 ft (M 0.85); 430 mph to 25,000 ft; 390 mph to 30,000 ft; 340 mph to 35,000 ft; 310 mph above that | [AP1565J] §52 |
| Gear / flaps limit | 71.5 m/s (160 mph) IAS | [AP1565J] §52 |
| Take-off roll | not found | — |
| Sustained turn | not found in a primary source. AFDU tactical trials comparing the Spitfire IX with the Bf 109 G and Fw 190 are hosted ([SPIT-MK9-PAGE] links) but give qualitative results | — |
| Zero-lift drag | Not tabulated for the IX. An RAeS paper derives a Spitfire total CD of about 0.021 from RAE data and gives CD0 ≈ 0.02 as typical; these are not Mk IX specific | [RAES-SPIT] |
| Roll rate | Available in [NACA868-CHART] and NACA WR L-334 (Mk VA, metal-covered ailerons); not digitised | — |

**Quality rating: A.** Six independent primary tests of Merlin 66 aircraft agree on FS-gear peak speed to within ±2.5 % (178–187 m/s / 397–419 mph; the RAE aircraft is the fast outlier). The pilot's notes give stall speeds at three weights, and the NACA gives measured geometry. The airfoil designation conflict and the missing IX length, height and track are the gaps.

**Geometry for modelling:** good. The Spitfire is very well documented in drawings and survivors. The NACA table gives planform, incidence and tail areas, which most types lack.

---

## 4. Spitfire F Mk XIV (UK), alternative

| Item | Value | Source |
|---|---|---|
| Airfoil | NACA 2213 / 2209.4 (same as the IX per Lednicer) | [LEDNICER] |
| Prototype JF.319 (converted Mk VIII, Griffon 61-type; production Griffon 65 has a higher MS supercharger gear ratio) | 174.8 m/s (391 mph) @ 1,539 m (5,050 ft) MS; 199.4 m/s (446 mph) @ 7,742 m (25,400 ft) FS. The hosting page also gives 25,900 ft. Climb 26.0 m/s (5,110 ft/min) MS and 18.3 m/s (3,600 ft/min) FS (a second set reads 5,040 and 3,550). Speeds corrected to 95 % of take-off weight | [AAEE-JF319] (via search summary of the spitfireperformance.com reproduction) |
| Production Griffon 65 aircraft tests, weights, propeller diameter, stall | not found in this pass | — |

**Quality rating: B.** The flagship figure comes from a prototype with a non-production engine, so production-aircraft figures need more research. It would bring a Griffon (opposite-handed propeller) and very high climb.

---

## 5. Spitfire Mk VB (UK), alternative

| Item | Value | Source |
|---|---|---|
| W.3134 (Merlin 45, +9 lb, 3000 rpm level / 2850 rpm climb), 6,525 lb (2,960 kg) | 165.9 m/s (371 mph) @ 6,126 m (20,100 ft); climb 16.5 m/s (3,250 ft/min) @ 4,633 m (15,200 ft); 6.4 min to 6,096 m; service ceiling 11,430 m (37,500 ft) | [AAEE-W3134] (via search summary of spitfireperformance.com and a forum list of trials) |
| AA.878 (Vc) at combat rating | Max level 165.0 m/s (369 mph) @ 3,962 m (13,000 ft); climb 18.8 m/s (3,710 ft/min) @ 2,682 m (8,800 ft) | [WWIIAP-SPIT5] (search summary) |
| NACA-measured Mk VA geometry | See §3.1. Empty 2,250 kg (4,960 lb); normal gross 2,829 kg (6,237 lb); Rotol three-blade 3.30 m (10 ft 10 in), 0.477:1 | [NACA-L-334] |

**Quality rating: A−** for data, but it is mismatched against a 1944 P-51D and Bf 109 G-6.

---

## 6. Hawker Tempest V (UK), alternative

| Item | Value | Source |
|---|---|---|
| Airfoil, root / tip | Hawker H/1414/37.5 (14 %) / Hawker H/1410/37.5 (10 %) | [LEDNICER] |
| A&AEE JN.731 (3rd production, Sabre IIA, 1 May 1944) | Level at combat rating (+9 lb, 3700 rpm; full +9 not always reached): 168.1 m/s (376 mph) at SL; 183.7 m/s (411 mph) @ 2,012 m (6,600 ft) MS; 193.1 m/s (432 mph) @ 5,608 m (18,400 ft) FS; 181.1 m/s (405 mph) @ 8,534 m (28,000 ft). Climb at combat rating 22.3 m/s (4,380 ft/min) at SL; 15.2 m/s (3,000 ft/min) @ 4,115 m (13,500 ft) FS. Time to 6,096 m: 6.55 min. Service ceiling 10,363 m (34,000 ft) | [AAEE-JN731] |
| Weights for JN.731 | Climb at 5,207 kg (11,480 lb) take-off weight; level speeds corrected to 4,944 kg (10,900 lb) | [AAEE-JN731] (search summary of the tp.html page) |
| Sabre IIB, +11 lb, 3850 rpm | 1,805 kW (2,420 bhp) at SL; Tempest V with Sabre IIB 194.5 m/s (435 mph) @ 19,000 ft | [TEMPEST-PAGE] |
| RAE JN.763, 150 grade, +10.5 lb | 175.7 m/s (393 mph) at SL | [TEMPEST-PAGE] |
| Span, area, empty weight, propeller diameter, stall | not found in this pass | — |

**Quality rating: B.** It would be a distinctive heavy, fast low-altitude aircraft, but power ratings vary between batches and the geometry was not researched to primary level.

---

## 7. Messerschmitt Bf 109 G-6 (DE), recommended

Variant studied: **Bf 109 G-6 with a DB 605A** and VDM 9-12087 3.0 m three-blade propeller, without MW50 or GM-1, on B4 (87 octane) fuel.

- Combat and climb rating (Steig- und Kampfleistung): 1.30 ata, 2600 rpm.
- Take-off and emergency rating (Start- und Notleistung): 1.42 ata, 2800 rpm. Secondary sources say it was released for service around September–October 1943 [KURF-G-TABLE].

The G-6 was chosen over the G-10, G-14 and K-4 because it has a manufacturer flight test, a manufacturer type table, an official GL/C-E2 data sheet and Hoerner's published drag analysis. The later variants rely mostly on calculated curves.

### 7.1 Geometry

| Item | Value | Source |
|---|---|---|
| Wing area / aspect ratio | 16.05 m² (172.8 ft²) / 6.13 | [GLCE2-G6-44] |
| Wing area (type table) | 16.1 m² | [MTT-BAUREIHEN-43] |
| Wing area (Hoerner) | 15.98 m² (172 ft²); aspect ratio 6.1 | [HOERNER-FDD] |
| Wingspan | 9.924 m (32 ft 6.7 in) per handbook transcription; 9.92 m (derived from area and aspect ratio). Hoerner gives 9.75 m (32 ft) | [FLUGLEX-G6], [HOERNER-FDD] |
| Length | 8.94 m (29 ft 4 in) per handbook transcription; Hoerner gives 8.84 m (29 ft) | [FLUGLEX-G6], [HOERNER-FDD] |
| Height, tail down | about 2.5 m; the transcription is truncated. Secondary sources give 2.60 m | [FLUGLEX-G6] |
| Wheel track | 2.062 m (6 ft 9.2 in) | [FLUGLEX-G6] |
| Airfoil, root / tip | NACA 2R1 14.2 / NACA 2R1 11.35 | [LEDNICER] |
| Thickness ratio | 14.2 % at the root, 11.3 % near the tips | [HOERNER-FDD] |
| Twist | "There is no twist built into the wing of the Me-109" | [HOERNER-FDD] |
| Leading-edge slats | Automatic, roller-mounted. Opening is sensitive to manufacturing quality (Messerschmitt test report 109 10 E 42, 13.7.42) | [WWIIAP-109G] |
| Tail areas | not found | — |

### 7.2 Masses and loads

GL/C-E 2 data sheet for the G-6, values marked "Rechnung" (calculation), 13.8.44 [GLCE2-G6-44]:

| Item | Value |
|---|---|
| Leergewicht (empty) | 2,268 kg (5,000 lb) |
| Rüstgewicht (equipped) | 2,679 kg (5,906 lb) |
| Weapons / armour | 135 kg / 78 kg (298 / 172 lb) |
| Crew | 100 kg (220 lb) |
| Fuel | 296 kg (653 lb); about 400 L at 0.74 kg/L **(derived)**, which matches the 400 L tank in [MTT-LZ-44] |
| Oil | 33 kg (73 lb) |
| Ammunition | 88 kg (194 lb) |
| **Abfluggewicht (take-off)** | **3,196 kg (7,046 lb)**; the items sum exactly to this |
| Armament | 1 × MG 151/20 (engine), 2 × MG 131 (fuselage); optional 2 × MG 151 gondolas, 2 × 21 cm rockets, 300 L drop tank, 250 kg bomb |

Other weights:

| Item | Value | Source |
|---|---|---|
| Type table G-6 (no ETC, no pressurised cockpit, no GM-1) | 3,350 kg (7,385 lb) | [MTT-BAUREIHEN-43] |
| Official G-6 figure | 3,100 kg; source page summarises it as Steig- und Kampfleistung data | [KURF-G-TABLE] |
| G-6 trop flight test | 3,260 kg (7,187 lb) take-off for climb; 3,310 kg (7,297 lb) for take-off and landing measurements | [MTT-109-10-L-43] |
| Hoerner drag analysis | 3,039 kg (6,700 lb) | [HOERNER-FDD] |
| CG | Longitudinal stability neutral point in climb at combat power about 30 % t_aero; "clearly stable" in level flight up to 30 % | Messerschmitt 109 14 E 42 via [WWIIAP-109G] |
| CG limits | not found | — |

### 7.3 Engine and propeller

| Item | Value | Source |
|---|---|---|
| Engine | DB 605A, inverted V-12, single-stage supercharger with hydraulic coupling (variable speed) | [GLCE2-G6-44] |
| Startleistung (take-off) | 1,085 kW (1,475 PS) | [GLCE2-G6-44] |
| Steig- u. Kampfleistung at 0 km | 963 kW (1,310 PS) | [GLCE2-G6-44] |
| Steig- u. Kampfleistung at rated altitude | 919 kW (1,250 PS) @ 5.8 km | [GLCE2-G6-44] |
| Höchste Dauerleistung (max continuous) | 791 kW (1,075 PS) at 0 km; 794 kW (1,080 PS) @ 5.5 km | [GLCE2-G6-44] |
| Ratings | 1.30 ata / 2600 rpm combat and climb; 1.42 ata / 2800 rpm take-off and emergency | [KURF-G-TABLE], [RECHLIN-1586] |
| Propeller | VDM 9-12087, 3.0 m (9 ft 10 in), three blades, electrically adjustable pitch | [GLCE2-G6-44], [MTT-109-10-L-43] |
| Rotation | Not stated in any source read. Wartime tests report "a marked swing to the left … firm right rudder was needed" [209GRP-G2], which suggests a right-hand (clockwise from the cockpit) propeller **(derived, unconfirmed)** | — |
| Fuel | B4 (87 octane) assumed for the DB 605A; the sources read do not state it | not found |

### 7.4 Performance

**GL/C-E 2 data sheet, G-6, 13.8.44 (calculated)** [GLCE2-G6-44]:

| Item | Value |
|---|---|
| Vmax at combat rating, ground | 141.7 m/s (510 km/h / 317 mph) at 1,260 PS |
| Vmax at combat rating, full-throttle height | 175.0 m/s (630 km/h / 391 mph) @ 6.6 km (21,654 ft) at 1,230 PS |
| Vmax at emergency rating (1.42 ata), ground | 147.2 m/s (530 km/h / 329 mph) at 1,440 PS |
| Vmax at emergency rating, full-throttle height | 177.8 m/s (640 km/h / 398 mph) @ 6.6 km at 1,340 PS |
| Max continuous | 133.3 m/s (480 km/h) at 0 km; 165.3 m/s (595 km/h) @ 6.0 km |
| Climb rate at SL | 17.0 m/s (3,346 ft/min) |
| Time to 6 km | 6.0 min |
| Service ceiling | 11.2 km (36,745 ft) at 3,200 kg |
| Landing speed | 40.6 m/s (146 km/h / 91 mph) at 2,900 kg |
| Take-off roll | Possibly 400 m; the cell is barely legible, so treat as **not confirmed** |

**Messerschmitt type table "Flugleistungen Me 109 G-Baureihen", 17 Aug 1943** [MTT-BAUREIHEN-43]. G-6 at Steig- und Kampfleistung, 3,350 kg, without wheel-well covers, with MG 131 cowling bumps and tail wheel half-retracted:

- 139.4 m/s (502 km/h) at sea level; 172.2 m/s (620 km/h) @ 6.5 km.
- 6.5 min to 6 km; 16.5 m/s (3,248 ft/min) at sea level; ceiling 11.4 km.
- Notes give possible gains: wheel-well covers +11–14 km/h; improved MG 131 installation +7–9 km/h; fully retractable tail wheel +3–4 km/h; GM-1 about +30 km/h at 8 km.

**Messerschmitt flight test 109 10 L 43, 16.6.43 (G-6 trop, DB 605A, combat power, fully equipped)** [MTT-109-10-L-43]:

- Sea level 135.9–136.8 m/s (304–306 mph); 169.4 m/s (379 mph) at a full-throttle height of 6,420 m (21,063 ft).
- Fastest condition (no wing weapons, no sand filter, wheel covers fitted): 142.2 m/s (318 mph) at sea level.
- Drag increments measured: 2 × underwing weapons about −7 mph; sand filter −6 to −7 mph; 2 × 50 kg bombs about −4 mph; wheel covers +6 to +7 mph.
- Ceiling 11,130 m (36,516 ft) at 3,260 kg.
- Take-off (average of 7, not corrected to zero wind) at 3,310 kg: ground roll 429 m (1,407 ft); 685 m (2,247 ft) to 20 m. Landing: 504 m (1,654 ft) roll; 1,143 m (3,750 ft) from 20 m.

**Related data for cross-checks:**

- Rechlin Kennblatt Bf 109 G-1, 1.30 ata / 2600 rpm [RECHLIN-1586]: 145.8 m/s (525 km/h) at SL; 180.3 m/s (649 km/h) @ 7 km; climb 21 m/s at SL; full-throttle height 6.4 km level and 5.7 km in climb; take-off to 20 m 585 m.
- Messerschmitt Leistungszusammenstellung Me 109 G, 14.1.44 [MTT-LZ-44]: basic G-1, 6,724 lb (3,050 kg), 314 mph (140.4 m/s) at 0 ft and 391 mph (174.8 m/s) at 21,654 ft; 3,427 ft/min (17.4 m/s) at SL.
- Messerschmitt 109 05 E 43 dive test [WWIIAP-109G]: M 0.805 reached at 7.0 km; 251.7 m/s (906 km/h, 563 mph) TAS at 5.8 km; 2,900 kg.
- Drag increments [WWIIAP-109G]: un-faired 160 L tank −19 mph; 190 L tank mock-up −13 km/h; 2 × MK 108 gondola mock-up −4 mph; landing-gear doors +8 km/h.

**Drag analysis, Hoerner (1965)** [HOERNER-FDD] ch. XIV, "Drag analysis of a fighter airplane": Me 109 G (1944), 6,700 lb, Vmax 610 km/h at 22,000 ft, 1,200 hp.

- Total drag coefficient at max speed CD = 0.036 (on wing area), from estimated propeller efficiency η = 0.85 plus exhaust thrust.
- Effective aspect ratio 5.8, induced CDi ≈ 0.0025 at CL = 0.21.
- Parasite drag area f = 0.539 m² (5.8 ft²), giving **CD0 ≈ 0.0337 (derived)**.
- Breakdown of total drag: wing 37.5 %, fuselage and canopy 13.7 %, tail 6.9 %, engine and radiators 23.3 %, appendages 11.4 %, induced 7.2 %.
- Caveat: Hoerner's text names the engine "DB 601A" although the aircraft is a G series. This CD0 is roughly double Loftin's P-51D value, which is consistent with the known difference in cleanliness.

**Not found for the G-6:** a tabulated clean and dirty stall speed (only the GL/C-E2 landing speed above), sustained turn, glide ratio, and a full-envelope independent flight test at 1.42 ata. Allied tactical trials of a G-6/U-2 exist (linked from [WWIIAP-109G]) but were not read in this pass.

**Quality rating: B.**

- **Primary data:** one manufacturer flight test of a G-6 (tropical, fully equipped); type tables and the GL/C-E2 sheet, which are partly calculated; Rechlin and Messerschmitt tests of the G-1/G-2; and a peer-respected drag analysis.
- **Spread:** sea-level speed at combat power ranges from 136 to 142 m/s (304–318 mph) across Messerschmitt documents, about ±2.5 % around the mean. It depends on wheel covers, gondolas, sand filter and the MG 131 bumps, so the exact `aircraft.ron` configuration must name one document.
- **1.42 ata figures:** only calculated values were found.

**Geometry for modelling:** good. Many survivors and well-known drawings exist. The 2R1 section ordinates were not found.

---

## 8. Focke-Wulf Fw 190 A-8 (DE), alternative (the strongest radial option)

GL/C-E 2 Flugzeug-Entwicklungs-Blatt Fw 190 (J), Nr. 7578/44, issued 1.11.1944, values "Fi[rma]" as of 11.5.44 [GLCE2-A8]. The scan is partly hard to read; uncertain cells are flagged.

| Item | Value | Source |
|---|---|---|
| Wing area / aspect ratio | 18.3 m² (197 ft²) / 6.0 → span about 10.48 m **(derived)**. A published span figure was not found | [GLCE2-A8] |
| Airfoil, root / tip | NACA 23015.3 / NACA 23009 | [LEDNICER] |
| Engine | BMW 801 D: Startleistung 1,324 kW (1,800 PS); Steig- u. Kampfleistung at 0 km 1,580 PS; at altitude 1,360 PS / 5.2 km (legibility uncertain); Dauerleistung 1,380 PS at 0 km and 1,210 PS / 5.5 km (legibility uncertain) | [GLCE2-A8] |
| Propeller | VDM, 3.3 m (10 ft 10 in), three blades | [GLCE2-A8] |
| Weights | Rüstgewicht 3.2 t; crew 0.1 t; fuel 0.45 t (640 L); oil 0.04 t; ammunition 0.28 t (legibility uncertain); Abfluggewicht 4,365 kg (9,623 lb), 4,680 kg with a 300 L drop tank. The listed items sum to about 4.07 t, not 4.365 t; unresolved | [GLCE2-A8] |
| Vmax, combat rating | 148.6 m/s (535 km/h) at ground; 171.7 m/s (618 km/h) @ 5.8 km | [GLCE2-A8] |
| Vmax, emergency rating | 154.2 m/s (555 km/h) at ground; 179.2 m/s (645 km/h) @ 6.2 km | [GLCE2-A8] |
| Climb | 14.4 m/s (2,835 ft/min) at SL; 13.4 min to 8 km | [GLCE2-A8] |
| Service ceiling | 10.3 km at 4.12 t | [GLCE2-A8] |
| Take-off | Roll 350 m; 650 m to 20 m | [GLCE2-A8] |
| Landing speed | 45.8 m/s (165 km/h) at 3.8 t | [GLCE2-A8] |
| Other Focke-Wulf charts | 13.11.43: 346 mph SL / 400 mph @ 6.3 km, climb 13.4 m/s SL. 12.1.44 and 1.10.44: 359 mph SL / 405 mph @ 5.5 km. 25.10.44: 352 mph SL / 405 mph @ 5.5 km | [FW-A8-PAGE] |
| Langenhagen flight tests of A-8 W.Nr. 733705 | Nr. 1 (23.10.44): 146.2 m/s (327 mph) SL / 168.1 m/s (376 mph) @ 6.15 km. Nr. 2 (21.11.44): 149.3 m/s (334 mph) SL / 171.2 m/s (383 mph) @ 6.1 km | [FW-A8-PAGE] |
| Erhöhte Notleistung (from July 1944) | Boost 1.42 → 1.58 ata in low gear and 1.42 → 1.65 ata in high gear; +22 km/h low, +25 km/h high; 10 min limit | [FW-TD284] |
| ETC 501 rack drag | −12 km/h at SL; −15 km/h at 6 km | [FW-A8-PAGE] |

**Quality rating: B.** There are plenty of primary documents, but they disagree by 9 % at sea level: the Langenhagen individual-aircraft tests are much slower than the company charts. That is outside the ±5 % gate unless one document is pinned and justified.

It is the best radial-engine alternative for gameplay diversity: BMW 801 radial, very high roll rate, a different stall character, and wide-track gear.

---

## Sources

Every source below was opened or its content seen in this research pass, unless marked "listed only".

### United States

- **[WF-15342]** Flight Test Engineering Branch, Wright Field. *Flight Tests on the North American P-51D Airplane, AAF No. 44-15342*, Memo Report TSCEP5E-1908, 15 June 1945. Transcription and charts: http://www.wwiiaircraftperformance.org/mustang/p51d-15342.html
- **[NAA-46-130]** North American Aviation. *Performance Calculations for Model P-51D Airplane (N.A.A. Model NA-122)*, Report NA-46-130, 6 Feb 1946. http://www.wwiiaircraftperformance.org/mustang/p-51d-na-46-130.html
- **[AN01-60JE-1]** *Pilot's Flight Operating Instructions, Army Model P-51D-5, British Model Mustang IV Airplanes*, AN 01-60JE-1, 5 April 1944 (scan, 78 pp.). http://www.wwiiaircraftperformance.org/mustang/P-51D-manual-5april44.pdf
- **[V1650-CURVE]** V-1650-3/-7 power curve (image, listed only). http://www.wwiiaircraftperformance.org/mustang/V-1650-3_7_power_curve.jpg
- **[P51D-ROLL]** P-51D roll chart (image, listed only). http://www.wwiiaircraftperformance.org/mustang/P-51D_roll.jpg
- **[P51D-DIVE]** *Compressibility Dive Tests Part I on North American P-51D Airplane (Mustang IV), AAF No. 44-14134* (listed only). http://www.wwiiaircraftperformance.org/mustang/p-51d-dive-27-feb-45.pdf
- **[LOFTIN]** Loftin, L. K. Jr. *Quest for Performance: The Evolution of Modern Aircraft*. NASA SP-468, 1985. Ch. 5 and Appendix A, Table III, p. 484. https://ntrs.nasa.gov/citations/19850023776
- **[NASM]** Smithsonian National Air and Space Museum. *North American P-51D-30-NA Mustang*, object A19600300000. https://airandspace.si.edu/collection-objects/north-american-p-51d-30-na-mustang/nasm_A19600300000
- **[INGENIUM]** Canada Aviation and Space Museum. *North American P-51D Mustang IV* (collection highlight; secondary). https://ingenium.ca/aviation/en/collection-highlight/north-american-p-51d-mustang-iv/
- **[WF-26167]** Flight Test Engineering Branch, Wright Field. *Flight Tests on the Republic P-47D Airplane, AAF No. 42-26167 Using 44-1 Fuel*, Memo Report Eng-47-1774-A, 15 July 1944. https://www.wwiiaircraftperformance.com/org/p-47/p47-26167.html
- **[WWIIAP-P47]** Index of other P-47 reports, as linked from the forum and site listings (listed only). For example http://www.wwiiaircraftperformance.org/p-47/P-47D_43-75035_Eng-47-1652-A.pdf and http://www.wwiiaircraftperformance.org/p-47/17june44-progress-report.pdf

### United Kingdom

- **[AP1565J]** Air Ministry. *Pilot's Notes, Spitfire IX, XI & XVI*, Air Publication 1565J, P & L (3rd ed.) (scan with OCR). http://www.zenoswarbirdvideos.com/Images/spit/SPIT9MANUAL.pdf
- **[NACA-L-334]** Vensel, J. R. and Phillips, W. H. *Measurements of the Flying Qualities of a Supermarine Spitfire VA Airplane*. NACA Wartime Report L-334, Sept 1942. https://ntrs.nasa.gov/citations/19930092582
- **[SPIT-MK9-PAGE]** Williams, M. and Stirling, N. *Spitfire Mk IX Performance Testing*. This page reproduces and summarises the A&AEE, RAE, Rolls-Royce and Air Ministry documents listed below, and hosts the Air Ministry aircraft data cards and the A.I.2(g) 20 March 1943 comparison. https://wwiiaircraftperformance.com/org/spitcom/mk9/spitmkIX.html
- **[AAEE-BS543]** A&AEE Boscombe Down. *The performance of Spitfire IX aircraft fitted with high and low altitude versions of the intercooled Merlin engine* (BS.543 Merlin 66, BS.551 Merlin 70), 4 March 1943. In [SPIT-MK9-PAGE].
- **[AAEE-MA648]** A&AEE. *Spitfire LF Mk IX MA.648, Merlin 66: level speed trials with S.U. Mark II single point fuel injection pump*, 31 March 1944. In [SPIT-MK9-PAGE].
- **[RR-JL165]** Rolls-Royce Ltd, Hucknall. *Spitfire J.L.165, Merlin 66 at 25 lbs boost pressure*, 8 Oct 1943. In [SPIT-MK9-PAGE]; also https://www.spitfireperformance.com/jl165rr.html
- **[AAEE-JL165]** A&AEE. *Spitfire IX JL.165, Merlin 66: trials at +25 lb/sq.in boost with Rotol 4 blade propeller*, ref. CTO/AS.56/80, 1 Feb 1944. In [SPIT-MK9-PAGE].
- **[RAE-AIRCLEANER]** RAE Farnborough. *The loss of aircraft performance due to the inclusion of air cleaner elements in the universal intake of a Spitfire IX aircraft*, Oct 1944. In [SPIT-MK9-PAGE].
- **[AAEE-EN524]** A&AEE. *Spitfire HF Mk IX EN.524, Merlin 70: comparative performance trials with three propeller/reduction gear combinations*, 3 Aug 1943. In [SPIT-MK9-PAGE].
- **[AB197-WL]** *Spitfire IX (AB.197) weights and loading* (Merlin 61). https://wwiiaircraftperformance.com/org/spitcom/mk9/spitmkIX_Weights_and_Loading.html
- **[AAEE-JF319]** A&AEE. *Spitfire F Mk VIII (conversion) JF.319, prototype Mk XIV: climb and level speed performance*. https://www.spitfireperformance.com/jf319.html (seen via search summary only; site now redirects).
- **[AAEE-W3134]** A&AEE. *Spitfire VB W.3134 (Merlin 45)*, 1941. http://www.spitfireperformance.com/w3134.html (seen via search summary only).
- **[WWIIAP-SPIT5]** *Spitfire Mk V Performance Testing* (AA.873, AA.878, AB.320). https://www.wwiiaircraftperformance.com/org/spitcom/mk5/spitmkV.html (seen via search summary only).
- **[ZENO-SPIT2]** Spitfire IIA/IIB "Vital Statistics" page (secondary). http://zenoswarbirdvideos.com/Spitfire2_Manual.html
- **[RAES-SPIT]** *The Aerodynamics of the Spitfire*. Journal of Aeronautical History (RAeS). https://www.aerosociety.com/media/4953/the-aerodynamics-of-the-spitfire.pdf (seen via search summary only).
- **[RAES-HIST]** *Aerodynamics as the basis of aviation: how well did it do?* Journal of Aeronautical History (RAeS). https://www.aerosociety.com/media/8042/aerodynamics-as-the-basis-of-aviation-how-well-did-it-do.pdf (seen via search summary only).
- **[AAEE-JN731]** A&AEE. *Tempest V JN.731 (Sabre IIA): performance and position error measurements*, 1 May 1944. http://www.wwiiaircraftperformance.org/tempest/tp.html, summarised at https://www.wwiiaircraftperformance.com/org/tempest/tempest-V.html
- **[TEMPEST-PAGE]** Williams, M. and Stirling, N. *Tempest V Performance* (JN.731, JN.798, JN.763 RAE, Sabre IIB data). https://www.wwiiaircraftperformance.com/org/tempest/tempest-V.html

### Germany

- **[WWIIAP-109G]** *Me 109 G Flight Testing*. Index and translations of Messerschmitt Versuchsberichte 109 09 L 42 to 109 01 L 44, the Rechlin Kennblatt and others. http://www.wwiiaircraftperformance.org/me109/me109g.html
- **[MTT-109-10-L-43]** Messerschmitt AG Augsburg. *Leistungsmessung Me 109 G-6 Tropen mit DB 605 A; Einfluß verschiedener Anbauten*, Versuchsbericht 109 10 L 43, 16.6.43. http://www.wwiiaircraftperformance.org/me109/VB-109-10-L-43.pdf (translation: http://www.wwiiaircraftperformance.org/me109/me109g-16476.html)
- **[MTT-LZ-44]** Messerschmitt AG. *Leistungszusammenstellung Me 109 G*, 14.1.44. Summarised in [WWIIAP-109G]; see also http://kurfurst.org/Performance_tests/109G_Leistungzusammenstellung/Leistungzusammenstellung109G.html
- **[RECHLIN-1586]** E-Stelle Rechlin. *Kennblatt Bf 109 G-1 mit DB 605 A*, Test Nr. 1586, p. 7 (Flugleistungen). Transcribed in [WWIIAP-109G]; image http://www.wwiiaircraftperformance.org/me109/Bf_109_G-1_Kennblatt_Flugleistungen.jpg
- **[GLCE2-G6-44]** RLM GL/C-E 2. *Flugzeug-Entwicklungs-Blatt Me 109 G-6, G-6/AS, G-6/U4*, values "Rechnung 13.8.44" (scan). http://www.wwiiaircraftperformance.org/me109/me109g6-glce2-13aug44.jpg
- **[MTT-BAUREIHEN-43]** Messerschmitt AG. *Flugleistungen Me 109 G-Baureihen* (A IV/260/48), signed 17 Aug 1943; transcribed by kurfurst.org. http://kurfurst.org/Performance_tests/109G1-6_datasheet/109G_perftable_EN.html
- **[KURF-G-TABLE]** kurfurst.org commentary on the same page about 1.30/1.42 ata ratings and their release (secondary). Same URL as [MTT-BAUREIHEN-43].
- **[HOERNER-FDD]** Hoerner, S. F. *Fluid-Dynamic Drag*, self-published, 1965, ch. XIV "Complete Aircraft", §2 "Drag analysis of a fighter airplane", pp. 14-3 to 14-7 (excerpt scan). http://www.wwiiaircraftperformance.org/me109/Hoerner-Me_109.pdf
- **[209GRP-G2]** No. 209 Group RAF. *Test of Me.109G-2 (Trop)*, Jan 1943; transcribed by kurfurst.org. http://www.kurfurst.org/Tactical_trials/109G2_britg2trop/MET109Gtrop_tests.html (seen via search summary).
- **[FLUGLEX-G6]** flugzeug-lexikon.de. *Messerschmitt Bf 109 G-6* (transcription of the Flugzeug-Handbuch "Abmessungen"; secondary). https://www.flugzeug-lexikon.de/ILA_2010/Historische_Flugzeuge/Messerschmitt_Bf_109_G-6/messerschmitt_bf_109_g-6.html (seen via search summary).
- **[GLCE2-A8]** RLM GL/C-E 2. *Flugzeug-Entwicklungs-Blatt Fw 190 (J)*, Nr. 7578/44, 1.11.1944, values as of 11.5.44 (scan). http://www.wwiiaircraftperformance.org/fw190/fw190-a8-glce2.jpg
- **[FW-A8-PAGE]** *FW 190 A-8 Performance*. Summary of Focke-Wulf charts of 13.11.43, 12.1.44, 25.10.44, 3.1.45 and 12.1.45, and of the Langenhagen Flugberichte for W.Nr. 733705. http://www.wwiiaircraftperformance.org/fw190/fw190a8.html
- **[FW-TD284]** Focke-Wulf. *Technische Beschreibung Nr. 284, Fw 190 A-8*, 30 Nov 1944 (quoted in [FW-A8-PAGE]). http://www.wwiiaircraftperformance.org/fw190/td284.pdf

### Airfoils and general

- **[LEDNICER]** Lednicer, D. *The Incomplete Guide to Airfoil Usage*. UIUC Airfoil Data Site. https://m-selig.ae.illinois.edu/ads/aircraft.html
- **[NACA868-CHART]** Roll-rate chart from NACA Report 868 (Toll, T. A., *Summary of Lateral-Control Research*, 1947) (image, listed only). http://www.wwiiaircraftperformance.org/naca868-rollchart.jpg
- Analytical definitions and section data for the NACA four-digit (22xx) and five-digit (230xx) families are in NACA TR 460 (Jacobs, Ward and Pinkerton, 1933), NACA TR 537 (Jacobs and Pinkerton, 1935) and Abbott and von Doenhoff, *Theory of Wing Sections* (1959). They are cited here as where to look and were not opened in this pass. The NAA/NACA 45-100 and NACA 2R1 ordinates were **not found**.

---

## Recommendation

### The three heroes

| Nation | Aircraft and exact variant | Reference configuration for `aircraft.ron` acceptance tests | Data quality |
|---|---|---|---|
| US | **North American P-51D Mustang**, Packard V-1650-7, Hamilton Standard four-blade 3.40 m (11 ft 2 in) | AAF 44-15342 as tested at Wright Field [WF-15342]: 4,427 kg (9,760 lb), wing racks fitted, WER 3000 rpm / 67 in Hg on grade 100/130, plus military and normal ratings | **A** |
| UK | **Supermarine Spitfire LF Mk IX**, Merlin 66 (Bendix-Stromberg), Rotol four-blade, full-span C wing | +18 lb/in², 3000 rpm, 100 octane. Speed from A&AEE BS.543 [AAEE-BS543] cross-checked with the RAE Oct 1944 table [RAE-AIRCLEANER]. Climb from BS.543. Stall from [AP1565J] at 7,150 / 7,800 / 8,700 lb with the full-span correction. +25 lb on 150 grade as an optional second rating [RR-JL165], [AAEE-JL165] | **A** |
| DE | **Messerschmitt Bf 109 G-6**, DB 605A, VDM 9-12087 3.0 m three-blade, no MW50 or GM-1 | GL/C-E2 sheet 13.8.44 [GLCE2-G6-44] at 3,196 kg for the 1.30 and 1.42 ata ratings. Messerschmitt 109 10 L 43 [MTT-109-10-L-43] as the measured cross-check. Hoerner's CD0 [HOERNER-FDD] as the drag anchor | **B** |

### Why these three

1. **Data.** The P-51D and Spitfire LF IX are the two best-documented piston fighters of the war: several independent primary flight tests agree within the PLAN §7.1 ±5 % gate, and each has an official pilot's manual with stall data. The Bf 109 G-6 is the best-documented German candidate.
   - It has a measured manufacturer test, an official data sheet, a type table, and Hoerner's published drag breakdown. That last item is rare and gives a defensible CD0 and drag-component split for the per-surface aerodynamic model in PLAN §7.1.
   - The G-10, G-14 and K-4 mostly rely on calculated curves and a disputed boost-clearance history.
   - The Fw 190 A-8's own sources disagree by 9 % at sea level.
2. **Matched era.** All three were operational together over north-west Europe in 1944. Their performance is close enough for fair matchups and their characters are different enough to matter:
   - **P-51D:** fastest at altitude, laminar wing, long range, mild stall.
   - **Spitfire LF IX:** lowest wing loading and best climb and turn, with gentle buffet warning before the stall.
   - **Bf 109 G-6:** small and heavily loaded wing with automatic slats, heavy controls at speed, strong left swing on take-off.
3. **Modelling.** All three have many survivors, public general-arrangement drawings and well-known outlines, which helps the LOD0 targets in PLAN §6.1. The Spitfire also has NACA-measured incidence, dihedral and tail areas.

### Trade-off the owner should decide: in-line vs radial

All three recommended heroes have **liquid-cooled V-12 engines**. That repeats the radiator damage model, the coolant-temperature systems and similar sound design. If engine-type diversity matters more than data quality, the best swaps are:

- **Germany: Fw 190 A-8 instead of the Bf 109 G-6.** BMW 801 radial; a very different roll and stall character. Data quality is B, and the reference document must be pinned (the GL/C-E2 sheet [GLCE2-A8] is the most complete). This is the stronger diversity option.
- **US: P-47D instead of the P-51D.** R-2800 radial with turbo-supercharger and water injection. Data quality is A−, but each MAP rating is effectively a different aircraft, and the Seversky S-3 section is poorly documented.

Suggestion: keep the recommended trio for the first full-fidelity pipeline, because it gives the strongest validation data, and make the Fw 190 A-8 the first aircraft of the next batch of four to six.

### Data gaps that will force `estimated = true`

**All three aircraft**

- Full aerodynamic coefficient tables: CL, CD and Cm against alpha, control derivatives, sideslip terms, post-stall behaviour and stall hysteresis. None of the documents provide these. They must be built from airfoil section data, Hoerner and Loftin methods, and DATCOM-style estimation, then tuned to the published performance points.
- Moments of inertia (Ixx, Iyy, Izz, Ixz): not found for any of the three.
- Propeller efficiency and thrust maps, and blade-angle schedules. Only diameter, blade count and pitch range (P-51D) are documented.
- Sustained turn rate and radius: **not found** for any of the three. The ±5 % turn test in PLAN §7.1 cannot be backed by published data and will need a decision. Options are to drop or soften the turn gate, or to derive a reference from the coefficient model and mark it estimated.
- Glide ratio: only Loftin's (L/D)max of 14.6 for the P-51D. Not found for the Spitfire IX or Bf 109 G-6.
- Roll rates: charts exist (NACA 868, P-51D roll chart) but were not digitised; that is a follow-up task.
- Engine power against altitude per supercharger gear as full curves: charts exist (V-1650-7, Merlin 66 HP chart, DB 605A curves) but were not digitised; that is a follow-up task.

**P-51D**

- NAA/NACA 45-100 section ordinates.
- Empty weight: 3,232 kg (7,125 lb) per Loftin against 3,463 kg (7,635 lb) per the NASM and Ingenium museums.
- Tail areas, wheel track and wheelbase, ammunition load and weight, CG limits.
- Explicit propeller rotation (currently inferred from trim).

**Spitfire LF IX**

- Mk IX-specific length, height, wheel track and late-pattern rudder area.
- Clipped-wing span and area, if clipped tips are modelled.
- Airfoil designation conflict: NACA 2212/2208 [NACA-L-334] against NACA 2213/2209.4 [LEDNICER]. Pick one and record the choice in `docs/decisions.md`.
- Merlin 66 propeller diameter. The 10 ft 9 in figure is from the Merlin 70 EN.524 tests.
- Take-off roll, LF IX empty weight (only the F IX AB.197 tare), and the weight for the RAE Oct 1944 table.

**Bf 109 G-6**

- 1.42 ata performance is calculated only (GL/C-E2 "Rechnung"); there is no flight test at that rating in the documents read.
- Stall speeds clean and dirty (only the landing speed of 146 km/h at 2.9 t), CG limits, tail areas, and 2R1 section ordinates.
- Exact tail-down height, and explicit propeller rotation (currently inferred from the documented left swing).
- Fuel grade not stated in the sources read.
- Take-off roll on the GL/C-E2 sheet is illegible; use the 109 10 L 43 measured values, which are not wind-corrected.

### Before locking any number into a test

- Re-read each figure from the scanned original rather than the hosting site's HTML transcription. Several transcriptions contain internal inconsistencies, noted inline above.
- Record the chosen document for every acceptance figure in that aircraft's `aircraft.ron` `source` field.
