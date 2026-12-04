# Atmosphere model: design notes

**Scope.** This note specifies the static atmosphere (temperature, pressure, density, speed of sound and viscosity versus altitude), non-standard days, the wind field, and the turbulence and gust model that `sortie-sim` uses. It also covers the airspeed conversions (TAS/EAS/CAS/Mach) that the flight-test runner and the instruments need, and the density/pressure-altitude helpers the engine model uses.

**Used by:** M3 (flight model v1: atmosphere module, unit tests, flight-test runner), M5 (instruments: altimeter, ASI, Mach), M8 (weather presets), M10 (turbulence has to be deterministic for client prediction).

**Sources.** These notes are written from public standards and textbooks, listed in §11. No game source code was consulted.

All quantities are SI: m, kg, s, K, Pa, rad. "Altitude" without a qualifier means **geometric altitude above mean sea level**, `z`.

---

## 1. Constants

| Symbol | Value | Unit | Source |
|---|---|---|---|
| g₀ (standard gravity) | 9.806 65 | m s⁻² | US Std Atm 1976 / ICAO Doc 7488 |
| R* (universal gas constant, 1976 value) | 8.314 32 | J mol⁻¹ K⁻¹ | US Std Atm 1976 |
| M₀ (mean molar mass of air, sea level) | 0.028 964 4 | kg mol⁻¹ | US Std Atm 1976 |
| R = R*/M₀ (specific gas constant) | 287.053 07 | J kg⁻¹ K⁻¹ | derived (ICAO quotes 287.052 87; the difference is under 1 ppm and irrelevant here) |
| γ (ratio of specific heats) | 1.4 | – | US Std Atm 1976 |
| r₀ (effective Earth radius for the geopotential) | 6 356 766 | m | US Std Atm 1976 |
| T₀ | 288.15 | K | sea level, ISA |
| p₀ | 101 325 | Pa | sea level, ISA |
| ρ₀ | 1.225 0 | kg m⁻³ | derived, p₀/(R T₀) = 1.224 999 |
| a₀ | 340.294 | m s⁻¹ | derived, √(γ R T₀) |
| β_S (Sutherland constant) | 1.458 × 10⁻⁶ | kg m⁻¹ s⁻¹ K⁻½ | US Std Atm 1976 |
| S (Sutherland temperature) | 110.4 | K | US Std Atm 1976 |

We use the 1976 constant set throughout, so the reference values below are internally consistent.

## 2. Geopotential versus geometric altitude

The standard atmosphere is defined in **geopotential altitude** H, which absorbs the decrease of g with height so that the hydrostatic equation can use the constant g₀:

    H = r₀ · z / (r₀ + z)            z = r₀ · H / (r₀ − H)

The difference is about 19 m at z = 11 km and 63 m at z = 20 km (see the table in §4). That is small but not zero. The conversion costs one division, so **we do it**: the public API takes geometric `z` and converts internally. That way our numbers match published tables, which are given in geometric altitude, to five significant figures, and the unit tests can use the tables directly.

**Gravity in the equations of motion.** We use the inverse-square law g(z) = g₀ · (r₀/(r₀ + z))². At 10 km this gives 9.7759 m s⁻², which is 0.31 % below g₀. That matters at the ±2 % accuracy target for ceilings and high-altitude climb, and the cost is negligible. We use a flat, non-rotating Earth for the dynamics (see `flight-dynamics.md` §1). The r₀ in this formula is the 1976 standard's effective radius, not a geodetic model; that is deliberate.

## 3. ISA layers and equations

Layer table, by geopotential altitude. Sortie needs the first three layers; the fourth is included so the function is total up to 32 km.

| Layer | H_b (m) | T_b (K) | Lapse L_b (K m⁻¹) | p_b (Pa) |
|---|---|---|---|---|
| 0 Troposphere | 0 | 288.15 | −0.006 5 | 101 325.000 |
| 1 Tropopause | 11 000 | 216.65 | 0 | 22 632.064 |
| 2 Lower stratosphere | 20 000 | 216.65 | +0.001 0 | 5 474.889 |
| 3 | 32 000 | 228.65 | +0.002 8 | 868.019 |

The base pressures in this table are computed from the equations below. They are not typed in from a table. The implementation should compute them once, at startup or in a `const fn`, from p₀ and the lapse rates, so that they cannot disagree with the formulas.

Within a layer, with ΔH = H − H_b:

- Temperature: T = T_b + L_b · ΔH
- Pressure, gradient layer (L_b ≠ 0): p = p_b · (T / T_b)^(−g₀ / (R · L_b))
- Pressure, isothermal layer (L_b = 0): p = p_b · exp(−g₀ · ΔH / (R · T_b))
- Density: ρ = p / (R · T)
- Speed of sound: a = √(γ · R · T)
- Dynamic viscosity (Sutherland): μ = β_S · T^(3/2) / (T + S)
- Kinematic viscosity: ν = μ / ρ

The troposphere exponent is g₀/(R·|L₀|) = 5.255 876. The density exponent (pressure exponent minus 1) is 4.255 876.

Above 32 km we clamp to the 32 km values and log once. WWII aircraft cannot reach that height, but the function must still be total.

## 4. Reference values for unit tests

Computed with f64 from the formulas above (script kept in the M0 scratch work and reproducible from §3). The geometric-altitude rows agree with the printed US Standard Atmosphere 1976 tables to the printed precision. Tests should assert a relative error ≤ 1 × 10⁻⁵ for T, p, ρ and a, and ≤ 1 × 10⁻⁴ for μ.

**By geometric altitude z (the API input):**

| z (m) | H (m) | T (K) | p (Pa) | ρ (kg m⁻³) | a (m s⁻¹) | μ (kg m⁻¹ s⁻¹) |
|---|---|---|---|---|---|---|
| 0 | 0.00 | 288.150 | 101 325.00 | 1.224 999 | 340.294 | 1.789 38 × 10⁻⁵ |
| 5 000 | 4 996.07 | 255.676 | 54 048.29 | 0.736 428 | 320.546 | 1.628 25 × 10⁻⁵ |
| 11 000 | 10 981.00 | 216.774 | 22 699.96 | 0.364 802 | 295.154 | 1.422 29 × 10⁻⁵ |
| 15 000 | 14 964.69 | 216.650 | 12 111.83 | 0.194 755 | 295.070 | 1.421 61 × 10⁻⁵ |
| 20 000 | 19 937.27 | 216.650 | 5 529.31 | 0.088 910 | 295.070 | 1.421 61 × 10⁻⁵ |

**By geopotential altitude H (to test the inner function directly):**

| H (m) | z (m) | T (K) | p (Pa) | ρ (kg m⁻³) | a (m s⁻¹) | ν (m² s⁻¹) |
|---|---|---|---|---|---|---|
| 0 | 0.0 | 288.150 | 101 325.000 | 1.224 999 | 340.294 | 1.460 72 × 10⁻⁵ |
| 5 000 | 5 003.9 | 255.650 | 54 019.912 | 0.736 115 | 320.530 | 2.211 77 × 10⁻⁵ |
| 11 000 | 11 019.1 | 216.650 | 22 632.064 | 0.363 918 | 295.070 | 3.906 41 × 10⁻⁵ |
| 15 000 | 15 035.5 | 216.650 | 12 044.571 | 0.193 674 | 295.070 | 7.340 25 × 10⁻⁵ |
| 20 000 | 20 063.1 | 216.650 | 5 474.889 | 0.088 035 | 295.070 | 1.614 83 × 10⁻⁴ |

Additional test properties:
- T, p and ρ are continuous across layer boundaries. Assert |f(H_b − ε) − f(H_b + ε)| < 10⁻⁶ relative at each H_b.
- p and ρ are strictly decreasing in z on [−500 m, 32 km].
- The round trip `geometric → geopotential → geometric` is exact to 10⁻⁹ m.

## 5. Non-standard days

A weather preset specifies:
- **ΔT**, the temperature offset from ISA in K, applied uniformly at all altitudes: T(H) = T_ISA(H) + ΔT. This is the "ISA+ΔT" convention used in performance manuals.
- **p_sl**, the sea-level pressure in Pa (the QNH-like value), with default p₀.
- Optionally, a different tropopause height. The default is 11 km geopotential. Moving it is out of scope for v1 because it would change the layer table.

The pressure is obtained by integrating the hydrostatic equation with the *actual* temperature profile, so the column stays physically consistent. In the troposphere:

    T_sl = T₀ + ΔT
    p(H) = p_sl · ((T_sl + L₀ H) / T_sl)^(−g₀ / (R L₀))

Above the tropopause we use the isothermal and gradient forms with T_b + ΔT and the base pressure carried up from below. ρ = p/(R T) as before.

Consequences that emerge from this and should be tested:
- On a hot day the air is thinner at a given geometric altitude, so true airspeed for a given indicated airspeed is higher and engine power is lower.
- The **altimeter** shows **pressure altitude** (or the altitude corrected to the set QNH), obtained by inverting the *standard* p(H) for the measured p. On an ISA+20 day it therefore under-reads true height as you climb, as a real altimeter does.

Humidity is neglected. Water vapour lowers density by less than about 1 % even on hot humid days (virtual-temperature effect), which is below our tolerance. We record this as an assumption, not an omission. If it is ever needed, use the virtual temperature T_v = T/(1 − 0.378 e/p).

## 6. Derived altitudes and airspeeds

### 6.1 Pressure altitude
This is the H that gives the measured p in the *standard* atmosphere (p_sl = p₀, ΔT = 0). In the troposphere:

    H_p = (T₀ / L₀) · ((p/p₀)^(−R L₀/g₀) − 1)    with L₀ = −0.0065

Convert to geometric altitude with §2 if needed. Most published performance data ("at 25,000 ft") is in pressure altitude on a standard day, where pressure altitude equals true altitude.

### 6.2 Density altitude
This is the altitude at which the standard atmosphere has the actual density ρ. In the troposphere:

    H_ρ = (T₀ / |L₀|) · (1 − (ρ/ρ₀)^(1/4.255 876))

Isothermal layer (11–20 km): H_ρ = 11 000 + (R T₁/g₀) · ln(ρ₁/ρ), with T₁ = 216.65 K and ρ₁ = 0.363 918.

Worked check: pressure altitude 2000 m on an ISA+20 day gives ρ = 0.938 29 kg m⁻³ and a density altitude of **2 692 m**.

**Engine use.** The physically based engine model in `propeller.md` uses **p and T directly** (intake pressure and charge temperature), not density altitude. Density altitude is provided for two things: (a) the simple Gagg–Farrar curve used for unsupercharged engines and sanity checks, and (b) comparison with published data that is quoted against density altitude.

### 6.3 Airspeeds
With V_T the true airspeed (magnitude of air-relative velocity) and M = V_T / a:

- **Equivalent airspeed:** V_E = V_T · √(ρ/ρ₀).
- **Impact pressure (subsonic, isentropic):** q_c = p · ((1 + 0.2 M²)^3.5 − 1).
- **Calibrated airspeed:** V_C = a₀ · √(5 · ((q_c/p₀ + 1)^(2/7) − 1)).
- **Indicated airspeed:** V_I = V_C plus the instrument/position error (per-aircraft table, default zero).
- **Inverse (CAS → TAS)**, which the flight-test runner needs because manuals quote IAS: q_c = p₀ · ((1 + 0.2 (V_C/a₀)²)^3.5 − 1), then M = √(5 · ((q_c/p + 1)^(2/7) − 1)), then V_T = M · a.

All of these formulas are valid for M < 1, which covers every WWII aircraft including Mach-limit dives. Above M = 1, clamp and log.

Unit-test anchors (computed with the formulas above):
- At sea level ISA, V_C = V_T for all V (assert to 10⁻⁹ relative).
- At z = 5000 m ISA with V_T = 150 m/s: M = 0.467 95, V_E = 116.30 m/s, and V_C = 117.74 m/s. V_C exceeds V_E because of compressibility. Assert a relative error ≤ 10⁻⁴, and assert that the CAS → TAS inverse returns 150 m/s to within 10⁻⁶.

## 7. Wind field

The air-mass velocity at a world point x and time t is the sum

    w(x, t) = w_mean(z) + w_shear(z) + w_turb(t) + w_gust(t)

expressed in the world frame (NED, see `flight-dynamics.md` §1). A positive north component means air moving north.

### 7.1 Mean wind
Piecewise-linear in altitude: a list of `(z_m, speed_m_s, from_direction_rad)` layers from the weather preset, interpolated in vector form (interpolate components, not angles). Above the top layer the wind is held constant.

### 7.2 Low-level wind shear (boundary layer)
Below 1000 ft AGL (304.8 m) the mean wind is reduced towards the ground with the logarithmic profile used in MIL-F-8785C:

    u(h) = W₂₀ · ln(h / z₀) / ln(6.096 / z₀),    for h ≥ z₀, else 0

Here h is the height above ground in m, W₂₀ is the wind speed at 20 ft (6.096 m), and z₀ is the roughness length. The specification gives z₀ = 0.15 ft (0.046 m) for terminal (approach/landing) flight phases and 2.0 ft (0.61 m) for other phases. **Sortie uses a terrain-dependent z₀** from the biome map: water and runway ≈ 0.0002–0.03 m, grass ≈ 0.03 m, crops and scrub ≈ 0.1 m, forest and towns ≈ 0.5–1 m. These are textbook micrometeorology orders of magnitude and are marked as estimates. The mission's W₂₀ is the same quantity that drives low-altitude turbulence intensity (§8.2), so the two stay consistent.

### 7.3 Variation across the airframe
The mean wind and shear are evaluated at the aircraft CG only. The spatial gradient across a 12 m span is tiny except in the lowest metres, where we ignore it. Turbulence *does* vary across the airframe, and that is represented by the rotational gust components p_g, q_g, r_g (§8.3), which the surface-based aero model applies as an air-mass angular velocity.

## 8. Turbulence: Dryden model per MIL-F-8785C

**Why Dryden and not von Kármán.** The von Kármán spectrum fits measured atmospheric turbulence slightly better at high frequency, but its spectral shape is irrational (exponent 5/6) and can only be approximated by fitted high-order filters. The Dryden spectrum has *rational* transfer functions, so each component is one or two first-order filters: exact to discretise, cheap, and easy to make deterministic. For a game at 120 Hz with turbulence mostly felt as 0.1–5 Hz bumps, the difference is not perceptible. MIL-F-8785C itself accepts either form. **Decision: Dryden.**

### 8.1 Spectra and forming filters (MIL-F-8785C form)
V is the true airspeed, b the wingspan, σ the RMS intensity and L the scale length. Each linear component is unit white noise passed through a forming filter:

    H_u(s) = σ_u · √(2 L_u / (π V)) · 1 / (1 + (L_u/V) s)
    H_v(s) = σ_v · √(L_v / (π V)) · (1 + √3 (L_v/V) s) / (1 + (L_v/V) s)²
    H_w(s) = σ_w · √(L_w / (π V)) · (1 + √3 (L_w/V) s) / (1 + (L_w/V) s)²

Rotational components (rad s⁻¹):

    H_p(s) = σ_w · √(0.8 / V) · (π / (4b))^(1/6) / L_w^(1/3) · 1 / (1 + (4b/(π V)) s)
    H_q(s) = ±(s/V) / (1 + (4b/(π V)) s) · H_w(s)
    H_r(s) = ∓(s/V) / (1 + (3b/(π V)) s) · H_v(s)

These are the MIL-F-8785C forms as reproduced in the MathWorks Dryden documentation [5]. MIL-HDBK-1797 uses slightly different v/w forms (2L and 2√3 factors). We implement the 8785C forms only and record that choice.

Interpretation and normalisation: with these filters the one-sided spectrum is Φ(ω) = |H(jω)|², and ∫₀^∞ Φ dω = σ². For a continuous-time filter driven by white noise w(t) with autocorrelation q·δ(τ), this normalisation corresponds to **q = π**. That is the source of the √(π/Δt) scaling in §8.4. (For H_u: with H = K/(1+τs), the stationary variance is K²q/(2τ); with K² = 2σ²τ/π this equals σ² exactly when q = π.)

### 8.2 Scale lengths and intensities
h is the height above ground in **feet** in the specification's formulas. Convert at the boundary and keep the internal state in SI.

**Low altitude (h < 1000 ft)**, defined in axes aligned with the horizontal mean wind and then rotated into body axes, per the MathWorks reading of the specification [5]:

    L_w = h,     L_u = L_v = h / (0.177 + 0.000823 h)^1.2            [ft]
    σ_w = 0.1 · W₂₀,   σ_u = σ_v = σ_w / (0.177 + 0.000823 h)^0.4

| Intensity | W₂₀ |
|---|---|
| Light | 15 kt (7.7 m/s) |
| Moderate | 30 kt (15.4 m/s) |
| Severe | 45 kt (23.2 m/s) |

Clamp h ≥ 10 ft (3.05 m) before using these formulas; otherwise L → 0 as h → 0.

**Medium/high altitude (h > 2000 ft)**, in body axes:

    L_u = L_v = L_w = 1750 ft (533.4 m),   σ_u = σ_v = σ_w = σ(h, P_exceed)

The σ comes from MIL-F-8785C Figure 7 (RMS intensity vs altitude for probability-of-exceedance curves). Digitised values, in ft/s, as tabulated in JSBSim's implementation of the same figure [6]:

| Altitude (ft) → | 500 | 1750 | 3750 | 7500 | 15000 | 25000 | 35000 | 45000 |
|---|---|---|---|---|---|---|---|---|
| 10⁻² Light | 6.6 | 6.9 | 7.4 | 6.7 | 4.6 | 2.7 | 0.4 | 0 |
| 10⁻³ Moderate | 8.6 | 9.6 | 10.6 | 10.1 | 8.0 | 6.6 | 5.0 | 4.2 |
| 10⁻⁵ Severe | 15.6 | 17.6 | 23.0 | 23.6 | 22.1 | 20.0 | 16.0 | 15.1 |

(Figure 7 also has 2×10⁻¹, 10⁻¹, 10⁻⁴ and 10⁻⁶ curves. We expose only the three named levels plus "off". Above 45 000 ft the light and moderate curves fall to zero. Sortie's ceiling is about 13 km, so we only need columns up to 45 000 ft.)

Interpolate linearly in altitude. **Between 1000 and 2000 ft**, interpolate both L and σ linearly between the low-altitude values at 1000 ft and the high-altitude values at 2000 ft. JSBSim does the same, and the specification leaves the transition to the implementer.

**These digitised values are a reading of a chart**, so they carry roughly ±0.2 ft/s reading error. That is acceptable for a game-feel model. Store the table in `data/atmosphere/turbulence.ron` with `source = "MIL-F-8785C Fig. 7, digitised as in JSBSim FGWinds"`.

### 8.3 Applying turbulence
- (u_g, v_g, w_g) is added to the air-mass velocity, rotated into body axes for the medium/high-altitude model, or from mean-wind axes to body axes for the low-altitude model.
- (p_g, q_g, r_g) is treated as an **air-mass angular velocity**: the surface model uses ω_rel = ω_body − ω_g when computing the local velocity at each strip (`flight-dynamics.md` §4.2). Sign conventions follow MIL-F-8785C, where q_g ≈ ∂w_g/∂x and r_g ≈ −∂v_g/∂x. In the 8785C form the upper sign of the ± and ∓ in §8.1 applies; verify it with a unit test in which a positive, spatially increasing w_g along the body x axis pitches the nose up relative to the air mass.
- On the ground, or below V = 15 m/s, the filters' V-dependence breaks down. Hold V at a 15 m/s floor inside the filters, and fade the turbulence amplitude to zero over the last 5 m AGL on the takeoff and landing roll. Taxiing in gusty conditions is handled by the discrete gust (§8.5) and the shear profile.

### 8.4 Discretisation for the 120 Hz fixed step
Let Δt = 1/120 s and n_k ~ N(0, 1) be independent standard normal samples from the deterministic sim RNG (§9). Filter parameters (τ = L/V, σ) are recomputed every step from the current V and h; the filter states carry over.

**First-order components (u, p): exact AR(1).**

    a = exp(−Δt/τ),     x_{k+1} = a · x_k + σ_x · √(1 − a²) · n_k

This is the exact discretisation of the Gauss–Markov process and has variance exactly σ² at any Δt/τ.

**Second-order components (v, w): cascade of exact lags.** Use the identity

    (1 + √3 τ s) / (1 + τ s)² = [1/(1 + τ s)] · [√3 + (1 − √3)/(1 + τ s)]

Implementation, with a = exp(−Δt/τ), K = σ √(L/(π V)), and input sample e_k = K · √(π/Δt) · n_k:

    z1_{k+1} = a · z1_k + (1 − a) · e_k
    z2_{k+1} = a · z2_k + (1 − a) · z1_k
    y_{k+1}  = √3 · z1_{k+1} + (1 − √3) · z2_{k+1}

Each lag is a zero-order-hold exact discretisation. The white-noise scaling √(π/Δt) follows from q = π in §8.1. A 4×10⁵-step Monte-Carlo check at V = 150 m/s gave the following ratios of measured to target σ: 1.006 at L = 100 m (τ = 80 Δt), 1.021 at L = 10 m (τ = 8 Δt), and 1.059 at L = 3 m (τ = 2.4 Δt). The error is therefore under 2.5 % for τ ≥ 8 Δt and grows only at the lowest heights. There the energy is near the 60 Hz Nyquist limit and is filtered out by the airframe response anyway. Accepted.

**Rotational q, r: filtered derivative.** With τ_q = 4b/(π V) and a lag state z_q on w_g, z_q_{k+1} = a_q z_q_k + (1 − a_q) w_g,k+1:

    q_g = ± (w_g − z_q) / (V · τ_q)       (because s/(1+τs) · x = (x − lag(x))/τ)

r_g is computed in the same way from v_g with τ_r = 3b/(π V) and the opposite sign.

### 8.5 Discrete gusts
For scripted events (a gust on short final, a thermal bump in the desert), use the MIL-F-8785C "1 − cosine" gust:

    v(x) = (V_m / 2) · (1 − cos(π x / d_m)),   0 ≤ x ≤ 2 d_m

Here x is the distance flown into the gust, d_m the gust half-length (m) and V_m the gust magnitude (m/s). Mission scripts trigger it with an axis, magnitude and length. It is added to w_gust in world axes.

## 9. Determinism and multiplayer

Turbulence is the main source of noise in the sim, so it must be reproducible on both server and client (`network.md` §7):

- Each aircraft has its own turbulence RNG stream, seeded as `hash(session_seed, entity_net_id, "turb")`. The stream is advanced exactly once per sim tick, using a fixed number of draws per tick (4: u, v, w, p) whether or not turbulence is active. That keeps the stream aligned when the intensity changes.
- The weather state (intensity level, mean wind layers) is part of the replicated world state, and changes take effect on a specified tick.
- Gaussian samples come from a deterministic transform such as Box–Muller, using `libm`-equivalent functions (see `flight-dynamics.md` §11 on cross-platform maths). The transform must not depend on the platform's libm in a way that changes results.

Two aircraft in close formation therefore see *uncorrelated* turbulence. Real formation aircraft see correlated turbulence, but the visual effect is negligible and correlation would require a shared spatial field. Recorded as an accepted simplification.

## 10. Decisions for Sortie

1. **ISA from the US Standard Atmosphere 1976 constant set**, layers up to 32 km. The API takes geometric altitude and converts to geopotential internally. Layer base pressures are computed from the formulas, not hard-coded.
2. **Gravity varies with the inverse square of radius** (g₀ at sea level, 9.776 at 10 km), on a flat, non-rotating Earth.
3. **Non-standard days** use ISA+ΔT plus sea-level pressure, integrated hydrostatically. The altimeter shows pressure altitude, so its errors are realistic.
4. **No humidity** (under 1 % density effect).
5. **The engine model uses p and T directly.** Density altitude is a helper for Gagg–Farrar and data comparison only.
6. **The airspeed module** provides TAS↔EAS↔CAS↔Mach (subsonic isentropic) and is used by instruments and the flight-test runner, because published data is usually IAS/CAS.
7. **Wind** = layered mean wind + log-law shear below 1000 ft with z₀ taken from the biome + Dryden turbulence + scripted 1−cos gusts.
8. **Turbulence is Dryden in the MIL-F-8785C form.** Intensities: low altitude from W₂₀ (15/30/45 kt); medium/high altitude from the Fig. 7 table (10⁻², 10⁻³, 10⁻⁵), stored in a data file with its source. Discretisation: exact AR(1) for first-order components, a cascade of exact lags with √(π/Δt) noise scaling for second-order components, and a filtered derivative for q and r.
9. **Turbulence RNG streams are per aircraft and deterministic**, with a fixed number of draws per tick.
10. **Unit tests** use the reference tables in §4, the continuity, monotonicity and round-trip properties, the airspeed anchors in §6.3, and a statistical test (σ within 3 % over 10⁵ steps at τ ≥ 10 Δt).

## 11. Sources

1. *U.S. Standard Atmosphere, 1976*. NOAA, NASA, USAF. NOAA-S/T 76-1562, U.S. Government Printing Office, Washington DC, 1976. NTRS: https://ntrs.nasa.gov/citations/19770009539
2. ICAO, *Manual of the ICAO Standard Atmosphere (extended to 80 kilometres)*, Doc 7488/3, 3rd ed., 1993.
3. *MIL-F-8785C, Military Specification: Flying Qualities of Piloted Airplanes*, 5 Nov 1980, §3.7 (atmospheric disturbances), incl. Fig. 7. Copy: http://www2.coe.pku.edu.cn/tpic/2011971042474.pdf
4. *MIL-HDBK-1797, Flying Qualities of Piloted Aircraft*, U.S. DoD, 1997 (and 1797B, 2012), Appendix on atmospheric disturbance models.
5. MathWorks, "Dryden Wind Turbulence Model (Continuous)", Aerospace Blockset documentation: https://www.mathworks.com/help/aeroblks/drydenwindturbulencemodelcontinuous.html (used for the transfer-function forms, the W₂₀ levels and the axis conventions).
6. JSBSim, `src/models/atmosphere/FGWinds.cpp` (LGPL), digitisation of MIL-F-8785C Fig. 7 and the 1000–2000 ft interpolation rule: https://github.com/JSBSim-Team/jsbsim/blob/master/src/models/atmosphere/FGWinds.cpp (consulted only for the chart values and the transition rule; no code used).
7. Hoblit, F. M., *Gust Loads on Aircraft: Concepts and Applications*, AIAA Education Series, 1988 (background on the Dryden and von Kármán spectra and the normalisation conventions).
8. Stevens, B. L., Lewis, F. L., Johnson, E. N., *Aircraft Control and Simulation*, 3rd ed., Wiley, 2016, ch. 2 (atmosphere and wind modelling for simulation), ch. 3 (airspeed relations).
9. Anderson, J. D., *Introduction to Flight*, 8th ed., McGraw-Hill, 2016, ch. 3 (standard atmosphere) and ch. 4 (airspeed measurement, CAS/EAS/TAS).
