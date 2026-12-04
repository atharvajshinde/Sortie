# Engine and propeller: design notes

**Scope.** This note specifies the piston-engine model, the propeller model and their coupling to the airframe:
- **Engine:** power versus altitude with single-stage, two-speed, two-stage, variable-speed and turbo superchargers (critical altitude, full-throttle height, ram); manifold pressure and RPM; boost, mixture and time-limited ratings; fuel flow; temperatures; the negative-g carburettor cut.
- **Propeller:** thrust and torque, the constant-speed governor, P-factor and propeller normal force, slipstream for tail effectiveness and swirl, gyroscopic coupling, windmilling and a stopped propeller.

The rigid-body side of the coupling (torque reaction and gyroscopic term) is in `flight-dynamics.md` §3.3 and §4.11.

**Used by:** M3 (engine/prop v1 and the first hero aircraft's calibration), M5 (cockpit gauges: boost/MAP, RPM, temperatures, fuel), M6 (engine sound is driven by RPM and MAP), M7 (engine damage), M8 (every new engine type).

**Sources.** These notes are original, written from the textbooks and NACA reports listed in §12. **(est.)** marks an engineering estimate to be tuned and flagged `estimated = true` in data files.

SI units are used internally. The table in §1 lists the unit conversions at the data boundary.

---

## 1. Units at the data boundary

Period documents use national units. Convert on load, and keep the original value and unit in the data file as a comment or field for traceability.

| Quantity | Source unit | Conversion |
|---|---|---|
| Manifold pressure (US) | inHg absolute | 1 inHg = 3 386.39 Pa |
| Boost (British) | lb/in² gauge, where gauge zero = 14.7 lb/in² absolute (standard atmosphere) | p_abs = (14.7 + boost) × 6 894.757 Pa |
| Ladedruck (German) | ata = kgf/cm² absolute | 1 ata = 98 066.5 Pa |
| Power | hp (mechanical, 745.70 W), PS (metric, 735.50 W) | as stated |
| Fuel consumption | gal/h (US 3.785 L, Imp 4.546 L), L/h | multiply by fuel density (≈ 0.72 kg/L for aviation gasoline **(est.)**, or as cited) |
| BSFC | lb/(hp·h) | 1 lb/(hp·h) = 1.690 × 10⁻⁷ kg/(W·s) |

## 2. Engine model

### 2.1 Architecture
We model the physical chain, not a power-versus-altitude lookup, because the chain handles part throttle, RPM changes, ISA+ΔT days, ram, gear changes and damage consistently:

    intake (ram) → supercharger stage(s) → inter/aftercooler → throttle / boost control → manifold
       → cylinders (air mass flow, volumetric efficiency) → indicated power (mixture)
       − friction − supercharger drive ± pumping → brake power → reduction gear → prop shaft

A **tabular mode** also exists: digitised published BHP(h) curves per rating and gear. It serves as the **test oracle** for the physical model (§9) and for early bring-up. It is never used in flight once the physical model passes calibration.

### 2.2 Intake and ram
The intake recovers part of the dynamic pressure. With the flight Mach number M, the ambient conditions p and T, and the ram recovery η_r:

    T_ram = T · (1 + ((γ−1)/2) M²)                             (total temperature; full recovery)
    p_ram = p · (1 + η_r ((γ−1)/2) M²)^(γ/(γ−1))

η_r = 0.6–0.9 **(est.)** per installation. It is fitted so that the full-throttle height "with ram" in published curves is reproduced: many British and US curves give both "static" and "with ram" rated altitudes, and the difference calibrates η_r.

### 2.3 Centrifugal supercharger stage
Impeller tip speed is U = π D_imp N_imp, with N_imp = G_s · N_crank (rev/s) and G_s the step-up gear ratio.

    specific work         w = μ_s U²                (μ_s = slip factor × power-input factor ≈ 0.85–0.95, est.)
    total temp. rise      ΔT = w / c_p              (c_p = 1004.7 J kg⁻¹ K⁻¹ for air at these temperatures)
    pressure ratio        PR = (1 + η_c ΔT / T_in)^(γ/(γ−1))
    drive power           P_sc = ṁ_air w / η_drive  (η_drive ≈ 0.95 gear train, est.)

η_c is the stage's adiabatic efficiency: 0.60–0.75 **(est.)** for period superchargers. It can optionally be a function of corrected impeller speed, η_c(N_imp/√T_in), if a compressor map is published. Surge and choke are not modelled. Real stages operated within their maps at rated conditions, and off-map operation (very high altitude, low RPM) is approximated by holding η_c at its edge value.

Ram and supercharging are multiplied: the stage inlet is (p_ram, T_ram), or the previous stage's outlet.

### 2.4 Supercharger configurations
These are data-driven variants of §2.3:
- **Single-stage, single-speed:** a fixed G_s.
- **Single-stage, two-speed:** G_s ∈ {low, high}. The gear change is either automatic, by an aneroid switching at a pressure altitude with hysteresis (est. 150 m), or manual, by a cockpit switch.
- **Two-stage, two-speed:** two stages in series, sharing the speed change. An inter- or aftercooler with effectiveness ε_ic cools the charge: T_out = T_in,ic − ε_ic (T_in,ic − T_coolant). T_coolant is the intercooler coolant temperature, ≈ ambient + 20 K **(est.)**.
- **Variable-speed hydraulic coupling:** a fluid coupling whose slip is controlled by an aneroid. The effective G_s varies continuously, so deck pressure is held just above the boost target up to the point where the coupling is fully engaged, which removes the full-throttle-height sawtooth. The coupling's slip loss is added to the crank load: P_sc / (1 − s_slip), with s_slip the fractional slip **(est.)**.
- **Turbosupercharger** (an exhaust-driven stage ahead of the engine stage): the waste gate is regulated to deliver the PR needed, up to PR_turbo,max(h). That limit is set by the turbine speed and the available exhaust energy, and is modelled as a table fitted to the published critical altitude **(est.)**. Turbine work is not taken from the crank, but the exhaust back pressure p_exh rises with turbo PR (p_exh ≈ p · PR_turbo^k_bp, k_bp ≈ 0.6–0.9 **(est.)**). That feeds into pumping and volumetric efficiency (§2.6–2.7).

### 2.5 Throttle, boost control and full-throttle height
- Deck pressure, after the last stage and cooler: p_deck = p_ram · Π PR_i · (1 − k_loss), with duct and throttle loss k_loss ≈ 0.02–0.05 **(est.)**.
- The pilot's throttle position θ_t ∈ [0, 1] maps to a commanded manifold pressure MAP_cmd(θ_t), either through the automatic boost control (British and German practice) or as a direct throttle-plate opening (some US installations, where a regulator limits only the maximum). The map is a per-type table.
- MAP = min(MAP_cmd, MAP_limit(rating), p_deck). The throttle closes as needed to hold the commanded value.
- **Full-throttle height (critical altitude)** is where p_deck(h) = MAP_cmd: the throttle is wide open. Above it MAP, and hence power, falls with ambient pressure. FTH emerges from the model and is a calibration target per rating and gear (§9).
- Charge temperature: T_ch = T_after-cooler − ΔT_evap. ΔT_evap is the cooling from fuel evaporation, which applies when the carburettor or injection is ahead of the supercharger. It is ≈ 15–25 K at rich mixtures **(est.)**, scaled by fuel/air ratio. With direct cylinder injection it is 0.

### 2.6 Air mass flow and volumetric efficiency
For a 4-stroke engine with displacement V_d (m³) and crank speed n_c (rev/s):

    ρ_ch = MAP / (R T_ch)
    ṁ_air = η_v · ρ_ch · V_d · n_c / 2

The volumetric efficiency depends on the exhaust-to-intake pressure ratio through the residual-gas effect. The ideal-cycle form (Taylor; Heywood §6) is:

    η_v = η_v,ref · (r_c − (p_exh/MAP)^(1/γ)) / (r_c − 1)

- r_c is the compression ratio and η_v,ref ≈ 0.80–0.95 **(est.)** is fitted.
- p_exh ≈ the ambient p (plus turbo back pressure, plus an exhaust-stack loss ≈ 2–5 kPa **(est.)**).
- This form reproduces the *observed rise in brake power with altitude at constant boost* below the full-throttle height: the lower exhaust back pressure means fewer residuals and better scavenging. That rise is one of the characteristic features of published period power curves.

### 2.7 Indicated and brake power

    P_ind  = ṁ_air · e_ind · g(λ_AFR) · k_spark
    P_pump = (MAP − p_exh) · V_d · n_c / 2               (positive when boosted above exhaust pressure)
    P_fric = FMEP(n_c) · V_d · n_c / 2,  FMEP = a₀ + a₁ n_c + a₂ n_c²
    BHP    = P_ind + P_pump − P_fric − P_sc − P_acc

- e_ind is the indicated work per kg of air at best-power mixture, fitted. It equals the indicated thermal efficiency × LHV / AFR. As a cross-check, η_ind ≈ 0.30–0.36 **(est.)** with LHV ≈ 43–44 MJ/kg for aviation gasoline (Heywood, App. D).
- g(λ) is the relative indicated output versus the air-fuel ratio λ_AFR. g = 1 at best power, λ ≈ 12.5 (rich of stoichiometric 14.6–14.7); it falls about 4–6 % at λ = 15 (best economy) and falls steeply beyond the lean and rich misfire limits (λ > 18–20 lean, λ < 8 rich) **(est.**, shape from Heywood's mixture-power curves for SI engines; Taylor).
- k_spark ∈ [0, 1] is the ignition state: magnetos (both = 1, one ≈ 0.95–0.97 **(est.)**, none = 0), plus damage and cut-out events.
- FMEP coefficients come from a Heywood-style friction correlation, fitted. P_acc is accessory power (generator, pumps), ≈ 5–10 kW **(est.)**.
- Shaft torque at the crank is Q_crank = BHP / (2π n_c). At the propeller, Q_eng = Q_crank · (n_c/n_p) · η_red, where n_p/n_c is the reduction-gear ratio (per type, cited) and η_red ≈ 0.98 **(est.)**. This Q_eng is the reaction torque applied to the airframe (`flight-dynamics.md` §3.3).

### 2.8 Ratings, limits and power boosters
Each engine has named ratings: `takeoff`, `climb`, `max_continuous`, `combat`/`emergency`, `wep`. Each has MAP_limit, an RPM limit and a time limit, cited from the pilot's notes or engine manuals for the fuel grade (period boost limits depend on fuel octane/performance number, so the fuel grade is part of the aircraft variant).

- A **time-at-rating** accumulator per rating drives wear. Exceeding the time limit raises a failure hazard rate, drawn from the seeded RNG **(est.**, a gameplay parameter).
- **Overboost** (MAP above the rating limit, for example with a damaged boost control) raises detonation damage.
- **Anti-detonant injection** (water-methanol, e.g. MW 50, US water injection) permits a higher MAP_limit while active and cools the charge by ΔT_ADI **(est.)**. ADI fluid mass is consumed.
- **Nitrous oxide injection** (e.g. GM-1) adds oxygen above the full-throttle height. Model it as an equivalent extra air flow, ṁ_air,eq = ṁ_air + k_N2O ṁ_N2O, with k_N2O fitted to the published power gain at altitude **(est.)**.
- **Single-lever engine management** (e.g. the Fw 190's Kommandogerät): one lever maps through tables to (MAP_cmd, RPM_set, mixture, supercharger gear). The individual controls are not exposed to the pilot.

### 2.9 Fuel flow and mixture

    ṁ_fuel = ṁ_air / λ_AFR           (kg/s)          BSFC = ṁ_fuel / BHP  (emergent)

Mixture control modes:
- **Automatic mixture control** (an aneroid and temperature-compensated carburettor or injection pump): λ_AFR = λ_set(mode, MAP). The modes are rich and lean, and the schedule comes from the type's documents. Period engines ran rich at high power for detonation margin, λ ≈ 10–12 at takeoff and combat ratings **(est.)**.
- **Manual mixture** (fixed-jet float carburettor): the venturi meters fuel roughly in proportion to √(Δp_venturi) ∝ √ρ_air · V, while air mass flow is ∝ ρ_air · V. So λ ∝ √ρ_carb and **the mixture enriches with altitude** unless the pilot leans it: λ = λ_lever · √(ρ_carb/ρ_ref). This is the basic carburettor metering relation (Taylor).

**Validation:** the emergent fuel flow must match the pilot's-notes consumption tables (cruise and maximum power) within ±5 %. That is a calibration gate for e_ind and the mixture schedule (§9).

### 2.10 Temperatures (lumped)
Coolant (liquid-cooled engines) or cylinder head (air-cooled), and oil, each a single lumped node:

    C · dT/dt = k_q · (P_ind − BHP_useful) − h(V_cool, flap) · A · (T − T_amb)

The heat to the coolant is a fraction k_q of the losses, and the cooling conductance h·A depends on the cooling airflow, which is a function of the radiator or cowl-flap position, airspeed and the propeller slipstream on the ground. Coefficients are fitted so that the pilot's-notes limits are approached at the documented conditions: for example, overheating after a few minutes of ground running, and continuous climb at the climb rating staying just within limits. All **(est.)**. Exceeding limits raises the damage hazard.

Radiator-flap position also sets the cooling drag or thrust in the aero model (`flight-dynamics.md` §4.8). Automatic radiator thermostats are modelled as a PI controller on coolant temperature.

### 2.11 Starting, shutdown, failure
- **Starter**: a torque applied to the rotor for a scripted duration. The engine fires when n_c exceeds the idle threshold with fuel and spark present.
- **Engine off**: P_ind = 0, and the motoring torque (friction plus compression, using the FMEP correlation at that speed) resists the windmilling propeller.
- **Seizure** (damage): the rotor locks (Ω → 0 over 0.2 s) and the propeller switches to the stopped-prop model (§5.7).

### 2.12 Negative-g carburettor cut-out
This is a period-defining behaviour for some types and must be modelled by fuel system type:

| Type | Behaviour |
|---|---|
| `float_carb` (e.g. early Merlin with SU float carburettor) | Under negative g the float rises: first a brief **rich flood** (the engine cuts because λ is below the rich limit), then **fuel starvation** while negative g persists. The engine recovers after a short delay once positive g returns. |
| `float_carb_restricted` (the RAE restrictor orifice fitted from 1941, known as "Miss Shilling's orifice") | The flood is capped, so the engine runs rich rather than cutting. Starvation is delayed. |
| `pressure_carb` (pressure/injection carburettors, e.g. Bendix-Stromberg) | Largely unaffected. A short stumble only under sustained negative g. |
| `direct_injection` (e.g. Daimler-Benz and BMW engines with Bosch direct injection) | Unaffected by g. |

**Model.** Let n_c,z be the specific force along the carburettor's vertical axis (≈ body n_z) and m_f the fuel-delivery multiplier, so that λ_eff = λ_AFR / m_f.

    if n_c,z < n_cut (≈ +0.2 g est.) for longer than t_onset (≈ 0.1 s est.):
        phase FLOOD:   m_f → m_flood (≈ 2.5 est.; restricted: ≈ 1.3) for t_flood (≈ 0.3 s est.)
        phase STARVE:  m_f → 0 (restricted: delay t_flood + 0.7 s est.) while n_c,z < n_cut
    when n_c,z ≥ n_cut:
        m_f relaxes to 1 with τ_rec ≈ 0.4 s (est.), engine recovering through the rich/lean limits

m_f follows its targets through a first-order lag with τ = 0.05 s, so the transitions are continuous. The resulting power trace (cut, splutter, recover) comes out of g(λ_eff) with no special-case power code. Timings are estimates to be tuned against period descriptions, and every one is flagged `estimated`.

A separate, slower effect is **oil-system starvation** in sustained inverted flight. After t_oil ≈ 10–20 s **(est.)** of negative g, oil pressure falls and the engine-wear hazard rises.

## 3. Rotor dynamics

The rotor comprises the propeller and the rotating engine parts referred to the propeller shaft:

    I_rotor = I_prop + I_eng,rot · (n_c/n_p)²
    I_rotor dΩ/dt = Q_eng − Q_aero − Q_gov,fric

Integrate with semi-implicit Euler in the sim step. The rotor's stiffness ∂Q_aero/∂Ω / I_rotor is checked against the stiffness budget (`flight-dynamics.md` §7.3). Order of magnitude: Q_aero ∝ Ω² at fixed J, so ∂Q/∂Ω ≈ 2Q/Ω. For Q ≈ 5 kN·m at Ω ≈ 125 rad/s and I_rotor ≈ 15–25 kg·m² **(est.)**, the time constant is ≈ 0.2–0.3 s, far longer than Δt.

**Angular momentum for gyroscopic coupling.** h = I_prop Ω a_p ± I_crank,eff ω_c a_p. The sign is negative when a single spur reduction gear reverses the crank relative to the propeller, positive with epicyclic reduction (same direction). That is per type, from engine data. Prop rotation sense is a data flag (`rotation: clockwise_from_cockpit | counter_clockwise_from_cockpit`) and drives the signs of torque reaction, P-factor, swirl and gyroscopic moments.

**Order of magnitude (illustrative, est.)**: h ≈ 20 kg·m² × 125 rad/s = 2 500 N·m·s. A pitch rate of 0.5 rad/s then gives a gyroscopic yaw moment ω × h ≈ 1 250 N·m. That is clearly felt in snap manoeuvres and tail-lift on takeoff, as expected.

## 4. Constant-speed propeller and governor

**Blade angle** β is measured at 0.75 R from the plane of rotation. It lies between stops [β_fine, β_coarse], with a feather position for multi-engine types later.

**Governor** (flyweight governor plus a hydraulic or electric pitch-change mechanism):

    e = (Ω − Ω_set) / Ω_set
    β̇ = clamp(K_p · e + K_i · ∫e dt, −β̇_max, +β̇_max)       (increase pitch when overspeeding)

- Anti-windup: the integrator is frozen while β sits on a stop or β̇ is saturated.
- β̇_max depends on the mechanism: hydraulic (Hamilton Standard Hydromatic, de Havilland, Rotol) is faster; electric (Curtiss Electric, VDM) is slower **(est.**, typical values 5–15° s⁻¹ hydraulic and 2–6° s⁻¹ electric, tuned to the documented over- and under-speed behaviour on throttle slams and in dives).
- K_p and K_i are tuned for a well-damped RPM response with ≲ 3 % overshoot on a takeoff throttle advance, unless the type is documented to surge.
- **Behaviours that must emerge:** at low airspeed and full throttle, the blades sit near the fine stop with RPM governed. In a steep dive with the throttle closed, the governor drives towards fine; once on the fine stop the propeller **overspeeds**, which was a real period hazard. A dead engine windmills on the fine stop.

Other pitch control types:
- `fixed` (β constant)
- `two_position` (fine/coarse selected by the pilot)
- `manual_electric` (the pilot commands β̇ directly, with an optional automatic mode, e.g. VDM)
- `constant_speed` (above)

The cockpit RPM lever sets Ω_set through a per-type table.

## 5. Propeller aerodynamics

### 5.1 Coefficients
Rotation rate n = Ω/(2π) rev/s, diameter D, axial inflow V_a = (v_air,hub · a_p), the component of air-relative velocity along the thrust axis:

    J = V_a / (n D)
    T = C_T ρ n² D⁴,    P = C_P ρ n³ D⁵,    Q_aero = P / Ω = C_P ρ n² D⁵ / (2π)
    η = J C_T / C_P

Compressibility enters through the helical tip Mach number M_tip = √((Ω R)² + V_a²) / a. Fighter propellers ran at M_tip ≈ 0.8–0.95 in high-speed flight **(est.**, from typical diameters and RPMs), where tip losses are significant.

### 5.2 Options

| Approach | For | Against |
|---|---|---|
| **Runtime blade-element momentum theory (BEMT)** | Geometry-driven, handles any condition | An iterative solve per step per aircraft: convergence and robustness risk at static thrust, windmilling and vortex-ring conditions; determinism needs care; cost ×10–20 iterations |
| **Digitised empirical C_T, C_P(J, β) charts** (e.g. NACA Report 640, Hartman & Biermann) | Real test data | The tested props (10 ft Clark Y/RAF 6, 2–4 blades, nacelle-mounted) do not match a given fighter's blades; limited J and β range; no tip-Mach dimension; negative-thrust region only partly covered (NACA Report 641) |
| **Offline BEMT → tables, validated against the NACA charts** | Geometry-driven *and* robust; runtime is a table lookup (fast, deterministic, smooth); covers windmilling, stopped prop, Mach and inflow angle | Needs blade geometry per propeller (chord and twist distributions), which must be estimated from drawings and photographs for most types |

**Decision: offline BEMT tables.** `sortie-tools prop-bake` runs a robust BEMT over a grid and writes `prop_tables.ron` per propeller. The runtime does multilinear (or monotone cubic in J) interpolation. The baker is validated by reproducing the C_T, C_P and η trends of NACA Report 640's propellers from their published geometry, within the scatter typical of BEMT (±5 % on η_max **(est.)**), *before* it is trusted for fighter propellers. A single per-aircraft **efficiency scale** (±4 %, `flight-dynamics.md` §9) absorbs residual error.

### 5.3 BEMT formulation (offline)
For annulus radius r with chord c(r), blade angle θ(r) = β + Δθ_twist(r) − Δθ_twist(0.75R), B blades, axial induction a and tangential induction a':

    V_ax = V_a (1 + a),  V_tan = Ω r (1 − a'),  W = √(V_ax² + V_tan²),  φ = atan2(V_ax, V_tan)
    α = θ − φ
    c_l, c_d = section(α, Re, M_local = W/a)                (with Prandtl–Glauert and Korn drag rise, as flight-dynamics §4.10)
    dT = ½ ρ W² B c (c_l cos φ − c_d sin φ) dr
    dQ = ½ ρ W² B c (c_l sin φ + c_d cos φ) r dr
    momentum:  dT = 4π r ρ V_a² (1 + a) a F dr ,   dQ = 4π r³ ρ V_a Ω (1 + a) a' F dr
    F = F_tip · F_hub,  F_tip = (2/π) arccos(exp(−B (R − r) / (2 r sin φ)))

- **Solve:** use Ning's single-residual formulation in φ, with bracketing and guaranteed convergence (Ning 2014, adapted to the propeller sign convention). That avoids the fixed-point iteration failures of the classical a/a' loop.
- **High-induction / windmill-brake states:** the Glauert/Buhl empirical correction.
- **V_a = 0** (static): the momentum equations are written in terms of the induced velocity rather than a, so they stay finite.
- **Discretisation:** 30 cosine-spaced stations from the hub (r_h ≈ 0.15–0.20 R, where the spinner covers the root) to the tip.
- **Section data:** Clark Y, RAF 6 and NACA 16-series as appropriate, extended to ±180° with the same Viterna post-stall method as the wings.

### 5.4 Table grid and runtime lookup
- J ∈ [0, 4.0] step 0.05, plus a coarse extension to J = 8.
- β ∈ [β_fine − 5°, β_coarse + 5°] step 1°.
- M_tip ∈ {0.4, 0.6, 0.7, 0.8, 0.85, 0.9, 0.95, 1.0}.
- That is about 100 × 50 × 8 = 40 k cells × 4 coefficients (C_T, C_P, C_Nα, C_Mα; §5.5): ≈ 640 KB of f32 per propeller, well inside budget. Coarser β or J grids are acceptable if the interpolation-error test passes. **Interpolation-error test:** at random off-grid points, the interpolated value must agree with a direct BEMT evaluation within 1 %.
- **Large-J / slow-rotor parameterisation.** As n → 0, the n-normalised coefficients blow up. For J > J_sw = 5, the table also stores the V-normalised forms C_T* = T/(ρ V_a² D²) and C_P* = P/(ρ V_a³ D²), which are smooth through n = 0. The runtime blends the two over J ∈ [4.5, 5.5]. A **stopped propeller** (n = 0) uses C_T*(β) directly: it is pure blade drag, computed by the baker as the integrated drag of blades at α = 90° − θ(r).

### 5.5 Propeller at an inflow angle: P-factor and normal force
When the thrust axis is inclined by α_p (pitch plane) or β_p (yaw plane) to the relative wind, the in-plane velocity component V_⊥ = V sin(α_p) adds to and subtracts from the blade tangential velocity around the disc (Ω r ± V_⊥ sin ψ). The descending blade sees a higher dynamic pressure and angle of attack, which leads to:
1. **Thrust-centre offset** towards the descending-blade side, a moment about the hub perpendicular to the inflow plane. This is the **P-factor**: nose-up α_p gives a yawing moment, and sideslip β_p gives a pitching moment. The direction follows from the rotation sense.
2. An **in-plane normal force** N in the direction of the crossflow. This is the propeller's "fin effect", destabilising in pitch and yaw for a tractor propeller ahead of the CG.

The baker computes both by running BEMT at 24 azimuth stations with the crossflow included. It uses the frozen induced velocity from the axisymmetric solve, which is the standard quasi-steady approximation consistent with Ribner's linear propeller-in-yaw theory. It tabulates the small-angle derivatives:

    C_Nα = ∂(N / (ρ n² D⁴)) / ∂α_p ,     C_Mα = ∂(M_hub / (ρ n² D⁵)) / ∂α_p     as f(J, β, M_tip)

At runtime, with the inflow angles of the hub, α_p = atan2(v_z,p, v_x,p) and β_p = atan2(v_y,p, v_x,p) in the propeller frame:

    N_vec  = ρ n² D⁴ · C_Nα · s(α_p, β_p)              (in-plane, along the crossflow direction)
    M_hub  = ρ n² D⁵ · C_Mα · s(α_p, β_p) rotated 90° about the axis by the rotation sense
    s(x) = x for |x| ≤ 0.35 rad; beyond that ½ sin 2x scaled to be continuous (est.)

Ribner's NACA Reports 819 and 820 (formulas and charts of the side-force derivative for propellers in yaw) are the **cross-check**: the baker's C_Nα for a propeller with Ribner's planform must match his charts within reading accuracy. That is a test in `sortie-tools`.

### 5.6 Slipstream
From actuator-disc momentum theory, with T the thrust, A = π R² and V_a the axial inflow:

    v₀ = −V_a/2 + √(V_a²/4 + T/(2 ρ A))         (induced velocity at the disc; T ≥ −ρ A V_a²/2 clamp)
    v(x) = v₀ (1 + x / √(x² + R²))               (on-axis development downstream, x ≥ 0: vortex-cylinder result)
    r(x) = R √((V_a + v₀) / (V_a + v(x)))        (contraction by continuity)
    far wake: v_∞ = 2 v₀

**Swirl**, from conservation of angular momentum with rigid-body swirl in the disc annulus (mass-weighted r̄² = R²/2):

    ω_s,disc = 2 Q_aero / (ρ A (V_a + v₀) R²)
    ω_s(x)   = k_mix · ω_s,disc · (R / r(x))²     (angular momentum conserved through the contraction)

k_mix ≈ 0.6–0.9 **(est.)** represents viscous mixing and the straightening effect of the fuselage and wing root. It is tuned against the documented rudder trim required at climb power: the swirl acting on the fin is the dominant contributor to directional trim change with power in single-engine propeller aircraft.

The `Slipstream` struct passed to the aero model (`flight-dynamics.md` §4.11) carries v₀, v_∞, R, ω_s,disc, k_mix, the origin and the axis. Each strip evaluates v(x), r(x) and ω_s(x) at its own position. On the ground at full power with V_a ≈ 0, v₀ = √(T/(2ρA)), so **the elevator and rudder have authority during the run-up**. With T < 0 (windmilling), v₀ < 0 and the slipstream is a velocity *deficit*, which correctly weakens the tail during a dead-engine glide.

### 5.7 Windmilling and the stopped propeller
- **Windmilling:** with the engine off, Q_eng = −Q_motoring(Ω), so the rotor settles where Q_aero(J, β) = −Q_motoring. That is negative C_P with a drag-producing negative C_T, at the fine stop if constant-speed. The tables cover it through the negative region of the BEMT solve, cross-checked against the shape of NACA Report 641's negative-thrust data.
- **Stopped propeller** (seized engine): Ω = 0, drag from the stopped-blade table (§5.4). No slipstream, no swirl.

## 6. Coupling summary (what the airframe receives)

Per step, the propeller module produces `PropOutput` (`flight-dynamics.md` §4.11):
- thrust T along a_p at the hub;
- the in-plane normal force N and the P-factor hub moment M_hub;
- Q_eng for the **reaction torque** −Q_eng a_p on the airframe;
- the rotor angular momentum h for the **gyroscopic term** −ω × h;
- the slipstream descriptor.

The aerodynamic torque Q_aero acts only on the rotor. The airframe feels it through Q_eng and the rotor's acceleration, by the derivation in `flight-dynamics.md` §3.3.

Sign summary for a propeller rotating **clockwise as seen from the cockpit** (the illustrative case, derived by the engine model for either sense):
- Torque reaction rolls the airframe **left**.
- On takeoff, with the tail low, a high-α_p disc gives P-factor yaw **left**.
- Swirl strikes the left side of a fin above the thrust line, giving yaw **left**.
- Raising the tail (pitching nose-down with the rotor spinning clockwise) gives gyroscopic precession, yaw **left**.

All four add up to the well-known left swing on takeoff for this rotation sense. That is a qualitative acceptance check in the takeoff sortie (`flight-dynamics.md` §10.6, §10.9).

## 7. Unsupercharged quick model (sanity check only)

For unsupercharged engines and sanity checks, the Gagg–Farrar relation gives power versus density ratio σ = ρ/ρ₀ at fixed RPM and wide-open throttle:

    P / P_SL = 1.132 σ − 0.132

It is used only as a unit-test reference for the physical model run with the supercharger disabled. The physical model must land within ±3 % of it for σ ∈ [0.5, 1].

## 8. Numerical and determinism notes

- The governor integrator, rotor speed and blade angle are integrated in the main sim step in the documented order (`flight-dynamics.md` §7.1).
- Clamp at every table edge (no extrapolation). Log once per edge per aircraft.
- Division by n is avoided with the dual parameterisation (§5.4).
- The supercharger gear-change aneroid has hysteresis, so it cannot chatter at the switch altitude.
- All transcendental functions go through the `libm` facade (`flight-dynamics.md` §11).
- Fuel and ADI masses are integrated in f64 and clamped at zero. Tank-selection logic and negative-g fuel effects are discrete state.

## 9. Calibration workflow (per engine and propeller)

1. **Engine first, alone** (in a test harness with an ideal dynamometer load: Ω held constant, P measured):
   - Fit η_v,ref, e_ind, the FMEP coefficients, η_c (per stage), μ_s, η_r and the cooler effectiveness to the published BHP versus altitude curves for ≥ 2 ratings, both supercharger gears, static and with ram.
   - **Gates:** BHP within ±3 % at every published point; full-throttle height within ±150 m; the gear-change altitude reproduced.
   - The tabular oracle (§2.1) holds the digitised curves with their source.
2. **Fuel flow:** compare BSFC and fuel flow against the pilot's-notes consumption tables (±5 %). Adjust the mixture schedule, not e_ind, if power is already matched.
3. **Propeller:**
   - Bake the tables from the estimated blade geometry, and check that η_max lies in the plausible 0.80–0.88 band **(est.)** for a period constant-speed fighter propeller.
   - If a static-thrust figure or the RPM at a known flight condition is published, use it as a check. The governed RPM at fine pitch on the takeoff roll must match the documented takeoff RPM.
4. **Airframe fit** (`flight-dynamics.md` §9) uses the efficiency scale as its only propeller knob.
5. **Qualitative:** torque swing on takeoff, rudder trim change with power, the negative-g cut on a pushover for types with float carburettors, and propeller overspeed in a throttle-closed dive at the fine stop.

## 10. Data shape (sketch; exact RON schema in M3)

```text
Engine(
  id: "merlin_66", displacement_m3, compression_ratio, reduction_ratio_prop_per_crank,
  supercharger: TwoStageTwoSpeed( impeller_diameters_m: [..], gear_ratios: (low, high),
                                  eta_c: [..], mu_s, cooler_effectiveness, switch_pressure_alt_m, hysteresis_m ),
  fuel_system: FloatCarbRestricted | PressureCarb | DirectInjection | FloatCarb,
  ratings: [ ( name: "combat", map_limit_pa, rpm_limit, time_limit_s, fuel_grade ) ],
  fitted: ( eta_v_ref, e_ind_j_per_kg, fmep: (a0, a1, a2), ram_recovery ),
  source: [...], estimated: [...],
)
Propeller( id, diameter_m, blades, rotation, pitch_control: ConstantSpeed( fine_deg, coarse_deg, rate_deg_s, kp, ki ),
           inertia_kg_m2, tables: "prop_tables.ron", efficiency_scale, source, estimated )
```

## 11. Decisions for Sortie

1. **Physically chained engine model:** ram → supercharger stages (tip-speed work, η_c) → cooler → boost control → mass flow (η_v with residual-gas back-pressure term) → indicated power (mixture function) − friction − supercharger drive ± pumping. FTH, the boost-limited power rise with altitude, ram and gear-change behaviour all emerge. Digitised published curves are the test oracle.
2. **Configuration variants:** single, two-speed, two-stage, variable-speed fluid coupling, turbo, ADI and N₂O, and single-lever management, all as data.
3. **Fuel flow** follows from air mass flow over AFR. Automatic or manual mixture is modelled, and manual mixture enriches with altitude. It is validated against consumption tables.
4. **The negative-g cut** is a fuel-delivery-multiplier state machine per fuel-system type (float, restricted float, pressure carburettor, direct injection). Engine behaviour emerges from the mixture function. The timings are estimates.
5. **Rotor** = propeller plus engine rotating parts, with its own speed state. The airframe receives the engine torque reaction and the gyroscopic term (no double counting).
6. **Governor:** PI with pitch-rate saturation and stops. Overspeed in dives and windmilling emerge.
7. **Propeller aerodynamics: offline BEMT** (Prandtl tip/hub loss, Ning's guaranteed-convergence solve, Glauert/Buhl correction, compressible sections) **baked into C_T/C_P(J, β, M_tip) tables**, plus inflow-angle derivatives for P-factor and normal force. The runtime only does lookups. The baker is validated against NACA TR 640/641 trends and Ribner's TR 819/820 side-force charts.
8. **Slipstream** from actuator-disc theory, with axial development, contraction and swirl (angular momentum), giving a per-strip query. Run-up tail authority and power-on yaw emerge.
9. **Calibration order:** engine (±3 % BHP, ±150 m FTH) → fuel flow (±5 %) → propeller sanity → airframe fit with one propeller-efficiency knob.

**Suggested PLAN.md touch:** §7.1 lists "manifold pressure/RPM governor (constant-speed prop)". Add "propeller coefficients from offline BEMT tables (`sortie-tools prop-bake`)" so the tool appears in the M3 scope.

## 12. Sources

1. Heywood, J. B., *Internal Combustion Engine Fundamentals*, 2nd ed., McGraw-Hill, 2018: volumetric efficiency and residual gas (ch. 6), friction correlations (ch. 13), mixture–power relations (ch. 9–10), fuel properties (App. D).
2. Taylor, C. F., *The Internal-Combustion Engine in Theory and Practice*, Vols. 1–2, rev. ed., MIT Press, 1985: supercharging, carburettor metering, aircraft-engine practice, the effect of exhaust pressure on volumetric efficiency.
3. Saravanamuttoo, H. I. H., Rogers, G. F. C., Cohen, H., Straznicky, P. V., *Gas Turbine Theory*, 6th ed., Pearson, 2009, ch. 4 (centrifugal compressor: slip factor, power-input factor, pressure ratio).
4. Hartman, E. P., Biermann, D., "The Aerodynamic Characteristics of Full-Scale Propellers Having 2, 3, and 4 Blades of Clark Y and R.A.F. 6 Airfoil Sections", NACA Report 640, 1938: https://ntrs.nasa.gov/citations/19930091715
5. Hartman, E. P., Biermann, D., "The Negative Thrust and Torque of Several Full-Scale Propellers and Their Application to Various Flight Problems", NACA Report 641, 1938: https://ntrs.nasa.gov/citations/19930091716
6. Ribner, H. S., "Formulas for Propellers in Yaw and Charts of the Side-Force Derivative", NACA Report 819, 1943 (publ. 1945): https://digital.library.unt.edu/ark:/67531/metadc60101/
7. Ribner, H. S., "Propellers in Yaw", NACA Report 820, 1943 (publ. 1945).
8. Ning, S. A., "A Simple Solution Method for the Blade Element Momentum Equations with Guaranteed Convergence", *Wind Energy* 17(9), 2014, pp. 1327–1345.
9. Glauert, H., "Airplane Propellers", in Durand, W. F. (ed.), *Aerodynamic Theory*, Vol. IV, Division L, Springer, 1935 (BEMT, tip loss, high-induction correction).
10. Buhl, M. L., "A New Empirical Relationship between Thrust Coefficient and Induction Factor for the Turbulent Windmill State", NREL/TP-500-36834, 2005.
11. McCormick, B. W., *Aerodynamics, Aeronautics, and Flight Mechanics*, 2nd ed., Wiley, 1995, ch. 6 (propeller theory, momentum and blade-element methods, slipstream).
12. Weick, F. E., *Aircraft Propeller Design*, McGraw-Hill, 1930 (period propeller practice and test-data presentation).
13. Gudmundsson, S., *General Aviation Aircraft Design: Applied Methods and Procedures*, Butterworth-Heinemann, 2014, ch. 7 (piston-engine power lapse incl. the Gagg–Farrar relation; propeller performance).
14. Gagg, R. F., Farrar, E. V., "Altitude Performance of Aircraft Engines Equipped with Gear-Driven Superchargers", *SAE Transactions* 29, 1934 (origin of the power-lapse relation in §7, via Gudmundsson).
15. "Beatrice Shilling" (RAE restrictor orifice for the Merlin's negative-g cut), Wikipedia, accessed 2026-11: https://en.wikipedia.org/wiki/Beatrice_Shilling (secondary; prefer RAE/Rolls-Royce primary documents when available).
16. Pilot's Notes / Pilot's Flight Operating Instructions for each modelled type (e.g. AN 01-60JE-1 for the P-51D; Air Publication Pilot's Notes for RAF types; manufacturer *Bedienungsvorschrift* for German types): ratings, limits, RPM/boost schedules, consumption tables. Cite the exact document per aircraft.
