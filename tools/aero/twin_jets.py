#!/usr/bin/env python3
"""Writes data/aircraft/{f15c,fa18c}/aircraft.ron.

F/A-18C: the aerodynamics are the published fits to NASA's F/A-18 HARV data in
Chakraborty, Seiler and Balas, "Applications of Linear and Nonlinear Robustness
Analysis Techniques to the F/A-18 Flight Control Laws", AIAA 2009, tables 7 and
8. They hold from about 10 to 60 degrees; beyond that a flat plate takes over. At
0 the fit asks for 7 degrees of tail just to fly level, which fits a slow jet
with its flaps out, so below 10 degrees the pitching moment is an estimate.
Mass and inertia: NASA TM-107601. Actuators: the same report.

F-15C: mass distribution, size and actuators follow the F-15-like aircraft of
NASA CR-186019. No coefficient tables were found that one may read, so its
curves are estimates: a stable, tailed delta of aspect ratio 3 that trims to
about 33 degrees and loses the grip of its fins near 30.

All effects of Mach number are estimates, set so that the jets reach their
published speeds. Run from the repository root after changing anything here.
"""
import math

SLUG_FT2 = 1.35582


def table(rows, indent=8):
    pad = " " * (indent + 4)
    return "Table1D(knots: [\n" + "".join(f"{pad}({float(a)}, {y:.4f}),\n" for a, y in rows) + " " * indent + "])"


def odd(rows, share):
    """Mirrors a curve to negative angles, `share` as strong."""
    return [(-a, -share * y) for a, y in reversed(rows) if a > 0] + rows


def hornet():
    def cl(a):
        return 1.1645 * a**3 - 5.4246 * a**2 + 5.6770 * a - 0.0204

    def cd(a):
        return 1.4610 * a**4 - 5.7341 * a**3 + 6.3971 * a**2 - 0.1995 * a - 1.4994 + 1.5036

    angles = [0, 5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60]
    r = math.radians
    k, cd0 = 0.125, 0.0225
    lift = [(a, cl(r(a))) for a in angles] + [(75, 0.65), (90, 0.0)]
    drag = [(0, 0.0)] + [(a, max(cd(r(a)) - cd0 - k * cl(r(a)) ** 2, 0.0)) for a in angles if a >= 5]
    drag += [(75, 2.05), (90, 2.10), (135, 1.0), (180, 0.1)]
    every = [-20, 0, 10, 20, 30, 40, 50, 60, 90]
    capped = [(a, r(min(max(a, 0), 60))) for a in every]
    # The tail goes 24 degrees nose up and 10.5 nose down.
    tail = [(a, 1.1055 - 0.6401 * x) for a, x in capped]
    return dict(
        id="fa18c", name="F/A-18C Hornet",
        sources=[
            "Chakraborty, Seiler and Balas (2009), F/A-18 flight control laws: aerodynamic fits to F/A-18 HARV data",
            "NASA TM-107601 (Buttrill et al., 1992): F/A-18 mass, inertia, actuators",
            "US Navy fact file and GE Aerospace: published performance and F404-GE-400 ratings",
        ],
        empty=10433.0, fuel=4930.0, stores=400.0,
        inertia=[22337 * SLUG_FT2, 120293 * SLUG_FT2, 138945 * SLUG_FT2], ixz=-2430 * SLUG_FT2,
        ref_mass=14363.0, mass_source="NASA TM-107601, fighter escort with 60% fuel",
        mass_estimated="false",
        area=37.16, span=11.43, chord=3.51,
        cl=[(-180, 0.0), (-135, 0.8), (-90, 0.0)] + [p for p in odd(lift, 0.8) if p[0] > -90] + [(135, -0.8), (180, 0.0)],
        cd_sep=drag,
        cd0=[(0, 0.0225), (0.7, 0.0230), (0.85, 0.0255), (0.95, 0.0380), (1.05, 0.0560), (1.2, 0.0590), (1.5, 0.0520), (1.8, 0.0480), (2.0, 0.0470)],
        k=[(0, k), (0.8, 0.13), (1.05, 0.21), (1.4, 0.29), (2.0, 0.36)],
        mach_cl=[(0, 1.0), (0.85, 1.06), (1.05, 1.02), (1.4, 0.88), (2.0, 0.70)],
        cm=[(-180, 0.0), (-90, 1.0), (-20, 0.25), (0, 0.02)]
        + [(a, 0.1407 - 0.9931 * r(a)) for a in [10, 20, 40, 60]] + [(90, -1.05), (135, -0.6), (180, 0.0)],
        up=[(a, y * r(24)) for a, y in tail], down=[(a, -y * r(10.5)) for a, y in tail],
        mach_cm=[(0, 0.0), (0.85, 0.0), (1.15, -0.08), (2.0, -0.11)],
        cl_lef=0.0, cl_flap=0.40, cl_de=0.75,
        cm_q=[(a, -2.0 - 14.3 * x) for a, x in capped], cm_adot=-1.5,
        cy_beta=-0.8615, cy_dr=0.3079,
        clb=[(a, min(0.8102 * x**2 - 0.6446 * x - 0.0427, -0.04)) for a, x in capped],
        clp=[(a, -0.3370 + 0.0201 * x) for a, x in capped],
        clr=[(0, 0.08), (20, 0.20), (40, 0.20), (90, 0.0)],
        cl_da=0.1542, cl_dr=0.018,
        cnb=[(a, -0.3917 * x**2 + 0.3648 * x + 0.0894) for a, x in capped],
        cnp=[(0, -0.02), (90, -0.02)],
        cnr=[(a, -0.4375 - 0.0716 * x) for a, x in capped],
        cn_da=-0.004, cn_dr=-0.0724,
        drags=(0.075, 0.036, 0.045, 0.70),
        surfaces=(24, 25, 30, 34, 60),
        engine="2 × General Electric F404-GE-400",
        engine_source="GE Aerospace: 10,700 lbf dry and 17,700 lbf with afterburner, each; both together here",
        thrust=(2600.0, 97800.0, 157400.0), spool=(1.7, 0.8, 1.1, 0.3), tsfc=(2.3e-5, 5.2e-5, 0.16),
        dry=[(0, 1.0), (0.3, 0.93), (0.7, 0.98), (0.85, 1.0), (0.95, 1.0), (1.1, 1.0), (1.2, 1.0), (1.8, 0.9), (2.0, 0.7)],
        ab=[(0, 1.0), (0.3, 0.94), (0.7, 0.97), (0.85, 1.0), (0.95, 1.12), (1.1, 1.34), (1.2, 1.42), (1.4, 1.90), (1.6, 2.35), (1.8, 2.60), (2.0, 1.60)],
        g=(7.5, -3.0), aoa=25.0, trim=-20.3, roll=220.0, gains=(0.05, 0.04, 0.40), roll_gains=(0.24, 0.70, 0.30),
        lag=0.033, rates=(40.0, 100.0, 61.0, 18.0), full_g=17700.0, alpha_gains=(0.0, 1.0, 0.4),
        wheels=((4.71, 2.05), (-0.80, 1.55, 2.05)), wheel_source="Measured on the model; how far the centre of gravity lies above and ahead of the main wheels is an estimate.", belly=0.87, load=13300.0,
        vne=386.0, mach_limit=1.8,
        targets=(367.0, 531.0, 228.0, 67.6, 430.0, 74.0),
        target_source="Mach 1.8 and 45,000 ft/min: US Navy. Sea level speed (Mach 1.08) and take-off roll: estimates. Rotation speed: estimate. Stall: the lift above at the trimmed limit of 25 degrees",
    )


def eagle():
    lift = [(0, 0.0), (5, 0.33), (10, 0.68), (15, 1.00), (20, 1.24), (25, 1.41), (30, 1.51), (35, 1.54), (40, 1.48), (50, 1.30), (60, 1.05), (75, 0.55), (90, 0.0)]
    k, cd0 = 0.130, 0.0200
    # Share of the leading edge's pull that is lost.
    lost = {0: 0, 5: 0, 10: 0.25, 15: 0.45, 20: 0.75, 25: 0.9}
    drag = []
    for a, y in lift:
        if a < 75:
            full = y * math.tan(math.radians(a)) - k * y * y
            drag.append((a, max(full, 0.0) * lost.get(a, 1.0)))
    drag += [(75, 2.05), (90, 2.10), (135, 1.0), (180, 0.1)]
    return dict(
        id="f15c", name="F-15C Eagle",
        sources=[
            "NASA CR-186019 (Brumbaugh, 1991): size, inertia and actuators of an F-15-like aircraft",
            "USAF fact sheet and Pratt & Whitney: published performance and F100-PW-220 ratings",
            "Aerodynamic curves: estimates, see tools/aero/twin_jets.py",
        ],
        empty=12700.0, fuel=6100.0, stores=700.0,
        inertia=[28700 * SLUG_FT2, 165100 * SLUG_FT2, 187900 * SLUG_FT2], ixz=-520 * SLUG_FT2,
        ref_mass=20412.0, mass_source="NASA CR-186019 at 45,000 lb; weights: USAF",
        mass_estimated="true",
        area=56.5, span=13.05, chord=4.86,
        cl=[(-180, 0.0), (-135, 0.8), (-90, 0.0)] + [p for p in odd(lift, 0.8) if p[0] > -90] + [(135, -0.8), (180, 0.0)],
        cd_sep=drag,
        cd0=[(0, 0.0195), (0.7, 0.0198), (0.85, 0.0220), (0.95, 0.0330), (1.05, 0.0440), (1.2, 0.0450), (1.5, 0.0400), (1.8, 0.0365), (2.2, 0.0335), (2.5, 0.0320)],
        k=[(0, k), (0.8, 0.135), (1.05, 0.21), (1.4, 0.28), (2.0, 0.36), (2.5, 0.42)],
        mach_cl=[(0, 1.0), (0.85, 1.07), (1.05, 1.03), (1.4, 0.88), (2.0, 0.68), (2.5, 0.56)],
        cm=[(-180, 0.0), (-90, 0.8), (-20, 0.10), (0, 0.010), (10, -0.030), (20, -0.090), (30, -0.200), (40, -0.330), (60, -0.600), (90, -0.900), (135, -0.5), (180, 0.0)],
        up=[(-20, 0.28), (0, 0.29), (20, 0.27), (30, 0.24), (45, 0.18), (60, 0.12), (90, 0.05)],
        down=[(-20, -0.16), (0, -0.17), (20, -0.17), (30, -0.15), (45, -0.12), (60, -0.09), (90, -0.05)],
        mach_cm=[(0, 0.0), (0.85, 0.0), (1.15, -0.07), (2.5, -0.09)],
        cl_lef=0.0, cl_flap=0.32, cl_de=0.45,
        cm_q=[(-20, -4.5), (0, -4.0), (30, -5.0), (90, -3.5)], cm_adot=-1.2,
        cy_beta=-0.95, cy_dr=0.17,
        clb=[(-20, 0.02), (0, -0.07), (10, -0.12), (20, -0.15), (30, -0.10), (45, -0.06), (90, -0.05)],
        clp=[(-20, -0.33), (0, -0.33), (20, -0.25), (30, -0.17), (45, -0.12), (90, -0.12)],
        clr=[(-20, -0.05), (0, 0.07), (20, 0.20), (40, 0.15), (90, 0.0)],
        cl_da=0.115, cl_dr=0.012,
        cnb=[(-20, 0.13), (0, 0.14), (15, 0.12), (25, 0.05), (30, 0.0), (35, -0.05), (45, -0.03), (60, 0.0), (90, 0.0)],
        cnp=[(0, -0.02), (30, 0.05), (60, 0.0), (90, 0.0)],
        cnr=[(-20, -0.38), (0, -0.38), (30, -0.45), (60, -0.25), (90, -0.12)],
        cn_da=-0.010, cn_dr=-0.080,
        drags=(0.070, 0.028, 0.030, 0.60),
        surfaces=(25, 20, 30, 0.1, 45),
        engine="2 × Pratt & Whitney F100-PW-220",
        engine_source="Pratt & Whitney: 14,590 lbf dry and 23,770 lbf with afterburner, each; both together here",
        thrust=(4200.0, 129800.0, 211400.0), spool=(2.0, 0.9, 1.3, 0.35), tsfc=(2.05e-5, 5.6e-5, 0.24),
        dry=[(0, 1.0), (0.3, 0.94), (0.7, 0.94), (0.9, 0.97), (1.2, 1.12), (1.6, 1.2), (2.0, 1.2), (2.5, 1.0), (2.7, 0.8)],
        ab=[(0, 1.0), (0.3, 0.96), (0.7, 1.06), (0.9, 1.14), (1.2, 1.42), (1.6, 2.30), (2.0, 3.00), (2.2, 3.60), (2.5, 4.10), (2.7, 2.50)],
        g=(9.0, -3.0), aoa=27.5, trim=-17.6, roll=220.0, gains=(0.06, 0.04, 0.30), roll_gains=(0.30, 0.42, 0.55),
        lag=0.05, rates=(46.0, 100.0, 105.0, 25.0), full_g=17600.0, alpha_gains=(0.0, 1.8, 0.6),
        wheels=((4.55, 2.30), (-0.77, 1.375, 2.30)), wheel_source="Measured on the model; how far the centre of gravity lies above and ahead of the main wheels is an estimate.", belly=0.82, load=16450.0,
        vne=411.5, mach_limit=2.5,
        targets=(408.0, 737.0, 254.0, 59.4, 275.0, 60.0),
        target_source="Mach 2.5 and 50,000 ft/min: USAF. Mach 1.2 at sea level and take-off roll of 900 ft: common published figures. Rotation speed: estimate. Stall: the lift above at 27.5 degrees",
    )


def strut(name, x, y, z, stroke, spring, damp, steer):
    return f"""StrutSpec(
            name: "{name}",
            contact_body_m: ({x}, {y}, {z}),
            max_stroke_m: {stroke},
            spring_n_per_m: {spring:.1f},
            damp_compress_ns_per_m: {damp:.1f},
            damp_rebound_ns_per_m: {1.5 * damp:.1f},
            mu_roll: 0.018,
            mu_brake: {0.0 if steer else 0.62},
            mu_lateral: {0.72 if steer else 0.80},
            steerable: {str(steer).lower()},
            braked: {str(not steer).lower()},
        )"""


def write(j):
    rad = lambda d: f"{math.radians(d):.4f}"
    nose, (mx, my, mz) = j["wheels"]
    share = -mx / (nose[0] - mx)
    weight = j["load"] * 9.81
    main_k = weight * (1 - share) / 2 / 0.10
    nose_k = weight * share / 0.10
    main = lambda side, y: strut(f"gear_main_{side}", mx, y, mz, 0.42, main_k, main_k * 0.18, False)
    t = {k: table(j[k]) for k in ("cl", "cd_sep", "cd0", "k", "mach_cl", "cm", "up", "down", "mach_cm", "cm_q", "clb", "clp", "clr", "cnb", "cnp", "cnr", "dry", "ab")}
    out = f"""// Written by tools/aero/twin_jets.py. Change the numbers there.
AircraftSpec(
    id: "{j['id']}",
    name: "{j['name']}",
    sources: [
{"".join(f'        "{s}",' + chr(10) for s in j['sources'])}    ],
    mass: MassSpec(
        empty_mass_kg: {j['empty']},
        max_internal_fuel_kg: {j['fuel']},
        default_stores_mass_kg: {j['stores']},
        inertia_kg_m2: ({", ".join(f"{i:.1f}" for i in j['inertia'])}),
        inertia_xz_kg_m2: {j['ixz']:.1f},
        inertia_ref_mass_kg: {j['ref_mass']},
        source: "{j['mass_source']}",
        estimated: {j['mass_estimated']},
    ),
    aero: AeroSpec(
        wing_area_m2: {j['area']},
        wingspan_m: {j['span']},
        mac_m: {j['chord']},
        cl_alpha_deg: {t['cl']},
        cd_separation_deg: {t['cd_sep']},
        cd0_mach: {t['cd0']},
        k_induced_mach: {t['k']},
        cl_mach_scale: {t['mach_cl']},
        cm_alpha_deg: {t['cm']},
        cm_tail_up_deg: {t['up']},
        cm_tail_down_deg: {t['down']},
        cm_mach_shift: {t['mach_cm']},
        cl_lef: {j['cl_lef']},
        cl_flap: {j['cl_flap']},
        cl_de: {j['cl_de']},
        cm_q_deg: {t['cm_q']},
        cm_adot: {j['cm_adot']},
        cy_beta: {j['cy_beta']},
        cy_dr: {j['cy_dr']},
        cl_beta_deg: {t['clb']},
        cl_p_deg: {t['clp']},
        cl_r_deg: {t['clr']},
        cl_da: {j['cl_da']},
        cl_dr: {j['cl_dr']},
        cn_beta_deg: {t['cnb']},
        cn_p_deg: {t['cnp']},
        cn_r_deg: {t['cnr']},
        cn_da: {j['cn_da']},
        cn_dr: {j['cn_dr']},
        cd_airbrake: {j['drags'][0]},
        cd_gear: {j['drags'][1]},
        cd_flap: {j['drags'][2]},
        cd_beta2: {j['drags'][3]},
        max_stabilator_rad: {rad(j['surfaces'][0])},
        max_flaperon_rad: {rad(j['surfaces'][1])},
        max_rudder_rad: {rad(j['surfaces'][2])},
        max_lef_rad: {rad(j['surfaces'][3])},
        max_airbrake_rad: {rad(j['surfaces'][4])},
    ),
    engine: EngineSpec(
        name: "{j['engine']}",
        source: "{j['engine_source']}",
        count: 2,
        idle_thrust_sl_n: {j['thrust'][0]},
        mil_thrust_sl_n: {j['thrust'][1]},
        ab_thrust_sl_n: {j['thrust'][2]},
        mil_detent: 0.75,
        n2_idle: 0.60,
        spool_up_low_s: {j['spool'][0]},
        spool_up_high_s: {j['spool'][1]},
        spool_down_s: {j['spool'][2]},
        ab_lag_s: {j['spool'][3]},
        tsfc_mil_kg_per_ns: {j['tsfc'][0]},
        tsfc_ab_kg_per_ns: {j['tsfc'][1]},
        idle_fuel_flow_kg_s: {j['tsfc'][2]},
        // Two engines of this size, estimated from the F-16's.
        angular_momentum_kg_m2_s: {j['thrust'][2] / 129400.0 * 216.9:.1f},
        mach_dry_table: {t['dry']},
        mach_ab_table: {t['ab']},
    ),
    fbw: FbwSpec(
        max_g_pos: {j['g'][0]},
        max_g_neg: {j['g'][1]},
        max_aoa_deg: {j['aoa']},
        max_roll_rate_deg_s: {j['roll']},
        kp_g: {j['gains'][0]},
        ki_g: {j['gains'][1]},
        kd_q: {j['gains'][2]},
        kp_roll: {j['roll_gains'][0]},
        kd_yaw: {j['roll_gains'][1]},
        kp_beta: {j['roll_gains'][2]},
        actuator_tau_s: {j['lag']},
        stabilator_rate_deg_s: {j['rates'][0]},
        flaperon_rate_deg_s: {j['rates'][1]},
        rudder_rate_deg_s: {j['rates'][2]},
        lef_rate_deg_s: {j['rates'][3]},
        full_g_qbar_pa: {j['full_g']},
        k_alpha: {j['alpha_gains'][0]},
        k_alpha_limit: {j['alpha_gains'][1]},
        k_alpha_rate: {j['alpha_gains'][2]},
        tail_at_limit_deg: {j['trim']},
    ),
    gear: GearSpec(
        // {j['wheel_source']}
        nose: {strut("gear_nose", nose[0], 0.0, nose[1], 0.38, nose_k, nose_k * 0.19, True)},
        main_l: {main("L", -my)},
        main_r: {main("R", my)},
        cycle_time_s: 6.0,
        max_steer_rad: 0.5585,
        belly_clearance_m: {j['belly']},
    ),
    limits: LimitsSpec(
        max_g_pos: {j['g'][0]},
        max_g_neg: {j['g'][1]},
        vne_cas_mps: {j['vne']},
        mach_limit: {j['mach_limit']},
    ),
    targets: PerformanceTargets(
        max_speed_sl_mps: {j['targets'][0]},
        max_speed_12km_mps: {j['targets'][1]},
        climb_rate_sl_mps: {j['targets'][2]},
        stall_speed_clean_sl_mps: {j['targets'][3]},
        takeoff_roll_sl_m: {j['targets'][4]},
        rotate_speed_mps: {j['targets'][5]},
        source: "{j['target_source']}",
    ),
)
"""
    with open(f"data/aircraft/{j['id']}/aircraft.ron", "w") as f:
        f.write(out)


write(hornet())
write(eagle())
