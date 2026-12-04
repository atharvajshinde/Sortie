# Ballistics and weapons effects: design notes

**Scope.** This note covers:
- **Guns:** projectile exterior ballistics (point mass with Mach-dependent drag, gravity, wind); initial conditions from the moving aircraft; harmonisation and convergence; rate of fire, synchronisation, belts and tracers; dispersion; recoil; the integration step, with swept-segment collision against per-part hit volumes; a game-level terminal-effects model (kinetic, armour penetration, HE blast, incendiary).
- **Bombs and rockets**, briefly.

**Used by:** M6 (gunnery in the playable slice), M7 (ballistics, bombs and rockets, hit volumes, damage), M9 (gun-camera films replay the same deterministic projectiles), M10 (server-authoritative, lag-compensated hits; `network.md` §9).

**Sources.** These notes are original, written from the public references in §13. Published weapon figures carry citations in the table in §2. **(est.)** marks estimates. Secondary web sources are used only where a primary manual was not at hand, and are flagged so they can be replaced.

SI units throughout. Angular dispersion is quoted in milliradians at the UI and data boundary only.

---

## 1. Requirements

1. **Physical:** bullet drop, deceleration (lead changes with range) and the effect of the shooter's own velocity and angle of attack must be right, because real deflection shooting depends on them.
2. **Deterministic:** identical on server, client and replay. Dispersion uses seeded per-gun RNG streams.
3. **Robust hits:** closing speeds reach 1 000–1 800 m/s (projectile plus head-on target). At 120 Hz that is 8–15 m per tick, larger than most parts, so collision must use swept tests.
4. **Cheap:** thousands of projectiles in flight on a Raspberry Pi-class server.

## 2. Weapon and round data (published figures)

Values are as published in the cited sources. Where sources disagree, the range is given. The data file stores each value with its `source`; values not yet confirmed against a primary manual carry `verify = true`.

| Gun | Cartridge | Round | Projectile mass | Muzzle velocity | Rate of fire | Notes and sources |
|---|---|---|---|---|---|---|
| Browning AN/M2 (.50) | 12.7×99 mm | M2 AP | — (verify, TM 9-1990) | 2 840 ft/s = 866 m/s from the 36 in aircraft barrel | 750–850 rpm | MV from TM 9-225 as quoted in [3]; ROF [1]. Instrumental velocity at 78 ft: 2 810 ± 30 ft/s (TM 9-225, per [4]) |
| | | M8 API | 622.5 gr = 40.34 g | verify (TM 9-1990) | | mass [1] |
| | | M33 ball (post-war reference) | 706.7 gr = 45.79 g | 2 910 ft/s = 887 m/s (45 in barrel, M2HB) | | [1]; not an aircraft-barrel figure |
| MG 17 | 7.92×57 mm | various (S.m.K., B, L'spur) | 11.5 g | 885 m/s (B) to 905 m/s (SmK L'spur) | 1 200 rpm (unsynchronised) | [5] |
| Hispano Mk II / HS.404 | 20×110 mm | HE, HEI | 130 g (HE filler 6–11 g) | 840–880 m/s | 600–700 rpm | [6] |
| | | AP-T | 168 g | | | [6] |
| Hispano Mk V | 20×110 mm | as above | as above | 840 m/s | 700–750 rpm | [6] |
| MG 151/20 | 20×82 mm | M-Geschoss (mine shell) | 92 g with ≈ 18 g HE (commonly cited; verify against [9]) | 805 m/s | 600–750 rpm | MV, ROF [7] |
| | | HE-T, AP | verify [9] | 705 m/s | | [7] |
| MK 108 | 30×90 mm RB | HE M-Geschoss | 330 g, 85 g HE | 500 m/s (other sources 500–540) | 650 rpm (600–850 by variant) | [8] |

**Rockets** (for §11):

| Rocket | Mass | Motor | Speed | Source |
|---|---|---|---|---|
| RP-3, 60 lb HE head | ≈ 44.5 kg complete round; motor ≈ 17.2–17.9 kg | 800 kgf (7.8 kN) for 1.6 s at 15 °C | 230 m/s (60 lb head), 380 m/s (25 lb AP head), plus launch speed | [10] |
| HVAR (5 in) | 61 kg; 20.6 kg warhead with 3.4 kg filler | — (verify burn time and thrust) | 419 m/s plus launch speed | [11] |

The definitive secondary reference for the remaining figures (projectile masses per round type, HE contents, synchronised rates, belt compositions) is Williams & Gustin, *Flying Guns: World War II* [9]. Data entry for M7 should be done against that book and the period manuals (TM 9-225, TM 9-1990, Air Ministry and Luftwaffe handbooks), replacing every `verify = true`.

## 3. Exterior ballistics

### 3.1 Equations
For a projectile of mass m, reference diameter d and reference area A = πd²/4, with world-frame position x and velocity v:

    v_r = v − w(x, t)                          (air-relative velocity; w = wind, atmosphere.md §7)
    M   = |v_r| / a(z)
    dv/dt = −(ρ(z) A C_D(M) / (2 m)) |v_r| v_r + g(z)
    dx/dt = v

Neglected effects, with orders of magnitude at our ranges (≤ 1.5 km, time of flight ≤ 2.5 s):
- **Spin drift and yaw of repose:** the drift of spin-stabilised rifle-calibre bullets is of order decimetres at 1 km **(est.)**, far below gun dispersion (several metres at 1 km, §6).
- **Magnus and Coriolis:** smaller still.
- **The initial yaw** from firing across the airflow at high aircraft α settles within a few calibres of travel and is not modelled.
- **Density and Mach variation along the path:** these are *not* neglected. ρ and a are evaluated at the projectile's altitude each step, using a cached 1 m-resolution ISA table so the cost is one lookup.

### 3.2 Drag model: G-functions versus per-round C_D(M)
- **Standard drag functions** (G1 for the flat-based Ingalls/Gâvre reference projectile, G7 for the long boat-tail reference) give C_D,G(M) for a reference shape. A real projectile is then described by a form factor i = C_D/C_D,G, or by a ballistic coefficient BC = m/(i d²) in lb/in². This works well when the projectile resembles the reference shape *and* i is nearly constant across the Mach range flown. Neither holds well for blunt, fuzed 20–30 mm HE shells.
- **A per-round C_D(M) table**, measured or estimated, is more accurate across the transonic region where aircraft rounds spend much of their flight: a 20 mm round at 850 m/s plus aircraft speed decelerates through M 2.5 → 1.2 over a typical engagement.

**Decision: every round has its own C_D(M) table** (M ∈ [0, 4], 0.05 steps, monotone cubic). Construct it, in order of preference:
1. Measured C_D(M) for that projectile or a near-identical one from published range data. McCoy [12] tabulates measured drag curves for several standard projectiles, including US small-arms and cannon rounds; use them where they match.
2. A G-function scaled by i, when a period ballistic coefficient or firing table exists. Fit i (a scalar, or a 2-segment super/subsonic pair) so that the model reproduces the firing table's remaining velocity or time of flight at two ranges.
3. An analogous projectile's curve, scaled by i fitted to a single published datum (remaining velocity, time of flight or maximum range), marked **(est.)**.

The standard G1/G7 tables themselves come from a primary reprint (the BRL reports or McCoy's appendices) and are stored in `data/ballistics/` with their citation. They must not be typed in from memory.

**Validation tests:** for each round with a published firing-table point, the model's remaining velocity and drop at that range must be within 2 %, or within 5 % if the curve is estimated. For every round, with no wind at sea level ISA: monotone deceleration, the drag-coefficient peak in M ∈ [1.0, 1.3], and a correct vacuum limit (ρ → 0 gives a parabola).

### 3.3 Initial conditions
At emission time t_e (§5.3), for a gun with muzzle point r_m (body, from the `gun_muzzle_*` node) and unit bore vector u_b (body, after harmonisation, §4):

    x₀ = p_cg(t_e) + R(t_e) (r_m − r_cg)
    v₀ = v_cg(t_e) + R(t_e) (ω × (r_m − r_cg)) + R(t_e) (V_MV · ũ_b)

- V_MV = MV · (1 + ε_MV), with ε_MV ~ N(0, σ_MV²). σ_MV ≈ 0.5–1 % **(est.)** covers lot-to-lot and barrel-heating variation.
- ũ_b is u_b perturbed by angular dispersion (§6).

The projectile therefore inherits the full aircraft velocity, including the ω × r term (which matters for wing guns 2–3 m out during a roll). Because the bore is fixed to the airframe, at high α the bore is not aligned with the flight path: the stream visibly falls below the flight path in hard turns, exactly the effect pilots learned to allow for.

## 4. Harmonisation and convergence

Each gun has a **harmonisation point**: a point on (or offset from) the gunsight line at range R_h. R_h is set in the loadout, for example 250 yd = 228.6 m; period practice varied between air forces and over the war. The bore vector u_b is solved at load time so that the trajectory passes through that point under a chosen **reference condition**:

- `ground` (period practice): aircraft static, in flying attitude (tail raised on trestles), so v_cg = 0. Gravity drop over R_h is included only if the harmonisation specification includes elevation allowance. Otherwise this is pure geometry: the bore points straight at the harmonisation point.
- `flight` (the "what the pilot actually gets" option): unaccelerated level flight at a reference IAS, for example 300 mph IAS (est. default), at 3 000 m. α is taken from the trim solver (`flight-dynamics.md` §10.1).

**Solve:** two unknown angles (azimuth and elevation of u_b relative to the boresight), using Newton's method on the miss vector at the sight-line range. The trajectory is integrated with the same projectile integrator and a tolerance of 1 mm. This converges in 3–5 iterations.

**Patterns:**
- `point`: all guns meet at one point.
- `spread`: each gun has its own offset point, for example the early-war RAF pattern harmonisation that spread the cone deliberately.
- `parallel`: offsets equal to the gun's lateral position.

Fuselage guns firing near the sight line need only elevation.

The gunsight has its own depression angle relative to the boresight (fixed reflector sights). The **gyro computing sight** (M5) needs time-of-flight tables, as does AI gunnery: precompute TOF(range, altitude, shooter TAS) per round with the same integrator at load time.

## 5. Firing: rate, synchronisation, belts, tracers, recoil

### 5.1 Rate of fire and synchronisation
Each gun has a cyclic rate r_c (rounds/s = rpm/60). A gun mounted to fire through the propeller disc is **synchronised**: it can fire only in gaps between blades, so its effective rate falls and depends on engine RPM. We model this as r_eff = r_c · f_sync(RPM), with f_sync a per-installation table **(est.)**, cited where period figures exist [9]. Unsynchronised wing guns fire at r_c.

### 5.2 Gun state
Per gun:
- **Rounds remaining and belt index.**
- **Trigger group** (primary, secondary, or both).
- **Feed delay:** the first round after trigger-down is delayed by t_start ≈ 30–80 ms **(est.)**, representing bolt or pneumatic charging.
- **Barrel heat** H, a simple first-order thermal model, driving the stoppage hazard and a dispersion growth. Cook-off is not modelled.
- **Stoppage state:** stoppages are drawn from the gun's RNG with a hazard per round that depends on heat, g-load (feed problems under high g were real for some installations) and damage **(est.)**.

The mass of spent rounds leaves the aircraft. Mass-property updates (`flight-dynamics.md` §3.1) shift the CG as ammunition is consumed. Each ammo box is a load point.

### 5.3 Emission timing (no tick-boundary bunching)
A phase accumulator per gun, φ ∈ [0, 1), advances by r_eff Δt each tick while firing. Each time φ crosses 1 within the tick, a round is emitted at the sub-tick instant

    t_e = t_{k+1} − (φ_after − n) / r_eff        (n = the integer crossed)

The aircraft state at t_e is linearly interpolated between tick k and k+1 (position and velocity; orientation by nlerp, which is adequate within one tick). The projectile is then advanced from t_e to t_{k+1} with one partial integrator step. That keeps the spacing between rounds equal in the world (MV / r_eff ≈ 44 m for an MG 17), instead of quantising emission to 8.3 ms ticks, which produces visible striping of tracer streams at high closure.

### 5.4 Belts and tracers
- A belt is an ordered pattern of round types, for example `[AP, API, I, APIT]` or `[HE-I, AP-T]`, repeating. Each gun starts at a configurable offset. Belt patterns are per loadout and cite the period belting where known [9].
- **Tracer rounds** carry a burn time t_trace (or burn-out range) per round type **(est.** unless cited). The renderer draws tracers only while they burn. Non-tracer rounds are invisible, but they are fully simulated.

### 5.5 Recoil
Each round applies a recoil impulse along −u_b at the gun position:

    J = k_r · m_p · MV,    k_r ≈ 1.3–1.6 (est.)

k_r accounts for the momentum of the propellant gases, and is reduced by muzzle brakes. In continuous fire this is a force F ≈ k_r m_p MV r_eff. For four Hispanos: 1.5 × 0.13 kg × 840 m/s × 4 × 10.8 rounds/s ≈ 7 kN. That is a substantial deceleration and pitch disturbance in a 4 t fighter, which pilots reported. It is applied as a force averaged over the tick in which the rounds were emitted, via the rigid body.

## 6. Dispersion

Each round's bore vector is perturbed by two independent angular deviations (elevation and azimuth), each ~ N(0, σ_θ²), with σ_θ = σ_gun · (1 + k_heat H) · (1 + k_g |n_z − 1|). The g-dependent term represents mounting flex under load **(est.)**.

- σ_gun is per installation, typically 1–3 mrad (1σ) **(est.)**: wing guns in flexible wing structures sit at the high end, and fuselage and cowling guns at the low end. Period gun-pattern data, the published "cone" diameters from firing-butt tests, should replace these estimates where found.
- RNG: one stream per gun, seeded as `hash(session_seed, entity_net_id, gun_index, "disp")`. It is advanced by exactly 3 draws per emitted round (2 angles + MV), so server and client produce identical dispersion for identical fire timing.

## 7. Projectile integration and collision

### 7.1 Integrator choice
Measured in M0 for a 0.0459 kg, 12.95 mm round at 1 030 m/s initial speed (880 m/s MV + 150 m/s aircraft), with an illustrative C_D(M), over 1.5 s (≈ 1.19 km), against an RK4 reference at Δt = 10⁻⁴ s:

| Method at Δt = 1/120 s | Position error at 1.5 s |
|---|---|
| Explicit Euler | 1.17 m |
| Semi-implicit Euler | 2.37 m |
| **Heun (RK2)** | **0.002 m** |
| RK4 | 2 × 10⁻⁹ m |

Initial deceleration is ≈ 406 m s⁻² (Δv ≈ 3.4 m/s per tick), smooth, with no stateful sub-models. The trade-off is therefore different from the rigid body's (`flight-dynamics.md` §7.2): **use Heun's method at the sim tick**. It needs two drag evaluations per projectile per tick and has millimetre accuracy. RK4 buys nothing visible at twice the cost.

### 7.2 Lifetime
A projectile is removed when any of the following happens:
- it hits terrain or water (swept segment against the heightfield, using the terrain crate's ray-march query with the segment as a ray);
- its time of flight exceeds t_max = 4 s;
- its speed falls below 150 m/s, which has no gameplay value;
- it leaves the map bounds.

HE rounds with a self-destruct tracer function (period feature for some cannon ammunition) detonate at their self-destruct time **(est.** unless cited).

### 7.3 Swept collision in the target frame
Each tick gives a segment x_k → x_{k+1} for each projectile. Targets move too, so the test is done in each candidate target's body frame using its poses at both ticks, (p_k, R_k) and (p_{k+1}, R_{k+1}):

    a = R_kᵀ (x_k − p_k),       b = R_{k+1}ᵀ (x_{k+1} − p_{k+1})        (segment a→b in target body frame)

That is exact for the target's translation and linearises its rotation over the tick. For |ω| Δt = 0.025 rad (3 rad/s roll), the worst-case error at a 6 m wingtip is ≈ 0.15 m. If |ω| Δt > 0.02, the tick is split into 2–4 sub-segments, interpolating the pose.

**Broadphase:**
- Each target has a bounding sphere around its hit volumes.
- Projectile segments are binned into a uniform grid of 128 m cells keyed by the segment's AABB. Each target queries the cells overlapping its swept sphere, the bounding sphere expanded by its displacement over the tick.
- **Iteration order is deterministic**: targets by entity id, and projectiles by projectile id within a cell.
- Projectiles never test against their own shooter during the first 0.05 s (muzzle exit).

**Narrowphase** against the target's **hit volumes**: spheres, capsules and oriented boxes in the body frame, each tied to a part. These are simplified volumes authored per aircraft (`hitvol_*` data), *not* the render mesh (PLAN §7.2).
- Analytic segment–sphere, segment–capsule and segment–OBB (slab) intersections return the entry parameter t ∈ [0, 1], the entry point, the outward normal and the exit parameter.
- All intersections along the segment are collected and sorted by t. Ties break by volume id. They are processed in order by the terminal model (§8). A round can pass through skin into internal parts, and an AP round can perforate armour and continue.

**Propeller disc:** while the rotor turns, the disc is a thin cylinder volume whose hit is accepted with probability equal to the blade solidity, σ = B c̄ / (π R) ≈ 0.08–0.15 **(est.** per propeller). That draw comes from the target's RNG, deterministically. A stopped propeller uses blade volumes.

### 7.4 Cost estimate (for the Pi-class server budget)
Worst realistic case: 32 aircraft with 8 guns each at 15 rounds/s, a 2 s mean lifetime and 25 % of guns firing at once gives ≈ 2 000 live projectiles. Heun at 120 Hz then costs 2 000 × 2 × 120 ≈ 0.5 M drag evaluations per second, each a few dozen flops plus one table lookup, so tens of milliseconds of CPU per second. The broadphase grid keeps narrowphase tests to the few projectiles near each target. Projectile state is stored as a struct of arrays (positions, velocities, round ids, birth tick) for cache-friendly iteration. **The M7 gate measures this** on the Pi target and records it in `docs/perf-log.md`.

## 8. Terminal effects (game-level abstraction)

The goal is believable relative effectiveness between weapons, not engineering-grade wound ballistics. Every coefficient here is **(est.)** and is tuned in M7 against balance targets. Those targets are sourced where period assessments exist (e.g. analyses of hits needed per kill compiled in [9]), and otherwise they are design decisions recorded in `docs/decisions.md`.

### 8.1 Impact conditions
- Impact velocity: v_i = v_proj − (v_target,cg + ω_t × r), using the target's point velocity.
- Kinetic energy: E = ½ m v_i².
- Obliquity: θ = angle between −v̂_i and the volume's normal at the entry point.

### 8.2 Kinetic damage (ball, AP, and the kinetic part of HE)
Structure and part damage: D_k = k_part · E · g(θ), with g(θ) = cos θ for thin skin **(est.)**. Each part has hit points and a damage-to-effect mapping (§8.6).

**Ricochet:** if θ > θ_ric(round), the round ricochets and does no further damage. θ_ric ≈ 70°–75° on armour and 80° on skin **(est.)**.

### 8.3 Armour penetration (ratio form of the de Marre relation)
Armour plates (pilot back armour, head armour, engine and oil-cooler armour, armoured glass) are OBB volumes with a thickness b and a material class: homogeneous steel, face-hardened steel, or glass. The classical de Marre relation links ballistic-limit velocity to plate thickness, calibre and projectile mass. We use it in **ratio form**, calibrated per round and material against one published penetration datum (b_ref at V_ref, normal impact):

    b_pen(V, θ) = b_ref · ( (V cos θ / V_ref) · (m / m_ref)^0.5 · (d_ref / d)^0.75 )^(1/0.7)

- For the same projectile, m = m_ref and d = d_ref, so this reduces to b_pen = b_ref (V cos θ / V_ref)^(1/0.7).
- The plate is perforated if b < b_pen.
- The residual velocity follows Lambert–Jonas: v_r = (V^p − V_bl^p)^(1/p) with p = 2, where V_bl is the ballistic limit velocity for plate b at θ (the inverse of the relation above) [14].
- Calibration data (penetration of x mm at y m for each AP round) comes from period manuals and [9], and each value is cited per round in the data file.
- Non-AP rounds (ball, HE) get b_ref values low enough that armour stops them **(est.)**.

### 8.4 High explosive
**Fuze:**
- `instant`: detonate at the first skin contact.
- `delay(Δt_f)`: continue along the sorted intersection list for distance v_i Δt_f, stopping early at any part flagged `hard`, then detonate. This lets a delay-fuzed shell burst inside the wing or fuselage.

**Blast damage** to every part volume within r_max = k_r · W^(1/3), using Hopkinson–Cranz cube-root scaling with W the HE mass:

    Z = r / W^(1/3),    D_blast = k_HE · W · φ(Z),   φ(Z) = 1 / (1 + (Z/Z₀)³)    (est.)

r is measured to the nearest point of the part volume. Z₀ and k_HE are tuned. **Thin-walled "mine" shells** (M-Geschoss) have a high W/m ratio and therefore large blast effect, but weak kinetic and armour penetration. That reproduces their known strength against structure and weakness against armour. HE also adds a **skin-hole area** to the structural strips at the burst point, ∝ W^(2/3) **(est.)**. That feeds directly into the aero drag and lift degradation (`flight-dynamics.md` §4.14).

### 8.5 Incendiary
Incendiary rounds (API, HEI, incendiary) that hit a fuel tank, oil tank or engine roll for fire:

    p_fire = p_type · (1 − s_seal · k_seal) · f_fill

- s_seal = 1 for self-sealing tanks.
- f_fill models that partially empty tanks (vapour space) are the more dangerous **(est.)**.
- Fire is a subsystem state (`damage_smoke_*` emitters) with an extinguish-by-dive chance and a structural damage rate.
- Draws come from the target's deterministic RNG.

### 8.6 Mapping to subsystems (M7 detail)

| Part | Effects |
|---|---|
| Engine | power loss |
| Coolant or oil system | leak rate → temperature rise → seizure (`propeller.md` §2.10–2.11) |
| Fuel | leak, fire |
| Pilot | wounded (reaction time and g tolerance down) or killed |
| Control cables and rods | the surface goes free or jammed |
| Control surfaces and structure | strip health (area, C_L,max, ΔC_D); removal |
| Gear | collapse or lowered |
| Propeller | blade damage → imbalance, vibration, efficiency loss |
| Ammunition | explosion chance for HE ammunition boxes **(est.)** |
| Radiator | coolant loss |

All of these are data-driven per aircraft.

## 9. Determinism and networking

- Projectiles are deterministic functions of (fire start tick, gun, belt index, the gun's RNG stream, the shooter's state history). They are **not replicated individually**.
- The server replicates **fire events**: start and stop tick per trigger group, plus the belt position. Clients spawn the same projectiles locally for visuals: tracers, impacts and sounds.
- **The server alone resolves hits**, with lag compensation (`network.md` §9), and sends hit and damage events reliably.
- Visual-only impacts on clients (sparks) for rounds the client thinks hit are allowed. Damage state always comes from the server.

## 10. Bombs

- Point mass with C_D(M) for the bomb body plus fins, referenced to its maximum cross-section. The table is per bomb type, from firing or ballistic tables where available, otherwise estimated with a check against the published terminal velocity: v_t = √(2 m g / (ρ C_D A)).
- **Release:** v₀ equals the hardpoint's point velocity, plus an ejection impulse where fitted. Most WWII racks used gravity release.
- **Attitude:** for rendering only, the attitude follows the velocity through a first-order weathervaning lag.
- **Integration:** Heun at the tick, collision with terrain, water and targets as in §7.
- **Fuze arming:** most period bomb fuzes armed after a number of arming-vane revolutions, which is equivalent to a fall distance. A bomb released below the arming distance is a dud. The arming distance comes from the fuze data **(est.** per fuze if not cited).
- **Detonation:** instant, or delay seconds, which matters for skip and low-level bombing.
- **Effects:** cube-root-scaled blast against ground-target hit volumes, with hardness classes (soft, structure, armoured, hardened). Coefficients are **(est.)**, tuned to give sensible lethal radii.
- **Aiming aids** (dive-bomb sight depression tables, level-bombing sights) are computed with the same integrator at load time.

## 11. Rockets

- **Rail phase:** the motor fires and the rocket slides along a rail of length L_rail, constrained to the rail axis, with velocity relative to the aircraft. After leaving the rail it flies free. Zero-length launchers (e.g. HVAR posts) have L_rail ≈ 0.
- **Boost:** thrust F(t) along the rocket axis, constant over the burn time t_b by default (a thrust curve if published), with mass m(t) = m₀ − ṁ t. Free-flight drag uses C_D(M) as for projectiles.
- **Weathercock stability:** the rocket axis rotates towards the relative wind with a first-order lag, τ_wc ≈ 0.05–0.15 s **(est.)**. During boost, thrust along a lagging axis curves the trajectory towards the flight path, the gravity-turn "droop". The low-velocity RP-3 with its 60 lb head was known for this, needing large sight depression.
- **Validation:** the model must reproduce the published burn-out speeds (RP-3: 230 m/s with the 60 lb head and 380 m/s with the 25 lb AP head; HVAR: 419 m/s, in each case plus launch speed) within 5 %, given the published motor thrust and burn time (RP-3: 7.8 kN for 1.6 s). The propellant mass and C_D are the fitted unknowns, marked **(est.)**.
- **Cross-check:** for the RP-3 the published total impulse is 7.8 kN × 1.6 s ≈ 12.5 kN·s. Over an average mass of ≈ 40 kg that gives an ideal Δv of ≈ 310 m/s before drag and gravity, consistent with the 230 m/s burn-out figure with the heavy head.

## 12. Decisions for Sortie

1. **Point-mass ballistics** with a per-round Mach-dependent C_D table: measured where available, otherwise a G-function scaled by a fitted form factor, otherwise an analogue scaled to one datum. G1/G7 tables come from a primary reprint, never from memory.
2. **Density, Mach and wind** are evaluated along the path. Spin drift, Magnus and Coriolis are neglected, being under the dispersion level.
3. **Initial velocity** = aircraft CG velocity + ω × r_muzzle + MV along the (dispersed) bore. Emission is sub-tick timed, with partial first steps.
4. **Harmonisation** is solved at load time: ground or flight reference condition; point, spread or parallel patterns. The same integrator generates TOF tables for gyro sights and AI.
5. **Synchronised guns** use an RPM-dependent rate factor. Belts are repeating patterns. Tracers have a burn time. Barrel heat drives stoppages and dispersion. Recoil acts on the aircraft.
6. **Integrator: Heun (RK2) at 120 Hz**, measured at 2 mm error over 1.2 km, against metres for Euler variants.
7. **Collision:** swept segments in the target body frame from both tick poses (with sub-segments when the target rotates fast), a uniform-grid broadphase, analytic narrowphase against authored per-part hit volumes, ordered multi-hit processing, and a probabilistic propeller disc.
8. **Terminal model:** KE with obliquity and ricochet; ratio-form de Marre penetration calibrated per round with Lambert–Jonas residual velocity; HE with fuze delay, cube-root-scaled blast and skin-hole area feeding the aerodynamics; incendiary fire chance with self-sealing tanks. All coefficients are estimates tuned against sourced balance targets in M7.
9. **Determinism:** per-gun RNG streams with fixed draws per round. Projectiles are not replicated, only fire events. The server is authoritative for hits.
10. **Data hygiene:** every weapon figure carries a source. Values from secondary web sources are marked `verify` until checked against TM 9-225, TM 9-1990, period handbooks or Williams & Gustin.

**Suggested PLAN.md touch:** none required. §7.2 already matches. Optionally add "recoil and gun synchronisation" to the §7.2 feature list.

## 13. Sources

1. "M2 Browning", Wikipedia, accessed 2026-11 (AN/M2 rate of fire 750–850 rpm; M8 API 622.5 gr; M33 ball 706.7 gr and 2 910 ft/s): https://en.wikipedia.org/wiki/M2_Browning (secondary).
2. War Department, *TM 9-225: Browning Machine Gun, Caliber .50, AN-M2, Aircraft, Basic*, 1940s (primary; to be consulted for M7 data entry).
3. "Browning Machine Gun, Caliber .50, AN-M2", This Day in Aviation (quotes TM 9-225 for the 36 in barrel and the M2 AP muzzle velocity of 2 840 ft/s): https://www.thisdayinaviation.com/browning-machine-gun-caliber-50-an-m2/ (secondary).
4. "50 Caliber Data and Game Data", ED Forums thread quoting TM 9-225 and MIL-STD-662 (instrumental velocity 2 810 ± 30 ft/s at 78 ft): https://forum.dcs.world/topic/314818-50-caliber-data-and-game-data/ (tertiary; used only to locate the primary figure).
5. "MG 17 machine gun", Wikipedia, accessed 2026-11: https://en.wikipedia.org/wiki/MG_17_machine_gun (secondary).
6. "Hispano-Suiza HS.404", Wikipedia, accessed 2026-11: https://en.wikipedia.org/wiki/Hispano-Suiza_HS.404 (secondary).
7. "MG 151 cannon", Wikipedia, accessed 2026-11: https://en.wikipedia.org/wiki/MG_151_cannon (secondary).
8. "MK 108 cannon", Wikipedia, accessed 2026-11: https://en.wikipedia.org/wiki/MK_108_cannon (secondary).
9. Williams, A. G., Gustin, E., *Flying Guns: World War II — Development of Aircraft Guns, Ammunition and Installations 1933–45*, Airlife, 2003 (primary secondary-literature reference for gun, round, belt and synchronisation data and effectiveness comparisons).
10. "RP-3", Wikipedia, accessed 2026-11 (motor 800 kgf for 1.6 s; 230 m/s with 60 lb head, 380 m/s with 25 lb AP head; round masses): https://en.wikipedia.org/wiki/RP-3 (secondary).
11. "High Velocity Aircraft Rocket", Wikipedia, accessed 2026-11 (61 kg; 419 m/s plus launch speed; 20.6 kg warhead): https://en.wikipedia.org/wiki/High_Velocity_Aircraft_Rocket (secondary).
12. McCoy, R. L., *Modern Exterior Ballistics: The Launch and Flight Dynamics of Symmetric Projectiles*, Schiffer, 1999 (point-mass model, drag functions G1/G7 and their origin, measured drag curves for standard projectiles).
13. Carlucci, D. E., Jacobson, S. S., *Ballistics: Theory and Design of Guns and Ammunition*, 2nd ed., CRC Press, 2013 (interior, exterior and terminal ballistics; armour penetration relations including de Marre).
14. Lambert, J. P., Jonas, G. H., *Towards Standardization in Terminal Ballistics Testing: Velocity Representation*, BRL Report 1852, U.S. Army Ballistic Research Laboratories, 1976 (residual-velocity relation).
15. Kinney, G. F., Graham, K. J., *Explosive Shocks in Air*, 2nd ed., Springer, 1985 (Hopkinson–Cranz cube-root scaling).
