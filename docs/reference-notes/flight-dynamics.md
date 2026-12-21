# Flight dynamics: design notes

**Scope.** This note specifies the 6-DOF rigid-body model in `sortie-sim`: frames, state, equations of motion and integrator; the aerodynamic model (per-surface / coefficient-table build-up with Mach compressibility & transonic/supersonic wave drag); fly-by-wire flight control laws (AoA/G limiters + direct law); high-lift leading-edge flaps, airbrake, gear drag, ground effect, and turbofan jet propulsion coupling (`jet-propulsion.md`); tricycle landing-gear and airframe contact model; and structural limits. The engine is specified in `jet-propulsion.md` and the 0–25 km ISA atmosphere in `atmosphere.md`. *(Updated under D-004 / D-042 for modern tactical jet fighters; any propeller/slipstream mentions in earlier M0 notes below are superseded by `jet-propulsion.md`.)*

**Used by:** M3 (flight model v1, flight-test runner, first hero aircraft), M4 (animation reads control-surface and gear state), M5 (instruments), M7 (damage feeds into per-surface aerodynamics), M8 (every new aircraft goes through §8–§10), M10 (deterministic sim on the server).

**Sources.** These notes are original. They are written from the public textbooks, NACA reports and standards listed in §14. Where a number is an engineering estimate rather than a cited value, it is marked **(est.)**.

Units are SI throughout. Angles are in radians in code; degrees appear only in prose.

---

## 1. Frames and conventions

### 1.1 World frame: local NED on a flat Earth
**Decision: the sim's world frame is a local-tangent-plane North-East-Down (NED) frame on a flat, non-rotating Earth.** The origin is the map origin and positions are f64.

Why NED rather than ENU or the renderer's Y-up:
- Every flight-dynamics text we draw on (Etkin & Reid; Stevens, Lewis & Johnson; Nelson; Roskam) writes its equations in NED world axes and Forward-Right-Down body axes. The sign conventions of α, β, p, q, r and of every stability derivative (C_mα < 0, C_lp < 0, C_nr < 0, C_nβ > 0 for a stable aircraft) are defined there. Using the same frames means we transcribe equations rather than re-derive their signs, and that removes the largest single class of flight-model bugs.
- Pairing NED with FRD makes the body frame right-handed, with the identity attitude meaning wings level, nose north.
- Altitude is −z. That is the only awkwardness, and it is hidden behind `altitude_m()` accessors.

The renderer and terrain use their own frame. One audited module, `sortie-sim::frames`, holds the fixed axis permutations (NED↔render, FRD↔glTF model axes), with unit tests. No other code converts axes.

**Flat Earth is adequate** for the 40×40 km to 100×100 km maps in the plan. At 50 km the curvature drop is d²/(2R) ≈ 196 m, but every aircraft and the terrain share the same flat frame, so nothing in the physics sees an inconsistency; the renderer may add visual curvature at the horizon. Earth rotation is neglected: the Coriolis acceleration 2Ω×V ≈ 2 × 7.29×10⁻⁵ × 200 ≈ 0.03 m s⁻², which is 0.3 % of g, does not affect any measured performance point beyond noise, and is irrelevant at gun ranges.

### 1.2 Body frame (FRD)
The origin is at the **aircraft datum**, a fixed reference point given in the data file, *not* the CG, because the CG moves as fuel and ammunition are used. Axes: x forward along the fuselage reference line, y out the right wing, z down. glTF models are authored in glTF's +Y-up, +Z-forward convention (the model contract in PLAN §6.2), and the fixed transform lives in `frames`.

### 1.3 Wind and stability axes
With v_a the air-relative velocity of the CG in body axes, (u, v, w):

    V = |v_a|,   α = atan2(w, u),   β = asin(clamp(v / V, −1, 1))

- **Wind axes** (x along v_a) are used for the global correction layer (§4.12) and for reporting lift and drag.
- **Stability axes** (body axes rotated by α about y) are used only when comparing against published derivative data, which is often given in stability axes.
- **Per-strip local flow angles** (§4.2) are the quantities that actually drive the aerodynamics. The global α and β are diagnostics and inputs to the correction layer.

### 1.4 Attitude
- Attitude is the unit quaternion **q_nb**, rotating body vectors into NED: v_n = q_nb ⊗ v_b ⊗ q_nb*. We store it as `glam::DQuat`.
- Euler angles (ψ, θ, φ, in 3-2-1 / yaw-pitch-roll order) are computed only for display, autopilots and tests: θ = asin(clamp(−2(q_x q_z − q_w q_y))), with atan2 forms for φ and ψ. They are **never** integrated, so the sim has no gimbal lock.

## 2. State and precision

All state is **f64**. f32 is used only for rendering after camera-relative subtraction (PLAN §4.2).

Continuous rigid-body state:

| Symbol | Meaning | Frame | Unit |
|---|---|---|---|
| p_cg,n | CG position (§3.5) | NED | m |
| v_n | CG inertial velocity (= ground-relative, flat Earth) | NED | m s⁻¹ |
| q_nb | attitude | body→NED | – |
| ω_b | angular velocity (p, q, r) | body | rad s⁻¹ |

Continuous subsystem states (each owned by its module and integrated in the same step):
- Propeller/engine rotor speed Ω and blade pitch β_blade (`propeller.md`)
- Per-strip separation variable f_i (§4.3)
- Downwash and sidewash lag states ε, σ (§4.7)
- Control-surface actual deflections δ_j and gear/flap/canopy positions (actuators)
- Turbulence filter states (`atmosphere.md` §8)
- Engine thermal states and fuel, oil and coolant masses

Discrete state, updated once per step after integration: gear friction anchors (§5.4), structural damage, stall-warning latches, and events.

Why f64 rather than f32: positions reach 50 km. f32 has a 4 mm ULP at 50 km, which is enough to make velocities computed by finite difference noisy, and integrating force sums of very different magnitude (gear spring ~10⁵ N plus aero ~10³ N) in f32 loses digits. f64 costs nothing measurable at our entity counts.

## 3. Equations of motion

### 3.1 Mass properties
The data file gives the **empty/basic mass properties**: m₀, the CG position r_cg0 relative to the datum, and the inertia tensor about the CG. It also lists **point and volume loads**: fuel tanks (with fill fraction), ammunition boxes, pilot, oil, coolant and stores, each with mass and position. Their own inertia is neglected (they are treated as point masses) unless a load provides one.

Whenever a load changes, which in practice is every step because fuel burns, recompute:

    m      = m₀ + Σ m_k
    r_cg   = (m₀ r_cg0 + Σ m_k r_k) / m
    I_cg   = I₀(shifted to r_cg) + Σ m_k [ (d_k·d_k) 𝟙 − d_k d_kᵀ ],    d_k = r_k − r_cg

Shifting I₀ uses the parallel-axis theorem with d₀ = r_cg0 − r_cg. The tensor uses the Etkin convention, with I_xz = ∫ x z dm and the off-diagonal entry −I_xz. Because the aircraft is symmetric, I_xy = I_yz = 0. Asymmetric stores, such as one bomb hung, put non-zero d_k,y into the general formula automatically, so we keep the full 3×3 formula and invert it in closed form.

The rate of change of inertia, dI/dt, is neglected. That is standard practice: fuel burn is slow compared with every dynamic mode.

All moments are taken about the **current CG**. Each force's lever arm is r_i − r_cg, computed every step.

### 3.2 Translational dynamics (in NED)

    m · dv_n/dt = R(q_nb) · F_b + m · g_n,     g_n = (0, 0, g(z))

Here F_b is the sum of all non-gravitational forces in body axes: aerodynamic strips, fuselage, propeller, gear and airframe contacts, and store ejection impulses. Integrating velocity in the inertial frame avoids the ω × v transport term and keeps the translational update linear.

### 3.3 Rotational dynamics with a spinning rotor
The airframe (including the engine stator and the propeller's mass) has inertia I about the CG. The rotor (propeller plus the rotating engine parts referred to it) spins about the unit axis a_p (body) at speed Ω relative to the airframe, with polar inertia I_p. Its angular momentum relative to the airframe is h = I_p Ω a_p. Further rotating groups, such as a crankshaft turning the other way through a spur reduction gear, add their own h_j = I_j Ω_j a_p with sign. The total angular momentum is H = I ω + Σ h_j. In the body frame:

    dH/dt + ω × H = M_ext
    I dω/dt = M_ext − ω × (I ω + Σ h_j) − Σ dh_j/dt

The rotor's own equation is I_p dΩ/dt = Q_eng − Q_aero, where Q_eng is the shaft torque delivered by the engine and Q_aero is the propeller's aerodynamic torque. So dh/dt = (Q_eng − Q_aero) a_p. M_ext includes the propeller's aerodynamic torque on the rotor, −Q_aero a_p, along with the propeller's off-axis moments (P-factor, §4.11). Substituting gives the airframe equation in its simplest implementable form:

    I dω/dt = M_surfaces + M_prop,offaxis − Q_eng a_p − ω × (I ω + Σ h_j)

So the airframe feels **engine torque reaction −Q_eng a_p** (not the aerodynamic torque), plus **gyroscopic coupling −ω × h**. Implementation: `propeller.md` gives Q_eng and h. The rigid body applies −Q_eng a_p and the ω × h term. The rotor integrates Ω itself. Nothing is counted twice.

### 3.4 Attitude kinematics

    dq_nb/dt = ½ q_nb ⊗ (0, ω_b)

The discrete update (§7) uses the exponential map, q_{k+1} = q_k ⊗ exp(½ ω_{k+1} Δt), where exp(½θ) = (cos(|θ|/2), sin(|θ|/2) θ̂). This is exact for constant ω over a step and needs no small-angle approximation. Renormalise after every step.

### 3.5 Position: track the CG

    dp_cg,n/dt = v_n

v_n is the velocity of the CG. If the state held the *datum* position instead, its rate would be v_n + R(q)(ω × (r_datum − r_cg)), which adds an extra transport term. **Decision: the state holds the CG position p_cg,n.** Any body point r (datum, wheel, strip, muzzle) is at p_cg,n + R(q)(r − r_cg) in the world. When the CG shifts in the body because of fuel burn, set p_cg,n ← p_cg,n + R(q)(r_cg,new − r_cg,old). That leaves the airframe's world position exactly where it was, and only the reference point moves.

## 4. Aerodynamic model

### 4.1 Architecture: a hybrid strip model
Two classical options:

- **A global derivative model**: tabulated C_L(α, M), C_D, C_m, plus linear damping and control derivatives (C_lp, C_mq, C_nr, C_lδa, ...) evaluated at the CG flow condition. It is cheap and directly matches flight-test-identified data. But it degrades at high α and β and in spins, where the derivatives are not constant. It cannot represent per-surface damage (a shot-off aileron, a holed left wing) without inventing separate derivatives for every damage state. And roll and yaw damping must be specified rather than emerging.
- **A surface (strip) build-up**: each lifting surface is cut into spanwise strips. Each strip computes its own local α, dynamic pressure and coefficients from its own local velocity, including ω × r, downwash and slipstream. Roll damping, yaw damping, adverse yaw, dihedral effect, spin autorotation, asymmetric stall, ground effect per side and damage per surface all *emerge*. The costs are more parameters and a model that is only as good as the induced-flow approximations.

**Decision: a hybrid.** The strip build-up is the primary model. A small **global correction layer** (§4.12) adds bounded increments to selected derivatives so the aircraft can be matched to identified flying-qualities data where strip theory is known to be biased, for example roll damping. Both layers are evaluated every step. The correction layer is zero by default, and every non-zero entry needs a `source` or an `estimated = true` justification in the data file.

Element inventory for a single-engine fighter (typical; counts are per side where it says so):

| Element | Strips | Notes |
|---|---|---|
| Wing panel L, R | 4–6 each | inboard to outboard; aileron and flap spans map to strips |
| Horizontal tail L, R | 2 each | elevator on all strips |
| Vertical tail | 2–3 | rudder; split vertically for blanketing in spins |
| Fuselage | 4–6 longitudinal segments | body lift/moment plus viscous crossflow (§4.8) |
| Components | – | gear legs and wheels, radiator, stores, canopy, as drag areas at positions |

That is about 25–30 force elements per aircraft, each a few table lookups and about 100 flops. At 120 Hz and 32 aircraft this is about 0.1 M element evaluations per second, which is trivial for a Raspberry Pi 5.

### 4.2 Local flow at a strip
Each strip i has, in body axes: aerodynamic centre r_i (quarter chord of the strip), unit chord vector c_i (pointing forward), unit normal n_i (pointing to the *pressure* side: +z for wings and tailplane, +y for the fin), span vector s_i = n_i × c_i, area S_i and chord ĉ_i. Incidence, dihedral and twist are encoded in c_i and n_i. Damage can rotate or scale them.

The local velocity of the strip relative to the local air, in body axes, is

    v_i = R(q)ᵀ (v_n − w_n(p_i)) + (ω − ω_g) × (r_i − r_cg) − u_ind,i

where w_n is the mean wind plus turbulence, ω_g is the turbulence angular velocity (`atmosphere.md` §8.3), and u_ind,i is the induced air velocity at the strip (downwash/sidewash §4.7, slipstream §4.11). The wake deficit at tail strips is applied as a factor √η_wake on the freestream part, before the slipstream is added.

Spanwise flow does not produce lift, by the independence principle for swept and yawed surfaces. So project v_i onto the section plane:

    v_p = v_i − (v_i · s_i) s_i,    V_p = |v_p|
    α_i = atan2(v_p · n_i, v_p · c_i)        ∈ (−π, π]
    q_i = ½ ρ V_p²,      M_i = V_p / a

Force directions: lift l̂_i = s_i × v̂_p, drag d̂_i = −v̂_p. With s = n × c, this gives correct signs for both wings and the fin: lift is up for positive α on the wings, and the fin side force opposes sideslip.

Rate effects emerge: roll rate gives α increments of ±p y/V along the span (roll damping and the C_lr term), yaw rate gives differential dynamic pressure (C_lr, C_nr), and pitch rate gives tail α increments of q l_t/V (C_mq).

### 4.3 Strip coefficients: attached and separated branches with a separation state
Each strip uses a section polar set (usually shared per surface):

- **Attached branch**, thin-aerofoil-like and valid over the full circle:
  C_L,att(α) = C_Lα,strip · sin(α_e) cos(α_e), with α_e = α − α₀ + Δα_δ, where Δα_δ is the control-surface or flap increment (§4.5).
  This equals C_Lα α_e for small α_e and has the flat-plate shape in reversed flow. C_Lα,strip is the 3-D lift-curve slope (§4.4) times the strip's Schrenk load factor.
- **Separated branch**, flat-plate normal force (the Viterna–Corrigan form):
  C_N = C_D,max sin α, so C_L,sep = C_D,max sin α cos α and C_D,sep = C_D,max sin² α + C_D,0
  with **C_D,max = 1.11 + 0.018 A** (Viterna & Corrigan 1982), A being the surface's aspect ratio.
- **Static attachment function** f_st(α) ∈ [0, 1]: 1 in the linear range, falling smoothly (smoothstep) to 0 between α_s1⁺ and α_s2⁺ for positive stall, with a mirror pair α_s1⁻, α_s2⁻ for negative stall. Optionally it re-attaches near ±180° for reversed flow (default off). The data supplies these four angles per surface, shifted per strip by the strip's twist. They are fitted so that the *static* C_L(α) produced by the blend below reproduces the published C_L,max and α at C_L,max (§8.3).
- **Blend.** With separation state f_i:

      C_L = f C_L,att + (1 − f) C_L,sep
      C_D = f C_D,att(α_e, M) + (1 − f) C_D,sep + C_D,wave + C_D,ind
      C_m(¼c) = f (C_m,ac + ΔC_m,δ) + (1 − f) C_m,sep

  - C_D,att is the section profile drag polar, which may include a laminar drag bucket for 6-series and NAA/NACA laminar sections, from Abbott & von Doenhoff data, plus control and flap increments.
  - C_m,sep = −C_N (x_cp(α) − 0.25), where the centre of pressure of the separated flat plate is x_cp(α)/ĉ = 0.5 − 0.25 cos α. That gives 0.25 at 0°, 0.5 at 90° and 0.75 at 180° **(est.**, matching the known flat-plate limits of ¼-chord at small α and mid-chord at 90°).

**Separation dynamics and stall hysteresis (Goman–Khrabrov form):**

    τ₁ df/dt = f_target − f
    f_target = clamp(f, f_lo(α_d), f_hi(α_d)),   α_d = α − τ₂ α̇

- f_hi = f_st(α) is the curve on which flow separates.
- f_lo(α) = f_st(α ± Δα_h) is the same curve shifted by Δα_h towards the linear range, with + on the positive-stall side and − on the negative side. Flow re-attaches only once α has dropped Δα_h below the stall angle.
- Inside the band [f_lo, f_hi] the state holds its value. **That is the static hysteresis loop.** The lag τ₁ and the delay τ₂ add the dynamic overshoot of C_L,max in rapid pull-ups (dynamic stall) and the delayed recovery.
- τ₁ and τ₂ scale with the convective time ĉ/V_p. Starting values are **τ₁ = 10 ĉ/V_p and τ₂ = 3 ĉ/V_p (est.)**, and Δα_h = 2°–4° **(est.)**. They are tuned per type to qualitative stall reports: wing-drop tendency, the speed of recovery once the stick moves forward, and accelerated-stall "flick" behaviour.
- **Integration:** f is updated with the exact exponential, f_{k+1} = f_target + (f_k − f_target) e^(−Δt/τ₁), which is unconditionally stable even at low V_p where τ₁ gets long. α̇ is the wrapped difference (α_k − α_{k−1})/Δt, low-pass filtered with τ = 2Δt.

This approach is continuous, so it does not need RK-stage bookkeeping. It produces stall hysteresis without a boolean latch. Different strips stall at different times because their α differs through twist, rate and asymmetry, so **wing drop, tip stall, snap rolls and spin autorotation emerge**: in a yawing, stalled wing the advancing panel has the higher q, and its f is lower or higher depending on α.

### 4.4 3-D lift-curve slope, load distribution and induced drag
**Lift-curve slope**, from the DATCOM/Helmholtz finite-wing formula (Raymer §12.4). It includes Mach and, through A_eff, ground effect:

    C_Lα = 2π A_eff / (2 + √(4 + (A_eff² β_M² / η²)(1 + tan² Λ_t / β_M²)))

- β_M = √(1 − M²), with M clamped ≤ 0.8 here; higher-Mach behaviour is in §4.10.
- η = c_lα,section / (2π), from the section data.
- Λ_t is the sweep of the maximum-thickness line.
- A_eff = A / φ_ge from §4.9 (equal to A out of ground effect).

This is evaluated per surface from the surface's flow Mach and height. Each strip's slope is C_Lα · k_i.

**Schrenk load factor k_i.** Strip theory with a uniform 3-D slope would give a rectangular span loading. Schrenk's approximation makes the local loading chord the average of the planform chord and the equivalent elliptic chord c_ell(y) = (4 S_panel,total / (π b)) √(1 − (2y/b)²):

    k_i = ½ (1 + c_ell(y_i)/ĉ_i),   then renormalised so that Σ k_i S_i = Σ S_i per panel

An elliptic wing such as the Spitfire's gets k ≈ 1 everywhere. A tapered wing such as the Bf 109's or P-51's carries relatively more load outboard than its chord alone suggests. Geometric twist (washout) is already in each strip's orientation.

**Induced drag and adverse yaw.** Each wing panel (L, R) has a mean lift coefficient C̄_L,panel, the area-weighted mean of its strips' C_L from pass 1 of the current step. The induced angle is α_ind = C̄_L,panel / (π e A_eff). Each strip then adds C_D,ind = f · C_L · α_ind, which is lift tilted back by α_ind. A deflected-down aileron raises its panel's C̄_L and therefore that panel's induced drag, so **adverse yaw emerges**. The factor f removes the trailing-vortex model where flow has separated. Evaluating C_L first and then induced drag, in two passes within the same step, is deterministic and avoids an implicit loop. The Oswald factor e is per aircraft (§8.4).

### 4.5 Control surfaces
Flap-type controls (aileron, elevator, rudder, trim tabs) act on the strips they span:

- **Effective incidence:** Δα_δ = τ(E) · η_δ(δ, M) · δ.
- **Thin-aerofoil effectiveness:** τ(E) = 1 − (θ_h − sin θ_h)/π, with θ_h = arccos(2E − 1) and E = c_f/c the control-chord ratio. This gives τ = 0.48, 0.55, 0.61 and 0.66 for E = 0.15, 0.20, 0.25 and 0.30.
- **Empirical multiplier** η_δ: 1.0 for |δ| ≲ 10°, falling to about 0.5 at 25°–30° **(est.**, per the trend of DATCOM's empirical flap-effectiveness charts). It also decreases above the critical Mach (§4.10). It is stored per surface as a table.
- **Control drag:** ΔC_D,δ = k_δ (τ δ)² **(est.)**, and section ΔC_m,δ = −(dC_m/dδ) δ from thin-aerofoil theory: ΔC_m,c/4 = −½ sin θ_h (1 − cos θ_h) δ, scaled by η_δ. This follows from the thin-aerofoil Fourier coefficients A₁ = (2δ/π) sin θ_h and A₂ = (δ/π) sin 2θ_h, and gives −0.65 per rad for E = 0.25.
- **Separated strips:** the control increment is multiplied by (0.3 + 0.7 f) **(est.)**, so controls keep some, but reduced, authority in a stall. That is the physical reason ailerons are poor at the stall and why rudder recovers spins.

**Hinge moments and pilot-force-limited deflection.** This is what made WWII ailerons and elevators "heavy" at high speed and is a defining handling trait of the period:

- C_h = C_h0 + C_hα α_s + C_hδ δ, using the surface's local α and δ.
- Hinge moment: H = C_h q_s S_c ĉ_c.
- Stick force: F = G · H, where G (rad m⁻¹) is the stick-to-surface gearing.
- The pilot's available force F_max(axis) comes from the input mapping: full stick deflection equals F_max, and the pilot cannot exceed it. With linkage stretch neglected, the reachable deflection is

      |δ_max(q)| = min(δ_mech, (F_max/G − |C_h0 + C_hα α_s| q S_c ĉ_c) / (|C_hδ| q S_c ĉ_c))

- The commanded deflection is limited to ±δ_max(q), with the input fraction scaling within that range. C_h derivatives come from NACA control-surface reports for the type where they exist, otherwise from DATCOM hinge-moment methods, and are always marked **(est.)**. F_max defaults are 220 N lateral and 350 N longitudinal **(est.)**, of the order of the force limits used in NACA flying-qualities work. This is the mechanism by which, for example, a type with heavy ailerons rolls poorly at 400 mph IAS while a type with balanced ailerons does not, and it should be validated against published roll-rate-versus-IAS curves at a stated stick force (§10.8).
- **Actuator dynamics:** δ̇ = clamp((δ_cmd − δ)/τ_act, ±δ̇_max), with τ_act = 0.05 s and δ̇_max = 120° s⁻¹ **(est.**, representing the pilot plus cable stretch). Trim tabs move slowly, at about 5° s⁻¹ **(est.)**.
- **Aeroelastic loss** of aileron power at high q, from wing torsion, which matters for some types: η_ae(q) = max(0, 1 − q/q_rev). q_rev is a per-type reversal dynamic pressure, cited when published and otherwise omitted (η_ae = 1).

### 4.6 Flaps and slats
Flap strips receive:
- **ΔC_L0** through Δα_δ, with τ from the flap chord ratio (and an extended chord c'/c for Fowler types).
- **Shifted stall angles**, so that ΔC_L,max of the panel matches the Raymer §12.4 method: ΔC_L,max = 0.9 ΔC_l,max (S_flapped/S_ref) cos Λ_HL. Representative section increments ΔC_l,max: plain and split ≈ 0.9, slotted ≈ 1.3, Fowler ≈ 1.3 c'/c, leading-edge slat ≈ 0.4 c'/c (Raymer, Table 12.2; *confirm values against the edition used before entering data*).
- **ΔC_D,flap** and **ΔC_m,flap** from a per-type table versus deflection **(est.** unless published), and an increment to tail downwash, ε_flap(δ_f) (§4.7), which produces the real trim change when flaps are lowered.
- **Automatic slats** (Bf 109): a slat state s ∈ [0, 1] driven by local α with hysteresis, opening between α_open and α_close at a rate limit of about 0.2 s. The open slat adds +Δα_s1, +Δα_s2 to the strip's stall angles. Asymmetric slat opening in yawed flight produces the known aileron-snatch behaviour naturally.

### 4.7 Downwash, sidewash and the tail
**Downwash at the horizontal tail.**

    ε_target = k_ε · C̄_L,wing,inboard · φ_ge + ε_flap(δ_f)

C̄_L,wing,inboard is the mean C_L of the wing strips ahead of the tail span. Because it uses the *actual* C_L rather than α, downwash collapses when the inboard wing stalls, giving the pitch change at the stall. The default k_ε = 2/(π A) is the classical far-field value of dε/dC_L for an elliptic wing (Etkin & Reid). It is refined per type from DATCOM tail-position charts and marked **(est.)**.

ε lags the wing by the convection time: τ_ε dε/dt = ε_target − ε with τ_ε = l_t/V, integrated exactly. **That gives C_mα̇ physically.** It is applied by rotating each tail strip's v_i about s_i by −ε.

**Sidewash at the fin** uses the DATCOM empirical relation, common to many textbooks:

    (1 + dσ/dβ) η_v = 0.724 + 3.06 (S_v/S)/(1 + cos Λ_c/4) + 0.4 z_w/d + 0.009 A

z_w is the height of the wing root below the fuselage centreline and d is the fuselage depth. The sidewash σ is lagged like ε and applied by rotating the fin strips' v_i about their span axis.

**Wake and blanketing.**
- η_wake = 0.90 **(est.)** at tail strips outside the slipstream.
- At high α (spins), part of the fin and rudder sits in the separated wake of the tailplane and fuselage. Each fin strip gets a blanketing factor η_blank(α, β) table **(est.**, shaped after the classical NACA spin-recovery tail-damping-power-factor reasoning). This is why the fin is split vertically into 2–3 strips: the bottom strip is blanketed first. Spin recovery quality comes from this table, and it is tuned per type against pilot's-notes spin descriptions.

### 4.8 Fuselage and components
**Fuselage.** The fuselage is split into N_f = 4–6 longitudinal segments, each with its local velocity (including ω × r) so that rotation produces distributed crossflow:

- **Axial drag** goes to the whole-body element: C_D0,fus from the component build-up (§8.5), referenced to S_ref.
- **Potential-flow body moment** (Munk), whole body: ΔC_mα,fus = K_f W_f² L_f / (S c̄) per degree, by the Perkins & Hage / Gilruth method (Raymer §16.3, K_f from chart) **(est.)**. The directional counterpart is C_nβ,fus ≈ −1.3 (Vol_f/(S b)) (D_f/W_f) per radian (Raymer §16.4) **(est.)**. Both are applied as moments about a body reference point using the CG-flow α and β, faded out above |α|, |β| ≈ 20° where the crossflow model takes over.
- **Viscous crossflow** per segment (Allen & Perkins, NACA TR 1048): normal force F_c = ½ ρ V_c² · d_seg · l_seg · C_dc, where V_c is the velocity component normal to the body axis and C_dc ≈ 1.2 for a circular section at subcritical crossflow Reynolds number (Hoerner) **(est.** for non-circular sections). This produces fuselage yaw damping in spins and the large side forces at high β.

**Component drag areas** (D/q in m²), each applied at its own position so it also produces moments:
- **Gear legs and wheels**, scaled by the gear position fraction, with a door/well transit drag bump at mid-travel **(est.)**. Representative drag per frontal area, from Raymer's landing-gear drag table: regular wheel and tyre ≈ 0.25, streamlined strut ≈ 0.05, round strut ≈ 0.30 (Raymer, Table 12.6; *values recalled from that table and to be verified before use*).
- **Radiator/oil cooler.** Net drag (positive) or thrust (negative, the Meredith effect) as a table versus radiator-flap position, mass flow and V. The P-51's ducted radiator recovers a meaningful part of its cooling drag. Values come from published NACA/NAA cooling data for the type or are marked **(est.)**.
- **Cowl flaps**, canopy open, stores and drop tanks, tail-wheel extension and gun-bay doors: tables versus position fraction.

### 4.9 Ground effect
McCormick's induced-drag factor, evaluated **per wing panel** using that panel's quarter-chord MAC height h above the ground plane (terrain or water) along the ground normal:

    φ_ge(h/b) = (16 h/b)² / (1 + (16 h/b)²)

This gives φ = 0.39, 0.72, 0.91 and 0.98 at h/b = 0.05, 0.1, 0.2 and 0.5. It enters as A_eff = A/φ_ge, which raises C_Lα and reduces induced drag through §4.4, and it multiplies the downwash (§4.7), producing the nose-down trim change in the flare. Because each panel uses its own height, a banked aircraft near the ground gets a small restoring roll moment. φ is clamped to ≥ 0.05 (h → 0).

### 4.10 Compressibility
WWII fighters reached M 0.7–0.8 in dives, and some reported higher, with drag rise, buffet, nose-down trim change (Mach tuck) and loss of elevator effectiveness. The model, per strip using local M_i:

1. **Subcritical lift-slope rise** through β_M in §4.4, clamped at M = 0.8.
2. **Drag divergence (Korn equation, unswept form)**, per strip, using its thickness ratio and current section C_L:

       M_dd = κ_A − (t/c) − C_L/10,   with κ_A = 0.87 for conventional sections (Mason)
       M_crit = M_dd − (0.1/80)^(1/3) = M_dd − 0.108
       ΔC_D,wave = 20 (M − M_crit)⁴ for M > M_crit (Lock's fourth-power law)

   A 15 % thick root strip at C_L 0.1 has M_dd ≈ 0.71. The thinner outboard strips diverge later, which gives a smooth, physically ordered drag rise. Above M_dd + 0.1 the quartic must not be extrapolated blindly: we switch to a table ΔC_D,wave(M) that flattens towards a plateau **(est.)**.
3. **C_L,max reduction with Mach.** The stall angles α_s1 and α_s2 shift down by k_αM · max(0, M − M_s0), so the high-altitude, high-Mach turn is buffet- and stall-limited at lower C_L, as observed. M_s0 ≈ 0.3–0.4 and k_αM per section family come from NACA high-speed section data where available **(est.** otherwise).
4. **Mach tuck.** A per-type nose-down increment applied to the wing strips' section moment, ΔC_m,ac = −k_tuck · max(0, M − M_crit)² **(est.)**. Combined with the loss of downwash, because C_L,inboard drops as shock-induced separation lowers f (point 3), this produces the nose-down tuck. The elevator effectiveness multiplier falls as η_δ,M = 1 − (1 − η_min) · smoothstep(M_crit, M_dd + 0.05, M), with η_min ≈ 0.4 **(est.)**.
5. **Tuning targets**, per type: the placarded dive limit (Mach or IAS), and qualitative pilot and NACA dive-test descriptions of the onset of buffet and trim change. These are qualitative gates, recorded in the type's test log, not ±2 % assertions.

### 4.11 Propeller coupling interface
`propeller.md` computes, per step, from the inflow at the hub:

```text
PropOutput {
    hub_b: DVec3,               // hub position, body
    axis_b: DVec3,              // unit thrust axis a_p
    thrust_n: f64,              // along axis
    normal_force_b: DVec3,      // in-plane force from inflow angle (propeller "fin effect")
    offaxis_moment_b: DVec3,    // P-factor yaw/pitch moments about the hub
    engine_torque_nm: f64,      // Q_eng, for the reaction term in §3.3
    rotor_momentum_b: DVec3,    // Σ h_j, for the gyroscopic term
    slipstream: Slipstream { axial_dv_disc, axial_dv_far, radius_far_m, swirl_rate_rad_s, origin_b, axis_b },
}
```

The aero model queries the slipstream for each strip behind the disc:
- Compute the strip's distance downstream x_s along the axis and its radial distance r_s.
- Inside the slipstream (r_s < r(x_s)), add the axial velocity increment Δv(x_s), which grows from axial_dv_disc at the disc to axial_dv_far beyond about one prop radius downstream (`propeller.md` §6), and the swirl velocity Ω_s × r about the axis. **Partial immersion**: blend by the strip's span fraction inside the slipstream radius.

From this, **elevator and rudder authority at low speed with power on** emerge, and so do the **swirl-induced yaw on the fin** and the **wing-root lift increase**. Torque reaction, P-factor and gyroscopic moments enter through the rigid-body terms in §3.3.

### 4.12 Global correction layer
Increments are applied about the CG in wind/body axes using the CG flow, nondimensionalised with q̄ S, b and c̄, and the usual rate normalisations p̂ = p b/(2V), q̂ = q c̄/(2V), r̂ = r b/(2V):

    ΔC_m = ΔC_m0 + ΔC_mα α + ΔC_mq q̂ + ΔC_mδe δ_e
    ΔC_l = ΔC_lβ β + ΔC_lp p̂ + ΔC_lr r̂ + ΔC_lδa δ_a
    ΔC_n = ΔC_nβ β + ΔC_nr r̂ + ΔC_np p̂ + ΔC_nδr δ_r
    ΔC_D = ΔC_D0(M) ;  ΔC_Y = ΔC_Yβ β

Rules:
- Faded by the wing's attached fraction f̄ (the area-weighted mean f) and by V (zero below 20 m/s), so the corrections cannot produce nonsense in spins or on the ground.
- Each |Δ| is bounded to 30 % of the emergent derivative, measured by the derivative tool below. Any larger correction is a modelling bug to fix in the strips.
- **The `sortie-tools aero-derivs` tool** trims the aircraft at a requested condition, perturbs α, β, p, q, r and each δ by central differences (±0.5° or the equivalent rate), and prints the emergent derivatives next to the DATCOM/Roskam estimates and any published identified values. It is the primary tuning instrument for flying qualities.
- Strip theory with a 3-D slope typically *under*-predicts |C_lp| compared with lifting-surface methods, because antisymmetric loading has a smaller induced penalty. ΔC_lp is expected to be negative and modest.

### 4.13 Low airspeed, reversed flow and the parked aircraft
- **Below V_p < 1 m/s**, a strip's forces are faded out with smoothstep(0.5, 1.0, V_p) and α is held at its last value. This prevents atan2 jitter on a parked aircraft in light wind.
- **Tail slides and reversed flow** are covered by the full-circle tables (attached branch sin·cos, separated flat plate). No special case is needed.
- **No formula divides by V** except the global layer's rate normalisation, which is faded out below 20 m/s. That is a key robustness property of the strip approach.

### 4.14 Damage hooks (for M7)
Each strip carries a `health` state that can be modified (area scale, C_L,max scale, C_D increment, removed). Control surfaces have a `jammed`, `free` or `missing` state. Removing a strip removes its forces and its mass, which is also moved out of the inertia sum. Loss of a wing panel therefore yields a correct, violent roll without any special code. A damage table maps hits on hit volumes (`ballistics.md` §7) to strip changes.

## 5. Landing gear and airframe contacts

### 5.1 Geometry and compression
Each gear unit has:
- an attach point r_a (body), a strut unit axis d (body, pointing down along the stroke), stroke s_max, and wheel radius r_w;
- a type: `main`, `tail` or `nose`, and steering mode (§5.5);
- a retract state from the actuator (a retracted gear has no contact, but its stowed position can become a belly contact).

Each step:
- Compute the wheel centre with the strut fully extended, then query the terrain for ground height and normal n_g (pointing up) at the contact point below the wheel.
- The penetration depth is δ = (ground height − lowest point of the tyre) measured along n_g.
- If δ ≤ 0 the wheel is airborne: zero force, and the strut relaxes to full extension.
- Otherwise, strut compression is s = clamp(δ / max(0.5, |d · n_g|), 0, s_max + s_bottom). Tyre compliance is folded into the spring (§5.2).
- The compression rate ṡ is computed from the contact-point velocity, not by finite difference: ṡ = −(v_c · n_g) / |d · n_g|, where v_c = v_n + R(q)(ω × (r_c − r_cg)) − v_ground (zero except for ships).

### 5.2 Normal force (oleo + tyre)

    F_n = max(0, k₁ s + k₂ s² + c(ṡ) ṡ)  +  F_bottom(s)
    c(ṡ) = c_comp for ṡ > 0, c_ext for ṡ < 0    (oleo damping is asymmetric; c_ext > c_comp, est.)
    F_bottom = k_b (s − s_max) for s > s_max      (bump stop)

The max(0, …) makes the gear unable to pull the aircraft down ("no suction"). The force acts along n_g at the contact point (r_c in body).

Parameter derivation:
- Choose k₁ so the static deflection at design weight matches drawings or photographs (typically 40–60 % of stroke) **(est.)**.
- k₂ gives the progressive stiffening of an air-oil strut.
- Damping c = 2ζ √(k₁ m_eff), with ζ_comp ≈ 0.3 and ζ_ext ≈ 0.6 **(est.)**.
- The effective mass for the gear's mode is m_eff = (1/m + (r × n)ᵀ I⁻¹ (r × n))⁻¹, the standard effective mass of a contact on a rigid body. Compute it at load time at the static attitude.

**Stability at 120 Hz** (§7.3) requires ω_n Δt = √(k₁/m_eff) Δt ≤ 0.5, i.e. ω_n ≤ 60 rad s⁻¹. For a 3.5 t fighter with about 1.6 t effective mass per main leg and 0.1 m static deflection, k ≈ 170 kN m⁻¹ and ω_n ≈ 10 rad s⁻¹, well inside the limit. The bump stop k_b is capped at m_eff (60 rad s⁻¹)². This is checked by an automated test over every aircraft's data, and the data loader rejects violators.

### 5.3 Tangential friction (rolling, braking, side force)
Contact frame:
- t_r is the wheel's rolling direction: the body x axis rotated by the steering angle, projected onto the ground plane.
- t_l = n_g × t_r.
- v_r = v_c · t_r and v_l = v_c · t_l.

    F_r = −F_n · (μ_roll + b · μ_brake) · sat(v_r / v_ε)
    F_l = −F_n · μ_side · sat(v_l / v_ε)
    sat(x) = x / √(1 + x²)        (smooth Coulomb; v_ε = 0.05 m/s)
    |F_r + F_l| limited to μ_peak F_n (friction circle)

- b ∈ [0, 1] is the brake input for that wheel after differential mixing (§5.5).
- Representative μ values (Raymer, Table 17.1; *confirm values against the edition used*): dry concrete rolling 0.03–0.05 and braking 0.3–0.5; hard turf rolling 0.05 and braking 0.4; soft turf rolling 0.07 and braking 0.3; wet grass rolling 0.08 and braking 0.2. Lateral μ_side ≈ 0.6–0.8 on a dry hard surface **(est.)**. The surface type comes from the terrain biome or runway map.

### 5.4 Static friction anchor (parked and braked)
A smooth Coulomb law creeps at very low speed and jitters. When |v_c| < 0.1 m/s and (b > 0.5, or the tangential force demanded is below μ_s F_n), the wheel enters **anchored** mode. It stores the ground-frame anchor point x_a and applies

    F_t = −k_a (x_c − x_a)_tangential − c_a v_c,tangential,   |F_t| ≤ μ_s F_n

with k_a chosen like k₁ for stability. If |F_t| saturates, the anchor releases and the wheel returns to sliding mode. This is a simplified bristle model in the spirit of the Dahl and LuGre friction models. It holds a braked aircraft on a slope, at run-up power, with zero drift. The mode transitions are discrete state updated after integration (§7.1).

### 5.5 Tailwheel, steering and brakes
Steering modes:
- `castering`: the wheel aligns with its own velocity. Lateral force is replaced by a small swivel-friction torque about the castor axis, plus a shimmy damper (first-order lag on the swivel angle) **(est.)**.
- `locked`: like a fixed wheel aligned with body x; full lateral friction.
- `steerable { max_angle, linked_to: rudder }`: steering angle = rudder fraction × max_angle. Beyond a breakout lateral force it becomes `castering`.
- `lock_switch`: the pilot toggles between `locked` and `castering`.

Brakes come in two schemes:
- `toe`: independent left and right inputs.
- `lever_differential`: a single lever with differential from rudder pedal position, as in British pneumatic systems. Mixing: b_L = lever · clamp(1 − rudder, 0, 1) and b_R = lever · clamp(1 + rudder, 0, 1), where rudder ∈ [−1, 1].

Per-type modes and limits come from the pilot's notes for the type and are cited in the data file.

Brake capacity: μ_brake is further limited by a maximum brake torque, T_b,max/r_w. Brake fade and overheating are out of scope for v1.

### 5.6 Airframe contacts, belly landings and ditching
Additional contact points are defined in the data and the model as `wheel_contact_*`/`contact_*` empties: wingtips, nose and spinner, belly (2–4 points), tail, prop tips and retracted gear. Each is a one-sided spring-damper with stiffness auto-derived as k = m_eff (30 rad s⁻¹)² and high sliding friction (μ ≈ 0.4–0.6 on ground **(est.)**). Contact events feed damage: prop strike stops the rotor, and a belly slide damages the radiator.

**Water**: each contact point below the water surface receives buoyancy ρ_w g V_sub (approximated per point) plus quadratic drag ½ ρ_w C_d A v². Ditching outcomes are determined by impact speed and pitch attitude through the damage model.

## 6. Structural limits

- **Data per type:** positive and negative limit load factors at a design gross weight, n_lim⁺(W_d) and n_lim⁻(W_d), with ultimate = 1.5 × limit by default (the classical design factor of safety; per-type values cited when published); placard dive speed V_D (IAS) and Mach limit; flap and gear limiting speeds.
- **Measured load.** We use the **wing panel root bending moment** rather than a global g figure. That captures rolling pulls, gust loads and asymmetric damage automatically. Each step, for each wing panel, compute M_root = Σ_strips (F_i · n_i) · (y_i − y_root).
- **Calibration at load time.** Run the trim solver in a symmetric pull-up at W_d and n_lim⁺ (and n_lim⁻), and record M_root,lim⁺ and M_root,lim⁻ per panel. Thereafter the damage criterion is ratio-based: λ = M_root / M_root,lim.
- **Damage:**
  - λ ≤ 1: no damage.
  - 1 < λ < 1.5: permanent set, with accumulated deformation D = max(D, (λ − 1)/0.5). This gives a small strip twist and drag increment on that panel, and the wing panel's health is reduced.
  - λ ≥ 1.5 (1 − w): panel failure; the strips are removed (§4.14). Here w ∈ [0, 0.5] is that panel's structural weakening from battle damage (M7).
- **Tail surfaces** use the same method with their own calibration manoeuvre, a full-deflection check at V_A **(est.)**.
- **Overspeed.** Above V_D or the Mach limit, control-surface flutter and skin damage events are drawn from the seeded RNG with a rate rising with the overspeed fraction **(est.)**. Gear and flap overspeed damages the respective actuator.
- **Pilot g effects** (grey-out, black-out, red-out) are an option in sortie-sim, driven by n_z history (sustained-g tolerance model). They are specified separately in M5 and only read n_z from here.

n_z is defined as the body-axis specific force −(F_b,z,non-gravity)/(m g₀), which is what an accelerometer reads.

## 7. Integration

### 7.1 Step order (fixed, documented, deterministic)
Per sim tick k → k+1, Δt = 1/120 s:

1. **Inputs**: apply the queued control commands for tick k, held constant across the step.
2. **Actuators**: update δ, gear, flap and canopy positions from the commands, using rate limits and the hinge-moment-limited δ_max(q_k).
3. **Environment**: atmosphere at the CG and per-panel heights; advance wind and turbulence (`atmosphere.md` §8) to tick k+1 values.
4. **Force evaluation from state x_k**: propeller and engine (from Ω_k and β_blade,k), aero strips in two passes (C_L, then induced drag), fuselage, components, gear and contacts. Everything is evaluated **once**.
5. **Sum forces and moments** about the CG.
6. **Integrate the continuous state** with semi-implicit Euler:

       ω_{k+1} = ω_k + Δt · I⁻¹ (M − ω_k × (I ω_k + h_k))
       v_{k+1} = v_k + Δt · (R(q_k) F_b / m + g)
       p_{k+1} = p_k + Δt · v_{k+1}
       q_{k+1} = normalise(q_k ⊗ exp(½ ω_{k+1} Δt))

   Subsystem states: Ω and β_blade by semi-implicit Euler inside the prop module; f_i, ε, σ and actuator lags by exact exponentials; fuel and thermal states by explicit Euler.
7. **Discrete updates**: friction anchors, structural damage, failure events, contact damage, stall-warning latches.
8. **Mass properties**: apply this step's fuel and ammunition consumption, recompute m, CG and I (§3.1), and adjust p for the CG shift (§3.5).

### 7.2 Why semi-implicit Euler at 120 Hz, not RK4
- **Accuracy.** The fastest physical modes of a WWII fighter are the roll subsidence, with time constant 1/|L_p| ≈ 0.07–0.3 s **(est.**, corresponding to |L_p| ≈ 3–15 s⁻¹), the short period at up to about 10 rad s⁻¹ in a fast dive **(est.)**, and gear modes at 10–25 rad s⁻¹. At Δt = 8.3 ms, |λΔt| ≤ 0.21 for all of them, which is well inside the explicit stability limit of 2. For the roll mode at the extreme |L_p Δt| = 0.125, Euler's per-step decay factor is 0.875 against the exact 0.8825: about 7 % too fast in a 70 ms transient. Steady-state roll rate, trim and every performance point are fixed points of the equations, so the integrator does not change them at all.
- **Semi-implicit (symplectic) Euler** updates velocity first and then position with the new velocity. It is energy-stable for the oscillatory gear and short-period modes, where explicit Euler would add energy. Its phase error at ωΔt = 0.2 is under 0.2 %.
- **RK4 would cost 4× the force evaluations.** That matters less for CPU than for **statefulness**: our force functions update hysteresis, anchors, damage and event state. RK4's intermediate stages would need a side-effect-free "evaluate" path and a separate "commit" path for every subsystem. That is a large, bug-prone design constraint for an accuracy gain we do not need. Discontinuities from contacts and stall switching also defeat RK4's order of accuracy.
- **Determinism** is identical for both methods. It depends on operation order and maths functions (§11), not on the method.
- **Verification test, required in CI:** run the full flight-test suite for the first hero aircraft at 120 Hz and at 960 Hz (8× substeps). Every measured performance figure must agree within 0.2 %, and the stall speed within 0.5 %. If a future aircraft fails this, the remedy is substepping that subsystem, such as the gear on landing, not changing the global integrator.

### 7.3 Stiffness budget
Rule: every spring-like element must satisfy √(k/m_eff) · Δt ≤ 0.5, and every damper 2ζω_n Δt ≤ 1. The data loader computes these for gear, contacts, the separation lag and the rotor, and refuses to load an aircraft that violates them. The rotor's equivalent stiffness is ∂Q_aero/∂Ω / I_p. For a fighter propeller this is typically about 10 s⁻¹ **(est.)**: fine.

## 8. Deriving parameters from published data

The following order matters. Earlier items constrain later ones.

### 8.1 Geometry
From general-arrangement drawings, manufacturer data and restoration references: wing area S (state whether it includes the fuselage-blanketed area, and keep that convention for C_L), span b, root and tip chords, MAC and its position, dihedral, incidence, washout, sweep (usually about 0), section at root and tip, tail areas S_h, S_v, tail arms l_h, l_v, control-surface chord ratios and spans, flap type, chord ratio and span, prop diameter and position, gear geometry. Cross-check against tail volume coefficients V_h = S_h l_h/(S c̄) and V_v = S_v l_v/(S b) in Raymer's typical ranges (Table 6.4) as a sanity check only. The real geometry is known, so we never estimate from volume coefficients.

### 8.2 Mass and inertia
- **Masses:** empty, design gross, and load items from weight-and-balance data in the pilot's notes or manufacturer documents, cited.
- **Inertia:** by component build-up (engine, propeller, pilot, guns, ammunition, fuel tanks, wing structure distributed along the span, fuselage, tail) using the parallel-axis theorem. Cross-check against Roskam's non-dimensional radius-of-gyration method (Roskam, *Airplane Design* Part V) and against any published measured inertias for the type or for similar types (NACA reports sometimes list them). Marked **(est.)** unless measured.

### 8.3 Section and lift data
- Identify the sections. Lednicer's *Incomplete Guide to Airfoil Usage* lists root and tip sections for most WWII types: NACA 2213 root to 2209.4 tip for the Spitfire, NACA 2R1 14.2 to 2R1 11.35 for the Bf 109, NAA/NACA 45-100 laminar for the P-51.
- Take c_lα, α₀, c_l,max (at the highest Reynolds number available, typically 6–9 × 10⁶, which is close to fighter flight Reynolds numbers of about 10⁷), C_m,ac and the drag polar from Abbott & von Doenhoff, *Theory of Wing Sections*, appendices.
- Correct c_l,max for roughness: the "standard roughness" data in Abbott & von Doenhoff is closer to service aircraft with paint, rivets and bug strikes, especially for laminar sections.
- 3-D C_L,max ≈ 0.9 · c̄_l,max · cos Λ for unswept wings (Raymer §12.4) as the starting point. It is then fitted to stall speed (§9).
- Post-stall comes from §4.3 (Viterna C_D,max from the aspect ratio).

### 8.4 Oswald efficiency
Start from Raymer's straight-wing estimate, e = 1.78 (1 − 0.045 A^0.68) − 0.64. This gives e = 0.87 at A = 6 and 0.84 at A = 7, an optimistic starting value because it represents the whole aircraft only roughly. Expect fitted values of 0.75–0.85 **(est.)**. e is identified from climb and sustained-turn data (§9).

### 8.5 Zero-lift drag build-up
Use Raymer's component build-up method (Raymer §12.5, after Hoerner):

    C_D0 = Σ_c (C_f,c · FF_c · Q_c · S_wet,c) / S_ref + C_D,misc + C_D,leak&protub + C_D,cooling
    C_f (turbulent) = 0.455 / ((log₁₀ Re)^2.58 (1 + 0.144 M²)^0.65)
    FF_wing = (1 + 0.6/(x/c)_m · (t/c) + 100 (t/c)⁴) · 1.34 M^0.18 (cos Λ_m)^0.28
    FF_fuselage = 1 + 60/f³ + f/400,  f = l/d

- Q is the interference factor: about 1.0–1.1 for a well-filleted wing-fuselage, and about 1.04–1.08 for tails (Raymer).
- Laminar-section credit for 6-series and P-51 wings is applied only to the extent supported by flight data. The NACA flight tests found that production finish lost most of the laminar run, so we default to turbulent C_f with a small credit **(est.)**.
- Cooling drag is a separate term (§4.8), because it changes with radiator-flap setting and power.
- Commonly quoted whole-aircraft C_D0 values (for example about 0.016–0.017 for the P-51D) are only plausibility checks. They are not inputs.

### 8.6 Tail, controls and stability
- Downwash k_ε comes from DATCOM tail-position charts. Fin sidewash comes from the §4.7 formula.
- Control chord ratios give τ (§4.5). Hinge-moment derivatives come from NACA control-surface reports (many WWII types were tunnel-tested at Langley and Ames) or DATCOM, marked **(est.)**.
- Emergent C_mα, the neutral point, C_nβ, C_lβ, C_lp and C_nr from the derivative tool are compared with DATCOM/Roskam (*Airplane Design* Part VI) estimates and with any published flight-identified stability data (static margin, short-period and Dutch-roll frequency and damping from NACA flying-qualities reports on the type, where they exist).

### 8.7 Engine and propeller
See `propeller.md` §9. The engine power curve is fitted *first*, against published power-versus-altitude curves, before the airframe fit. Otherwise drag and power errors cannot be separated.

## 9. Fitting against performance data

**Targets** (each with source, weight, configuration, power setting, fuel grade, and whether the speed is IAS/CAS/TAS):
- V_max at 2–4 altitudes, including at least one point in each supercharger gear
- Rate of climb at sea level and at altitude, and time to height
- Stall speed clean and in landing configuration, power off
- Sustained turn (radius or time for 360°) where comparative trial data exists
- Takeoff roll
- Glide (rarely published)

Source data comes from primary test reports and manuals: A&AEE and RAE reports for British types, Wright Field and NACA reports for US types, Rechlin and manufacturer data for German types, and the pilot's notes and flight operating instructions for each. The wwiiaircraftperformance.org archive collects many of these primary documents as scans; we cite the underlying document, not the website.

**Parameters**, the only free "knobs", each with a prior and bounds:
- C_D0 multiplier (±15 %)
- e (0.65–0.95)
- Wing C_L,max shift (via α_s1, ±2°)
- Flap ΔC_L,max (±20 %)
- Propeller efficiency scale (±4 %)
- Engine power scale (±3 %, only if the engine fit left a residual)
- Cooling-drag scale (±30 %)

**Method.** Levenberg–Marquardt on the residual vector r_j = (measured_j − published_j)/published_j, with the Jacobian computed by central finite differences, using the quasi-static trim solver (§10.1) for speed, followed by a full dynamic run of the acceptance suite. Add a prior term λ Σ ((θ − θ₀)/σ_θ)², so parameters do not drift to implausible values to absorb an error elsewhere.

**Identifiability rules:**
- C_D0 and propeller efficiency are confounded at a single V_max point. They separate only with data at different speeds: V_max (parasite-dominated) and climb at a low IAS (induced-dominated), at the same power.
- e is identified only from high-C_L points (climb, sustained turn).
- C_L,max is identified from stall speed only. It must not be adjusted to fit turn data unless the turn is C_L-limited.
- If a residual remains above 2 % after fitting, **do not add knobs**. Investigate the data: weight, power rating, IAS versus TAS, test-day correction, and whether the test aircraft was production-standard.

**Outputs.** The fitted values are written back into `aircraft.ron` with `estimated = true` and `fitted_against = [list of target ids]`. The fit report is saved in `docs/flight-tests/<type>.md`.

## 10. Flight-test runner procedures

All tests are headless, deterministic, on a standard day with no wind and no turbulence unless the test says otherwise, at the source's stated weight, CG and configuration. Autopilot controllers act **only through the pilot's control inputs** (stick, rudder, throttle, prop lever, trim): never by writing state. Their gains are fixed per test type, so a passing result reflects the flight model, not a cheat. The sim records at 120 Hz, and metrics are computed from the record.

### 10.1 Trim solver (shared)
Given (V, h, γ, turn rate or n, configuration, power), solve for (α, δ_e, δ_a, δ_r, φ, throttle or V) such that all six force and moment derivatives are zero. Use Newton–Raphson on the sim's force function evaluated at a frozen state (no integration), with finite-difference Jacobians and a damped step. Separation states are set to their static values f = f_st(α). This solver is used for fitting, for initial conditions and for the derivative tool. Every dynamic test also reports the quasi-static prediction. The two must agree within 0.3 % for steady-state tests, or the test is flagged.

### 10.2 Maximum level speed at altitude h
- Initial condition: trimmed level flight at h with V = 0.95 × V_expected, at the source's power setting (for example a specified manifold pressure and RPM, or "military" or "combat"), radiator automatic or at the stated setting.
- Controllers: altitude hold (elevator PI on altitude error plus vertical speed), wings level (aileron PD on φ), coordination (rudder PI on β).
- Converge until |V̇| < 0.005 m s⁻² averaged over 20 s and |h − h_target| < 2 m. Time limit 300 s, otherwise fail.
- Report the mean TAS over the last 20 s, and CAS if the source is in IAS.

### 10.3 Rate of climb and time to height
- **Rate of climb at h:** start at h − 300 m on the source's climb-speed schedule (IAS versus altitude) at climb power. The elevator controller holds IAS. Rate of climb is the slope of a least-squares line fitted to h(t) over h ∈ [h − 150, h + 150] m.
- **Time to height:** a continuous climb from the source's start condition (usually brake release or a stated altitude) following the schedule, with supercharger gear changes when the engine model dictates. Fuel burn is included.

### 10.4 Stall speed
- Start from trimmed level flight at 1.4 V_s,expected, at the configuration and power stated (usually idle, flaps up or down).
- The elevator controller commands deceleration at 1 kt s⁻¹ (0.514 m s⁻²), the traditional certification entry rate (the legacy 14 CFR 23.201 wings-level stall test, which reduces speed by no more than one knot per second; the current rule, §23.2150, defers the method to accepted means of compliance such as FAA AC 23-8C). Wings level with ailerons; β = 0 with rudder.
- The stall is the first of: the peak of C_L,total = n_z m g/(q̄ S) followed by a drop; a pitch rate below −2° s⁻¹ with the stick still moving aft; or full aft stick.
- Report the minimum CAS. Also report the buffet/warning margin (first strip f < 0.9).

### 10.5 Sustained turn
- At altitude h, full power. For each V in a sweep, find the bank angle at which V and h are both held constant (P_s = 0). The inner loops use elevator for altitude and rudder for β; an outer loop adjusts φ to null V̇.
- Turn rate ω = g √(n² − 1)/V and radius r = V/ω. Maximise ω over V by golden-section search on V.
- Report ω_max, the corresponding V and r, and whether the turn was C_L-limited or thrust-limited.
- Published sustained-turn data is scarce and often comparative (for example "out-turned type X at 10,000 ft"). Such targets are ranked qualitative comparisons between our aircraft, not ±2 % assertions, unless a quantitative source exists.

### 10.6 Takeoff roll
- Runway surface μ as the source states (hard or grass). Weight, flaps and power per the source.
- Throttle ramped to takeoff power over the time the manual recommends (3–5 s), because a slam would induce torque swing.
- Rudder controller holds heading. Elevator: neutral, then tail-up at the manual's tail-lift speed (for tailwheel types), then pitch-attitude hold until liftoff.
- The distance is measured from brake release to the first instant after which all wheel normal forces stay zero for 0.5 s. Also report the distance to 50 ft (15.24 m) if the source quotes it.

### 10.7 Glide ratio and sink
Throttle idle (or engine stopped, as the source states), prop control as stated, IAS held by elevator. L/D = V_horizontal/V_sink averaged over 60 s at the stated IAS. A sweep finds the best glide speed.

### 10.8 Roll performance
At IAS V and altitude h, from trimmed level flight, apply a step aileron input at the source's stated stick force (NACA wartime roll tests used fixed stick forces) or full deflection. Record the peak and steady roll rate and pb/2V. This compares against NACA lateral-control flight-test data (Gilruth & Turner's NACA Report 715 for method and criteria; type-specific Langley/Ames reports), and it validates the hinge-moment limits of §4.5.

### 10.9 Qualitative sorties (recorded, reviewed)
These are scripted input sequences that produce recorded replays for human review, plus automatic plausibility bounds:
- Power-off and power-on stalls, straight and turning
- Accelerated stall
- Spin entry: idle, full aft stick, full rudder at the stall, held for 3 turns. Then the recovery from the pilot's notes. Assert recovery within the published or expected number of turns and no divergence.
- High-speed dive to the placard limit (Mach effects onset)
- Engine failure on climb-out
- Crosswind landing (tailwheel ground loop tendency)

The PLAN M3 acceptance ("stalls, spins and ground handling behave plausibly in recorded test sorties") is evaluated on these.

### 10.10 Tolerances
Per PLAN §7.1: hard ±5 % and target ±2 % for quantitative published points. Every test result goes to the per-type flight-test log, with the git hash.

## 11. Numerical pitfalls and determinism

- **α near ±90° and reversed flow:** always use atan2. Never use atan(w/u). Use asin(clamp(·)) for β. The full-circle tables have no singularities.
- **Near-zero airspeed:** fade forces (§4.13). No 1/V except in the faded global layer.
- **Angle wrapping:** α̇ uses the wrapped difference, otherwise you get a 2π spike when crossing ±180° in a tail slide.
- **Table interpolation:** use monotone cubic (Fritsch–Carlson) or linear, never unconstrained cubic splines. Overshoot near C_L,max creates false local maxima that break the trim solver and stall detection. Tables are uniformly spaced in α where possible (O(1) lookup).
- **Quaternion drift:** renormalise every step. It is cheap and deterministic. Assert |q| − 1 < 10⁻¹² in debug builds.
- **Stiff contacts:** the §7.3 budget, enforced at load time. On a hard landing, the bump stop is the stiffest element and its k_b is capped.
- **Friction chatter:** the smooth Coulomb law plus the static anchor (§5.4). Never use sign(v).
- **Large-number cancellation:** positions far from the origin are f64. Relative vectors (r − r_cg) are computed in body frame from small numbers. World-space differences are computed before casting to f32 for rendering.
- **Mass-property updates:** recompute I⁻¹ only when the mass changes by more than 0.01 % since the last recomputation. This is deterministic, because the condition depends only on state.
- **Determinism:**
  - The sim must produce bit-identical results for identical inputs on the same build and platform. That is needed for replays and regression tests.
  - Rules: a fixed system order; no `HashMap`/`HashSet` iteration in sim code (use `Vec`/`BTreeMap` or index order); no multithreaded reductions in the step; no wall-clock time; a seeded RNG per stream (`atmosphere.md` §9).
  - Rust does not contract a·b + c into FMA unless `mul_add` is called explicitly. We never call `mul_add` in sim code, so results do not depend on CPU features.
  - **Cross-platform** (x86_64 desktop versus aarch64 Pi server): IEEE-754 guarantees correctly rounded + − × ÷ √, but `sin`, `cos`, `exp`, `ln`, `atan2` and `powf` come from the platform's libm and can differ in the last bit.
  - **Recommendation:** route all sim transcendentals through a `sortie-core::math` facade backed by the pure-Rust `libm` crate (a port of musl's libm). That gives identical results on every platform, and the cost is negligible at our call counts. Netcode does not require bit-exactness (`network.md` §7), but this makes client prediction errors essentially zero. The new dependency needs its line in `docs/decisions.md`.

## 12. Aircraft data-file shape (for M3)

This is a sketch for orientation. The exact RON schema is defined in M3.

```text
Aircraft(
  id: "p51d", source: [...],
  geometry: ( wing_area_m2, span_m, mac_m, ... ),
  mass: ( empty_kg, cg_empty_m, inertia_kg_m2: (ixx, iyy, izz, ixz), loads: [...] ),
  surfaces: [ ( name: "wing_L", strips: [...], section: "naa_45_100_root", ... ), ... ],
  sections: { "naa_45_100_root": ( cl_alpha_per_rad, alpha0_rad, alpha_s1_rad, ..., source, estimated ) },
  controls: [ ( name: "aileron_L", chord_ratio, strips: [..], ch_alpha, ch_delta, gearing_rad_per_m, source, estimated ) ],
  gear: [ ( name: "gear_main_L", attach_m, axis, stroke_m, k1_n_per_m, ... ) ],
  limits: ( n_limit_pos, n_limit_neg, design_weight_kg, vd_ias_m_s, mach_limit ),
  corrections: ( d_clp: 0.0, ... ),
  performance_targets: [ ( id, kind: MaxSpeed(alt_m), value, unit, source, conditions ) ],
)
```

## 13. Decisions for Sortie

1. **Frames:** world = local NED on a flat, non-rotating Earth; body = FRD with the origin at a fixed datum; the state holds the CG position. All conversions to render and glTF axes live in one `frames` module.
2. **State:** f64 throughout. The attitude is a unit quaternion, integrated with the exponential map and renormalised every step. Euler angles are for display only.
3. **Rotor coupling:** the airframe receives −Q_eng about the prop axis and the −ω × h gyroscopic term. The rotor integrates its own speed, so nothing is double-counted.
4. **Integrator:** semi-implicit Euler at 120 Hz with a fixed, documented step order. Forces are evaluated once per step. First-order lag states use exact exponentials. A CI test compares 120 Hz against 960 Hz (≤ 0.2 % on performance figures). RK4 is rejected because of the stateful subsystems and discontinuities, with no accuracy need.
5. **Aerodynamics:** a hybrid strip model, with 4–6 strips per wing panel, 2 per tailplane half, 2–3 fin strips, 4–6 fuselage crossflow segments and component drag areas, plus a bounded global correction layer that defaults to zero.
6. **Per-strip coefficients:** full ±180° attached (sin·cos) and separated (Viterna flat-plate) branches, blended by a Goman–Khrabrov separation state with a hysteresis band. Stall, hysteresis, dynamic stall, wing drop and spin autorotation emerge.
7. **Load distribution:** Schrenk, with per-panel induced drag (adverse yaw emerges).
8. **Lift-curve slope:** the DATCOM/Helmholtz finite-wing formula with Mach and ground effect (A_eff = A/φ, McCormick φ).
9. **Compressibility:** Prandtl–Glauert through the slope formula, Korn + Lock drag rise per strip, a C_L,max Mach reduction, a Mach-tuck ΔC_m and loss of elevator effectiveness. The high-Mach parameters are estimates tuned against placard limits and dive reports.
10. **Controls:** thin-aerofoil effectiveness with an empirical deflection multiplier, and hinge moments limiting deflection by pilot force, so stick-force-limited roll rates (the WWII "heavy ailerons") emerge.
11. **Gear:** per-wheel oleo spring-damper with asymmetric damping and a bump stop; smooth-Coulomb friction with a friction circle; a static anchor mode; castering, lockable or steerable tailwheels; toe or lever-differential brakes. A stiffness budget is enforced at load time.
12. **Structure:** limits are evaluated on wing-root bending moment, calibrated by the sim's own limit-load manoeuvre at load time, so rolling pulls and damage are handled.
13. **Parameter workflow:** geometry → mass/inertia → sections → C_D0 build-up → engine/prop fit → airframe fit (Levenberg–Marquardt with priors and ≤ 7 bounded knobs) → acceptance runs. Fitted values are flagged `estimated` and `fitted_against`.
14. **Flight-test runner:** a quasi-static trim solver plus dynamic tests flown through the pilot's controls with fixed-gain controllers. Procedures are as in §10.
15. **Cross-platform determinism:** use the `libm` crate for sim transcendentals (needs a `docs/decisions.md` entry), with no `mul_add` and no hash-order iteration.

**Suggested PLAN.md edit:** §7.1 says "semi-implicit/RK4 integration"; change it to "semi-implicit Euler at 120 Hz with a 960 Hz convergence check" per decision 4. §4.4 could add "transcendental functions via the `libm` crate for cross-platform determinism".

## 14. Sources

1. Etkin, B., Reid, L. D., *Dynamics of Flight: Stability and Control*, 3rd ed., Wiley, 1996 (frames, equations of motion, stability derivatives, downwash).
2. Stevens, B. L., Lewis, F. L., Johnson, E. N., *Aircraft Control and Simulation*, 3rd ed., Wiley, 2016 (6-DOF simulation, quaternions, trim, rotor gyroscopic terms).
3. Nelson, R. C., *Flight Stability and Automatic Control*, 2nd ed., McGraw-Hill, 1998 (DATCOM sidewash relation, derivative estimation).
4. Raymer, D. P., *Aircraft Design: A Conceptual Approach*, 6th ed., AIAA, 2018: §12.4 (lift-curve slope, C_L,max, high-lift increments, Table 12.2), §12.5 (component drag build-up, form factors, Table 12.6 landing-gear drag), §12.6 (Oswald estimate), ch. 16 (stability estimates), ch. 17 (ground-roll friction, Table 17.1). Table values marked "confirm" must be re-read from the edition used.
5. Hoak, D. E., et al., *USAF Stability and Control DATCOM*, Flight Control Division, AFFDL, Wright-Patterson AFB, 1978 rev. (public domain; control effectiveness, hinge moments, downwash).
6. Roskam, J., *Airplane Design*, Parts V (component weights and inertia) and VI (preliminary calculation of aerodynamic, thrust and power characteristics), DARcorporation, 1985–2000.
7. Abbott, I. H., von Doenhoff, A. E., *Theory of Wing Sections*, Dover, 1959 (section data and thin-aerofoil flap theory).
8. Hoerner, S. F., *Fluid-Dynamic Drag*, 1965, and *Fluid-Dynamic Lift*, 1985, Hoerner Fluid Dynamics (component drag, crossflow, flat-plate data).
9. Perkins, C. D., Hage, R. E., *Airplane Performance, Stability and Control*, Wiley, 1949 (fuselage moment method, hinge moments and stick forces; written in the WWII era).
10. McCormick, B. W., *Aerodynamics, Aeronautics, and Flight Mechanics*, 2nd ed., Wiley, 1995 (ground-effect factor φ, performance methods).
11. Viterna, L. A., Corrigan, R. D., "Fixed Pitch Rotor Performance of Large Horizontal Axis Wind Turbines", NASA CP-2230, DOE/NASA Workshop on Large HAWTs, 1982 (post-stall C_D,max = 1.11 + 0.018 A).
12. Goman, M., Khrabrov, A., "State-Space Representation of Aerodynamic Characteristics of an Aircraft at High Angles of Attack", *Journal of Aircraft* 31(5), 1994, pp. 1109–1115.
13. Schrenk, O., "A Simple Approximation Method for Obtaining the Spanwise Lift Distribution", NACA TM 948, 1940.
14. Mason, W. H., *Configuration Aerodynamics* course notes, Virginia Tech, ch. 7 "Transonic Aerodynamics of Airfoils and Wings" (Korn equation, Lock's fourth-power drag rise): http://www.dept.aoe.vt.edu/~mason/Mason_f/ConfigAero.html
15. Allen, H. J., Perkins, E. W., "A Study of Effects of Viscosity on Flow over Slender Inclined Bodies of Revolution", NACA Report 1048, 1951.
16. Gilruth, R. R., Turner, W. N., "Lateral Control Required for Satisfactory Flying Qualities Based on Flight Tests of Numerous Airplanes", NACA Report 715, 1941; Gilruth, R. R., "Requirements for Satisfactory Flying Qualities of Airplanes", NACA Report 755, 1943.
17. Lednicer, D., *The Incomplete Guide to Airfoil Usage*, UIUC Applied Aerodynamics Group: https://m-selig.ae.illinois.edu/ads/aircraft.html
18. Canudas de Wit, C., Olsson, H., Åström, K. J., Lischinsky, P., "A New Model for Control of Systems with Friction", *IEEE Trans. Automatic Control* 40(3), 1995 (LuGre friction; background for the anchor model).
19. Kimberlin, R. D., *Flight Testing of Fixed-Wing Aircraft*, AIAA Education Series, 2003 (performance flight-test methods: level speed, climb, stall, takeoff).
20. 14 CFR Part 23 (Airworthiness Standards: Normal Category Airplanes), legacy §23.201 (wings-level stall, ≤ 1 kt/s speed reduction) and current §23.2150; FAA Advisory Circular AC 23-8C, *Flight Test Guide for Certification of Part 23 Airplanes*, 2012.
21. Fritsch, F. N., Carlson, R. E., "Monotone Piecewise Cubic Interpolation", *SIAM J. Numer. Anal.* 17(2), 1980.
22. Fiedler, G., "Floating Point Determinism", Gaffer On Games, 2010: https://gafferongames.com/post/floating_point_determinism/
23. `libm` crate (Rust port of musl libm): https://crates.io/crates/libm
24. WWII Aircraft Performance archive (scans of primary test reports; cite the underlying document): http://www.wwiiaircraftperformance.org/
