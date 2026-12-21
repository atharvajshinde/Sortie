# Turbofan Jet Propulsion Model (Reference Design)

This note documents the modern low-bypass afterburning turbofan model implemented in `sortie-sim` (Decision D-042), replacing the retired WWII piston-propeller model.

## 1. Scope and physical fidelity

Modern 4th/4.5th-generation tactical fighters (F-16C, F-15C, F/A-18C) are powered by one or two low-bypass axial-flow turbofans with variable-area convergent-divergent exhaust nozzles and multi-stage afterburners (reheat). The simulation needs to reproduce:

1. **Dry (idle → military) and wet (afterburner / reheat) thrust regimes** across altitude (0–20 km) and Mach number (0.0–2.5).
2. **Ram-recovery thrust rise** at high subsonic and supersonic Mach numbers (inlet total pressure recovery increases mass flow and net thrust before thermal/inlet limits roll it off).
3. **Realistic turbine spool dynamics** (slow spool-up from flight idle, brisk mid-range response, faster afterburner light-off and shutoff).
4. **Thrust-specific fuel consumption (TSFC)** in dry vs. afterburner regimes (reheat burns ~2.5–3× the fuel per newton of thrust compared to military power).
5. **Variable exhaust nozzle geometry** (`nozzle_open` in `0..1`, narrowing at military power and flaring open in afterburner) for visual animation.
6. **Engine health & limits:** turbine inlet temperature (TIT) / overheat, flameout/restart, battle damage thrust loss and engine fire.

## 2. Throttle command mapping

Pilot throttle input `u_thr ∈ [0.0, 1.0]` is split at a detent `u_mil = 0.75`:

- `0.0 ≤ u_thr ≤ u_mil`: **Dry regime** from flight idle (`0%` dry command) to full Military Power (`100%` dry command), mapped smoothly as `cmd_dry = u_thr / u_mil`.
- `u_mil < u_thr ≤ 1.0`: **Afterburner (reheat) regime** with `cmd_dry = 1.0` and `cmd_ab = (u_thr - u_mil) / (1.0 - u_mil)`.

Core spool state `n2 ∈ [n2_idle, 1.0]` tracks `cmd_dry` through a first-order lag with asymmetric time constants:
- Spool-up near idle is slower (`tau_up ≈ 2.2 s` below 60% N2, `tau_up ≈ 0.9 s` above 60% N2).
- Spool-down (`tau_down ≈ 1.4 s`) represents rotor inertia.
- Afterburner stage `ab ∈ [0.0, 1.0]` engages only when `n2 ≥ 0.95` and tracks `cmd_ab` with `tau_ab ≈ 0.35 s`.

## 3. Thrust vs. altitude and Mach number

At static sea-level standard conditions (ISA, `M = 0`, `h = 0`):
- `T_idle_sl`: residual idle thrust (typically 3–5% of `T_mil_sl`).
- `T_mil_sl`: sea-level static military (dry) thrust in newtons.
- `T_ab_sl`: sea-level static maximum afterburner thrust in newtons.

At altitude `h` with atmospheric density ratio `sigma = rho / rho_0`, pressure ratio `delta = p / p_0`, and Mach number `M`:

### Altitude lapse
Turbofan net thrust scales roughly with ambient density ratio to an exponent `n_alt ≈ 0.72` in the troposphere (due to colder inlet air offsetting lower density) and `n_alt ≈ 1.0` in the isothermal stratosphere (`h > 11 km`):
- Let `f_alt(h) = (rho(h) / rho_0)^0.75` for `h ≤ 11 km`, smoothly transitioning to `f_alt(11 km) * (rho(h) / rho(11 km))` above `11 km`.

### Mach ram-effect factor
Low-bypass fighter turbofans experience a slight dip around `M ≈ 0.3` (ram drag exceeding pressure rise), followed by a strong ram-pressure boost up to `M ≈ 1.6–2.0`, then inlet-temperature and shock-loss roll-off above `M_peak`:
- **Dry Mach curve** `f_mach_dry(M)`: interpolated from a per-engine lookup table `(M, factor)` (typically `1.0` at `M=0`, `0.93` at `M=0.3`, `1.05` at `M=0.9`, `1.12` at `M=1.2`, tapering down above `M=1.5`).
- **Afterburner Mach curve** `f_mach_ab(M)`: interpolated from a per-engine table (ram pressure boost is stronger in reheat: `1.0` at `M=0`, `0.96` at `M=0.3`, `1.22` at `M=0.9`, `1.55` at `M=1.4`, `1.70` at `M=1.8–2.0`, rolling off past inlet design Mach).

Total net thrust per engine:
```
T_dry = (T_idle_sl + (T_mil_sl - T_idle_sl) * n2^2.6) * f_alt(h) * f_mach_dry(M)
T_ab_add = (T_ab_sl - T_mil_sl) * ab * f_alt(h) * f_mach_ab(M)
T_net = (T_dry + T_ab_add) * health_factor
```
The `n2^2.6` exponent reproduces the characteristic nonlinear thrust curve of an axial turbofan (most thrust comes in the top 25% of core RPM).

## 4. Fuel consumption (TSFC)

Fuel mass flow `mdot_fuel` (kg/s) uses sea-level-referenced TSFC (kg/(N·s)) corrected for Mach ram temperature (`1 + 0.25 * M`):
```
mdot_dry = T_dry * tsfc_mil * (1.0 + 0.25 * M)
mdot_ab  = T_ab_add * tsfc_ab * (1.0 + 0.15 * M)
mdot_total = max(mdot_idle, mdot_dry + mdot_ab)
```
Typical values (published Pratt & Whitney / GE specs):
- `tsfc_mil ≈ 2.1–2.3 × 10^-5 kg/(N·s)` (~0.74–0.80 lb/(lbf·hr)).
- `tsfc_ab  ≈ 5.5–6.0 × 10^-5 kg/(N·s)` (~1.95–2.10 lb/(lbf·hr)).

## 5. Nozzle and visual outputs

Each engine exposes normalized visual parameters in the sim snapshot:
- `rpm_norm`: `n2` (0..1) for cockpit RPM gauge and turbine audio pitch.
- `ab_level`: `ab` (0..1) for afterburner plume scale, shock-diamond brightness, and roar audio mix.
- `nozzle_open`: `0.55` at idle, closing to `0.25` at military power (high exit velocity), flaring to `1.0` at full afterburner.
- `egt_c`: exhaust gas temperature in °C (~450 °C idle, ~880 °C military, ~1050 °C max AB).
