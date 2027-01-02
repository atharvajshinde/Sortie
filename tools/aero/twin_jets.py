#!/usr/bin/env python3
"""Writes data/aircraft/{f15c,fa18c,f22a,f35a,xf15,tejas}/aircraft.ron.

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

F-22A and F-35A: weights, sizes, thrust and speeds are published. No table of
coefficients or inertias was found for either, so all their curves are
estimates like the F-15C's, shaped by the wing's sweep and aspect ratio and set
so that the jets reach the published figures. Inertias are scaled from the
F-15's and F/A-18's by mass and size. The limit on the angle of attack is the
game's own: the real jets go to 50 degrees and beyond, where nothing public
says how they handle.

XF-15 Altair: a fictional jet. It is the F-15C above with two F119-class
engines, canards and round nozzles that swing every way, as on NASA's F-15
ACTIVE. Nothing about it was ever measured: every number is the F-15C's, or an
estimate with its reason beside it, and what it can do is what comes out.

Tejas: size, weights, thrust and limits are published. NAL's reports on its wind
tunnel and flight tests exist, but could not be read, so its curves are
estimates: those of a slender tailless delta of aspect ratio 1.75.

All effects of Mach number are estimates, set so that the jets reach their
published speeds. Run from the repository root after changing anything here.
"""
import math
import os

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
        negative_g=(10.0, "10 s, with 10 s between two such flights: NATOPS A1-F18AC-NFM-000 (2000). That the engines then go out: estimate"),
        pair=(0.68, "NASA TM-107601: 18.9 in beside the middle 232.5 in behind the centre of gravity, turned 1.98 degrees outward ahead, so the thrust passes 26.9 in from it", "false"),
        engine_source="GE Aerospace: 10,700 lbf dry and 17,700 lbf with afterburner, each; both together here",
        taxi_steer="45 deg, estimated = true: less than the 75 deg quoted for the high gain, which needs a button held",
        start=(0.22, 10.0, 0.10, 26.0,
               "Estimated; no public manual found that confirms the figures (docs/reference-notes/cold-start.md)"),
        thrust=(2600.0, 97800.0, 157400.0), spool=(1.7, 0.8, 1.1, 0.3), tsfc=(2.3e-5, 5.2e-5, 0.16),
        dry=[(0, 1.0), (0.3, 0.93), (0.7, 0.98), (0.85, 1.0), (0.95, 1.0), (1.1, 1.0), (1.2, 1.0), (1.8, 0.9), (2.0, 0.7)],
        ab=[(0, 1.0), (0.3, 0.94), (0.7, 0.97), (0.85, 1.0), (0.95, 1.12), (1.1, 1.34), (1.2, 1.42), (1.4, 1.90), (1.6, 2.35), (1.8, 2.60), (2.0, 1.60)],
        g=(7.5, -3.0), aoa=25.0, trim=-20.3, roll=220.0, gains=(0.05, 0.04, 0.40), roll_gains=(0.24, 0.70, 0.30),
        lag=0.033, rates=(40.0, 100.0, 61.0, 18.0), full_g=17700.0, alpha_gains=(0.0, 1.0, 0.4),
        wheels=((4.71, 2.05), (-0.80, 1.55, 2.05)), wheel_source="Measured on the model; how far the centre of gravity lies above and ahead of the main wheels is an estimate.", load=13300.0,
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
        negative_g=(10.0, "10 s at any power: F-15E flight manual as quoted second hand. That the engines then go out, and the time to refill: estimates"),
        pair=(0.675, "Measured on the model's nozzles. NASA TP-3627 says only that they lie close to the middle", "true"),
        engine_source="Pratt & Whitney: 14,590 lbf dry and 23,770 lbf with afterburner, each; both together here",
        taxi_steer="45 deg, the manoeuvring range; estimated = true: only secondary sources quote it",
        start=(0.25, 12.0, 0.20, 24.0,
               "Throttle to idle at 20 percent rpm: simulator checklists, second hand (docs/reference-notes/cold-start.md). The rest is estimated"),
        thrust=(4200.0, 129800.0, 211400.0), spool=(2.0, 0.9, 1.3, 0.35), tsfc=(2.05e-5, 5.6e-5, 0.24),
        dry=[(0, 1.0), (0.3, 0.94), (0.7, 0.94), (0.9, 0.97), (1.2, 1.12), (1.6, 1.2), (2.0, 1.2), (2.5, 1.0), (2.7, 0.8)],
        ab=[(0, 1.0), (0.3, 0.96), (0.7, 1.06), (0.9, 1.14), (1.2, 1.42), (1.6, 2.30), (2.0, 3.00), (2.2, 3.60), (2.5, 4.10), (2.7, 2.50)],
        g=(9.0, -3.0), aoa=27.5, trim=-17.6, roll=220.0, gains=(0.06, 0.04, 0.30), roll_gains=(0.30, 0.42, 0.55),
        lag=0.05, rates=(46.0, 100.0, 105.0, 25.0), full_g=17600.0, alpha_gains=(0.0, 1.8, 0.6),
        wheels=((4.55, 2.30), (-0.77, 1.375, 2.30)), wheel_source="Measured on the model; how far the centre of gravity lies above and ahead of the main wheels is an estimate.", load=16450.0,
        vne=411.5, mach_limit=2.5,
        targets=(408.0, 737.0, 254.0, 59.4, 275.0, 60.0),
        target_source="Mach 2.5 and 50,000 ft/min: USAF. Mach 1.2 at sea level and take-off roll of 900 ft: common published figures. Rotation speed: estimate. Stall: the lift above at 27.5 degrees",
    )


def separation(lift, k, lost):
    """Drag past `k` CL^2: the share `lost` of the leading edge's pull is gone."""
    out = []
    for a, y in lift:
        if a < 75:
            full = y * math.tan(math.radians(a)) - k * y * y
            out.append((a, max(full, 0.0) * lost.get(a, 1.0)))
    return out + [(75, 2.05), (90, 2.10), (135, 1.0), (180, 0.1)]


def around(lift):
    """The lift curve for every direction of the wind."""
    return [(-180, 0.0), (-135, 0.8), (-90, 0.0)] + [p for p in odd(lift, 0.8) if p[0] > -90] + [(135, -0.8), (180, 0.0)]


def scaled(inertia, mass, span, length):
    """Inertias of a jet that is this many times as heavy, wide and long."""
    x, y, z = inertia
    return [x * mass * span**2, y * mass * length**2, z * mass * length**2]


def raptor():
    lift = [(0, 0.0), (5, 0.29), (10, 0.60), (15, 0.90), (20, 1.16), (25, 1.37), (30, 1.52), (35, 1.58), (40, 1.55), (50, 1.36), (60, 1.08), (75, 0.55), (90, 0.0)]
    k = 0.140
    j = eagle()
    j.update(
        id="f22a", name="F-22A Raptor",
        sources=[
            "USAF fact sheet: weight 43,340 lb, internal fuel 18,000 lb, span 44 ft 6 in, Mach 2 class, supercruise above Mach 1.5",
            "Lockheed Martin F-22 product card FG15-1758: wing area 840 sq ft, engines in the 35,000 lb class",
            "Aerodynamic curves and inertias: estimates, see tools/aero/twin_jets.py",
        ],
        empty=19659.0, fuel=8165.0, stores=400.0,
        inertia=scaled(eagle()["inertia"], 24140 / 20412, 13.56 / 13.05, 18.92 / 19.43), ixz=-600 * SLUG_FT2,
        ref_mass=24140.0, mass_source="Weights: USAF fact sheet. Inertia: scaled from the F-15's by mass and size",
        area=78.04, span=13.56, chord=6.73,
        cl=around(lift), cd_sep=separation(lift, k, {0: 0, 5: 0, 10: 0.20, 15: 0.40, 20: 0.65, 25: 0.85}),
        cd0=[(0, 0.0158), (0.7, 0.0161), (0.85, 0.0178), (0.95, 0.0290), (1.05, 0.0440), (1.2, 0.0450), (1.5, 0.0340), (1.8, 0.0300), (2.0, 0.0315), (2.5, 0.0400)],
        k=[(0, k), (0.8, 0.145), (1.05, 0.21), (1.4, 0.28), (2.0, 0.36), (2.5, 0.42)],
        cm=[(-180, 0.0), (-90, 0.8), (-20, 0.10), (0, 0.010), (10, -0.030), (20, -0.090), (30, -0.200), (40, -0.350), (60, -0.640), (90, -0.900), (135, -0.5), (180, 0.0)],
        cl_lef=0.10, cl_flap=0.30, gains=(0.08, 0.065, 0.36), roll_gains=(0.34, 0.50, 0.55),
        surfaces=(25, 20, 30, 30, 30),
        # No airbrake of its own: this is what rudders and ailerons turned
        # against each other are taken to give.
        drags=(0.050, 0.026, 0.030, 0.60),
        count=2, engine="2 × Pratt & Whitney F119-PW-100",
        negative_g=None,  # none was published
        pair=(0.665, "Measured on the model's nozzles", "true"),
        engine_source="Lockheed Martin product card: 35,000 lbf class with afterburner, each; both together here. Dry thrust of 26,000 lbf each: estimate",
        taxi_steer="45 deg, estimated = true: as the F-15C",
        start=(0.25, 9.0, 0.20, 20.0,
               "No published figures: estimated from the F-15C"),
        thrust=(6000.0, 231300.0, 311400.0), spool=(1.8, 0.8, 1.1, 0.30), tsfc=(2.2e-5, 5.4e-5, 0.32),
        dry=[(0, 1.0), (0.3, 0.95), (0.7, 0.99), (0.9, 1.02), (1.2, 1.03), (1.6, 1.22), (2.0, 1.20), (2.5, 0.9)],
        ab=[(0, 1.0), (0.3, 0.98), (0.7, 1.28), (0.9, 1.38), (1.2, 1.38), (1.6, 1.70), (2.0, 1.80), (2.5, 1.20)],
        vectoring=dict(limit=20.0, arm=5.75, rate=40.0, fade=(9000.0, 20000.0),
                       source="Pratt & Whitney: up to 20 degrees up or down, by the flight computer. Arm: measured on the model. Rate and the air pressures between which it fades: estimates"),
        trim=-9.5, g=(9.0, -3.0), aoa=27.5, roll=220.0, alpha_gains=(0.0, 1.8, 0.8), full_g=16500.0,
        wheels=((5.28, 2.05), (-0.80, 1.62, 2.05)), load=19659.0,
        vne=411.5, mach_limit=2.05,
        targets=(405.0, 590.0, 315.0, 59.0, 330.0, 64.0),
        target_source="Mach 2 at height: USAF, Mach 2 class. 62,000 ft/min: often printed, not official. Speed at sea level, rotation and take-off roll: estimates. Stall: the lift above at the limit of 27.5 degrees",
    )
    return j


def lightning():
    lift = [(0, 0.0), (5, 0.375), (10, 0.76), (15, 1.08), (20, 1.30), (25, 1.42), (30, 1.48), (35, 1.51), (40, 1.46), (50, 1.28), (60, 1.03), (75, 0.55), (90, 0.0)]
    k = 0.135
    j = eagle()
    j.update(
        id="f35a", name="F-35A Lightning II",
        sources=[
            "Lockheed Martin F-35A product card FG15-1280: size, wing area 460 sq ft, fuel 18,250 lb, 9 g, Mach 1.6, thrust",
            "Lockheed Martin F-35 variants page: 29,300 lb empty",
            "Aerodynamic curves and inertias: estimates, see tools/aero/twin_jets.py",
        ],
        empty=13290.0, fuel=8278.0, stores=400.0,
        inertia=scaled(hornet()["inertia"], 17829 / 14363, 10.7 / 11.43, 15.7 / 17.07), ixz=-1000 * SLUG_FT2,
        ref_mass=17829.0, mass_source="Weights: Lockheed Martin. Inertia: scaled from the F/A-18's by mass and size",
        area=42.7, span=10.7, chord=4.47,
        cl=around(lift), cd_sep=separation(lift, k, {0: 0, 5: 0, 10: 0.0, 15: 0.12, 20: 0.50, 25: 0.9}),
        cd0=[(0, 0.0200), (0.7, 0.0204), (0.85, 0.0230), (0.95, 0.0380), (1.05, 0.0560), (1.2, 0.0560), (1.5, 0.0490), (1.6, 0.0480), (1.8, 0.0520), (2.0, 0.0560)],
        k=[(0, k), (0.8, 0.142), (1.05, 0.18), (1.4, 0.27), (2.0, 0.36)],
        mach_cl=[(0, 1.0), (0.85, 1.07), (1.05, 1.03), (1.4, 0.88), (2.0, 0.68)],
        cm=[(-180, 0.0), (-90, 0.8), (-20, 0.10), (0, 0.010), (10, -0.030), (20, -0.100), (30, -0.220), (40, -0.420), (60, -0.780), (90, -0.950), (135, -0.5), (180, 0.0)],
        # Large tails for the wing: a fifth stronger than the F-15's when the wing flies.
        up=[(-20, 0.34), (0, 0.35), (20, 0.32), (30, 0.26), (45, 0.16), (60, 0.10), (90, 0.05)],
        down=[(-20, -0.19), (0, -0.20), (20, -0.20), (30, -0.19), (45, -0.17), (60, -0.13), (90, -0.06)],
        cl_lef=0.10, cl_flap=0.32,
        # Canted fins and a wide body: it keeps pointing into the wind when slow.
        cnb=[(-20, 0.13), (0, 0.14), (15, 0.12), (25, 0.08), (30, 0.05), (35, 0.03), (45, 0.02), (60, 0.0), (90, 0.0)],
        cnr=[(-20, -0.38), (0, -0.38), (30, -0.48), (60, -0.40), (90, -0.20)],
        gains=(0.04, 0.038, 0.35), roll_gains=(0.15, 0.6, 0.3),
        surfaces=(25, 25, 30, 30, 30),
        drags=(0.055, 0.032, 0.035, 0.60),
        count=1, engine="Pratt & Whitney F135-PW-100",
        negative_g=None,  # none was published
        engine_source="Lockheed Martin product card: 25,000 lbf dry and 40,000 lbf with afterburner",
        taxi_steer="45 deg, estimated = true: as the F-15C",
        start=(0.25, 9.0, 0.20, 22.0,
               "No published figures: estimated from the F-16C"),
        thrust=(3800.0, 111200.0, 177900.0), spool=(2.0, 0.9, 1.3, 0.35), tsfc=(2.3e-5, 5.4e-5, 0.20),
        dry=[(0, 1.0), (0.3, 0.94), (0.7, 0.96), (0.9, 0.98), (1.2, 1.04), (1.6, 1.02), (2.0, 0.70)],
        ab=[(0, 1.0), (0.3, 0.96), (0.7, 1.06), (0.9, 1.12), (1.2, 1.40), (1.6, 1.90), (2.0, 1.20)],
        trim=-16.0, g=(9.0, -3.0), aoa=27.5, roll=220.0, alpha_gains=(0.0, 1.6, 0.8), full_g=17800.0,
        wheels=((5.15, 1.95), (-0.75, 1.72, 1.95)), load=13290.0,
        vne=360.0, mach_limit=1.6,
        targets=(360.0, 472.0, 203.0, 69.0, 480.0, 74.0),
        target_source="Mach 1.6: Lockheed Martin. 700 knots at sea level: Edwards AFB, F-35 pushes the envelope (2012). 40,000 ft/min: often printed, not official. Rotation and take-off roll: estimates. Stall: the lift above at the limit of 27.5 degrees",
    )
    return j


def altair():
    """Fictional. What differs from the F-15C, and why."""
    j = eagle()
    # Empty weight, item by item, kg.
    changes = [
        ("two F119-class engines for two F100s, 1,770 kg for 1,467 kg each", 606),
        ("no gun, drum or feed", -240),
        ("no radar", -225),
        ("no pylons, launchers or wiring for them", -300),
        ("canards, their actuators and a stronger intake shoulder", 420),
        ("nozzles that swing every way", 300),
        ("titanium and steel skin on nose, intakes, edges and tail", 700),
        ("intakes with longer ramps", 180),
        ("test instruments, and ballast in the nose against the heavier engines", 350),
    ]
    empty = j["empty"] + sum(kg for _, kg in changes)
    half = empty + 0.5 * j["fuel"]
    j.update(
        id="xf15", name="XF-15 Altair", free_flight_only=True,
        sources=[
            "Fictional aircraft. It never existed, and no figure here was measured on one",
            "Airframe: the F-15C of this game (NASA CR-186019 and estimates) without gun, radar and weapon mounts",
            "Idea of the canards and nozzles: NASA fact sheet on the F-15 ACTIVE (NF-15B 837)",
        ],
        empty=float(empty), stores=0.0,
        inertia=scaled(j["inertia"], half / 20412, 1.0, 1.0),
        ref_mass=float(half),
        mass_source="Estimate. F-15C 12,700 kg, then: " + "; ".join(f"{what} {kg:+,} kg" for what, kg in changes) + ". Inertia: the F-15C's, scaled by mass",
        # Pylons and missiles off, canards on: the same below Mach 0.9, a little
        # more in the drag rise. Beyond 2.5 the curve goes on falling as before.
        cd0=[(0, 0.0198), (0.7, 0.0201), (0.85, 0.0223), (0.95, 0.0338), (1.05, 0.0450), (1.2, 0.0460), (1.5, 0.0408), (1.8, 0.0372), (2.2, 0.0341), (2.5, 0.0326), (2.8, 0.0314), (3.2, 0.0302)],
        k=[(0, 0.130), (0.8, 0.135), (1.05, 0.21), (1.4, 0.28), (2.0, 0.36), (2.5, 0.42), (3.2, 0.50)],
        mach_cl=[(0, 1.0), (0.85, 1.07), (1.05, 1.03), (1.4, 0.88), (2.0, 0.68), (2.5, 0.56), (3.2, 0.45)],
        canards=dict(area=8.22, arm=3.34, lateral=2.55, dihedral=20.0,
                     cl=[(-180, 0.0), (-90, 0.0), (-50, -0.75), (-35, -0.95), (-25, -0.95), (-15, -0.72), (0, 0.0), (15, 0.72), (25, 0.95), (35, 0.95), (50, 0.75), (90, 0.0), (180, 0.0)],
                     k=0.20, up=15.0, down=35.0, rate=60.0, follow=1.0, mix=(15.0, 8.0, 8.0),
                     source="Size, raised tips and travel: NASA F-15 ACTIVE, whose canards were F/A-18 tailplanes (88 sq ft together). Place: measured on the model. Lift: a swept wing of aspect ratio 2.4, estimate. Rate and mixing: estimates"),
        count=2, engine="2 × F119-class turbofan",
        negative_g=None,  # none was published
        pair=(0.675, "Measured on the model's nozzles", "true"),
        engine_source="Fictional installation. Thrust as the F-22A here: 35,000 lbf class with afterburner, each, and an estimated 26,000 lbf dry; both together here",
        taxi_steer="45 deg, estimated = true: as the F-15C",
        start=(0.25, 9.0, 0.20, 20.0,
               "Estimated: as the F-22A"),
        thrust=(6000.0, 231300.0, 311400.0), spool=(1.8, 0.8, 1.1, 0.30), tsfc=(2.2e-5, 5.4e-5, 0.32),
        # Up to Mach 1.6 as in the F-22A. Beyond, that jet's fixed intakes choke
        # its engines; these have the F-15's moving ramps, so the thrust goes on
        # growing as the F-15C's does here: at Mach 2.5 to 1.25 times that jet's,
        # though the engines are 1.47 times as strong at rest, because the
        # intakes can only be widened so far. The compressor's
        # inlet passes 250 C near Mach 2.7, where the control system cuts back.
        dry=[(0, 1.0), (0.3, 0.95), (0.7, 0.99), (0.9, 1.02), (1.2, 1.03), (1.6, 1.22), (2.0, 1.25), (2.5, 1.15), (2.8, 0.95), (3.2, 0.45)],
        ab=[(0, 1.0), (0.3, 0.98), (0.7, 1.28), (0.9, 1.38), (1.2, 1.55), (1.6, 2.10), (2.0, 2.90), (2.5, 3.90), (2.8, 3.70), (3.2, 1.80)],
        # What the F-15C's engines meet at its published best, Mach 2.5 at 12 km,
        # is 290 kPa. The bigger engine is taken to be built for a little less.
        face=250000.0,
        vectoring=dict(limit=20.0, arm=5.7, rate=60.0, fade=(9000.0, 40000.0), every_way=(0.8, 0.7),
                       source="NASA F-15 ACTIVE: round nozzles, up to 20 degrees in any direction. Arm to the pivot: measured on the model. Rate, shares and the air pressures between which it fades: estimates"),
        g=(9.0, -3.0), aoa=35.0, trim=-9.0, roll=280.0, roll_fade=(22.0, 42.0),
        gains=(0.06, 0.05, 0.34), alpha_gains=(0.0, 1.8, 0.8), roll_gains=(0.30, 0.50, 0.55),
        full_g=17800.0, load=float(empty),
        vne=480.0, mach_limit=2.7,
        targets=(469.0, 747.0, 422.0, 57.4, 228.0, 60.0),
        target_source="No target was set: these are the figures that this fictional jet was measured at in the game, kept so that a change is noticed",
    )
    return j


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


def start(crank_n2, crank_s, light_off_n2, run_up_s, source):
    return f"""        start: StartSpec(
            crank_n2: {crank_n2},
            crank_s: {crank_s},
            light_off_n2: {light_off_n2},
            run_up_s: {run_up_s},
            starter_ceiling_m: 6100.0,
            source: "{source}",
            estimated: true,
        ),
"""


def tejas():
    # A slender delta: a shallow slope, and lift from vortices up to a high angle.
    lift = [(0, 0.0), (5, 0.21), (10, 0.44), (15, 0.68), (20, 0.91), (25, 1.11), (30, 1.25), (35, 1.31), (40, 1.27), (50, 1.10), (60, 0.88), (75, 0.45), (90, 0.0)]
    k = 0.205
    j = hornet()
    j.update(
        id="tejas", name="Tejas Mk 1",
        sources=[
            "Department of Defence Production, Government of India, LCA Tejas product page: length, span, height, 13,500 kg at most, 85 kN, +8 and -3.5 g, Mach 1.6, 50,000 ft",
            "ADA brochure as quoted second hand: 6,560 kg empty. Wing area 38.4 m2, internal fuel 2,458 kg and dry thrust 53.9 kN: common published figures",
            "ADA programme director, SP's MAI, January 2014: designed for an angle of attack of 24 degrees",
            "Aerodynamic curves and inertias: estimates, see tools/aero/twin_jets.py",
        ],
        empty=6560.0, fuel=2458.0, stores=250.0,
        inertia=scaled(hornet()["inertia"], 8040 / 14363, 8.2 / 11.43, 13.2 / 17.07), ixz=-300 * SLUG_FT2,
        ref_mass=8040.0, mass_source="Weights: see the sources above. Inertia: scaled from the F/A-18's by mass and size",
        mass_estimated="true",
        area=38.4, span=8.2, chord=5.3, elevons=True,
        cl=around(lift), cd_sep=separation(lift, k, {0: 0, 5: 0, 10: 0.0, 15: 0.15, 20: 0.45, 25: 0.8}),
        cd0=[(0, 0.0180), (0.7, 0.0183), (0.85, 0.0200), (0.95, 0.0275), (1.05, 0.0370), (1.2, 0.0370), (1.5, 0.0338), (1.6, 0.0338), (1.8, 0.0400), (2.0, 0.0450)],
        k=[(0, k), (0.8, 0.21), (1.05, 0.25), (1.4, 0.33), (2.0, 0.44)],
        mach_cl=[(0, 1.0), (0.85, 1.07), (1.05, 1.05), (1.4, 0.92), (2.0, 0.74)],
        # Said to be unstable when slow. Close to neutral here, held by the computer.
        cm=[(-180, 0.0), (-90, 0.7), (-20, 0.02), (0, 0.004), (10, 0.004), (20, -0.012), (30, -0.070), (40, -0.170), (60, -0.380), (90, -0.650), (135, -0.4), (180, 0.0)],
        # Elevons sit close behind the centre of gravity: less grip than a tail.
        up=[(-20, 0.17), (0, 0.18), (20, 0.17), (30, 0.145), (45, 0.10), (60, 0.07), (90, 0.03)],
        down=[(-20, -0.15), (0, -0.16), (20, -0.16), (30, -0.14), (45, -0.11), (60, -0.08), (90, -0.04)],
        mach_cm=[(0, 0.0), (0.85, 0.0), (1.15, -0.055), (2.0, -0.07)],
        cl_lef=0.08, cl_flap=0.0, cl_de=0.55,
        cm_q=[(-20, -1.3), (0, -1.2), (30, -1.5), (90, -1.0)], cm_adot=-0.4,
        cy_beta=-0.65, cy_dr=0.14,
        clb=[(-20, 0.03), (0, -0.04), (10, -0.10), (20, -0.15), (30, -0.12), (45, -0.06), (90, -0.04)],
        clp=[(-20, -0.22), (0, -0.23), (20, -0.20), (30, -0.15), (45, -0.11), (90, -0.10)],
        clr=[(-20, -0.05), (0, 0.06), (20, 0.18), (40, 0.14), (90, 0.0)],
        cl_da=0.095, cl_dr=0.006,
        cnb=[(-20, 0.11), (0, 0.12), (15, 0.10), (25, 0.06), (30, 0.02), (35, -0.02), (45, -0.02), (60, 0.0), (90, 0.0)],
        cnp=[(0, -0.02), (30, 0.03), (60, 0.0), (90, 0.0)],
        cnr=[(-20, -0.32), (0, -0.32), (30, -0.38), (60, -0.22), (90, -0.12)],
        cn_da=-0.008, cn_dr=-0.085,
        drags=(0.050, 0.030, 0.0, 0.60),
        surfaces=(25, 25, 25, 25, 45),
        count=1, engine="General Electric F404-GE-IN20",
        negative_g=None,  # none was published
        engine_source="85 kN with afterburner: Department of Defence Production. 53.9 kN dry: common published figure",
        taxi_steer="45 deg, estimated = true: as the F-15C",
        start=(0.22, 10.0, 0.10, 26.0,
               "No published figures: estimated from the F/A-18C's engine of the same family"),
        thrust=(1400.0, 53900.0, 85000.0), spool=(1.7, 0.8, 1.1, 0.3), tsfc=(2.3e-5, 5.0e-5, 0.085),
        dry=[(0, 1.0), (0.3, 0.93), (0.7, 0.98), (0.85, 1.0), (1.1, 1.0), (1.2, 1.0), (1.6, 0.95), (2.0, 0.6)],
        ab=[(0, 1.0), (0.3, 0.94), (0.7, 0.99), (0.85, 1.04), (0.95, 1.12), (1.1, 1.40), (1.2, 1.60), (1.4, 2.08), (1.6, 2.50), (1.8, 1.50), (2.0, 0.90)],
        g=(8.0, -3.5), aoa=24.0, trim=-9.0, roll=220.0, gains=(0.050, 0.080, 0.40), roll_gains=(0.24, 0.35, 0.25),
        lag=0.04, rates=(60.0, 60.0, 60.0, 25.0), full_g=17700.0, alpha_gains=(0.25, 1.5, 0.7),
        wheels=((3.81, 1.62), (-0.54, 1.08, 1.62)), load=8600.0,
        vne=350.0, mach_limit=1.6,
        targets=(345.0, 472.0, 170.0, 54.5, 420.0, 70.0),
        target_source="Mach 1.6: Department of Defence Production. Speed at sea level, climb, rotation and take-off roll: estimates, no official figure was found. Stall: the lift above at the limit of 24 degrees",
    )
    return j


def pair(j):
    if j.get("count", 2) != 2:
        return ""
    p = j["pair"]
    return f"""        pair: Some(PairSpec(
            lateral_m: {p[0]},
            source: "{p[1]}",
            estimated: {p[2]},
        )),
"""


def vectoring(v):
    if v is None:
        return ""
    return f"""        vectoring: Some(VectoringSpec(
            max_deg: {v['limit']},
            arm_m: {v['arm']},
            rate_deg_s: {v['rate']},
            full_below_pa: {v['fade'][0]},
            none_above_pa: {v['fade'][1]},
            source: "{v['source']}",
            estimated: true,
{every_way(v.get('every_way'))}        )),
"""


def negative_g(n):
    if n is None:
        return ""
    return f"""        negative_g: Some(NegativeGSpec(
            afterburner_s: {n[0]},
            dry_s: {n[0]},
            refill_s: {n[0]},
            source: "{n[1]}",
            estimated: true,
        )),
"""


def every_way(e):
    if e is None:
        return ""
    return f"""            every_way: Some(EveryWay(
                yaw_share: {e[0]},
                roll_share: {e[1]},
            )),
"""


def canards(c):
    if c is None:
        return ""
    return f"""        canards: Some(CanardSpec(
            area_m2: {c['area']},
            arm_m: {c['arm']},
            lateral_m: {c['lateral']},
            dihedral_deg: {c['dihedral']},
            cl_deg: {table(c['cl'], 12)},
            k_induced: {c['k']},
            max_up_deg: {c['up']},
            max_down_deg: {c['down']},
            rate_deg_s: {c['rate']},
            follow_wind: {c['follow']},
            pitch_deg: {c['mix'][0]},
            roll_deg: {c['mix'][1]},
            yaw_deg: {c['mix'][2]},
            source: "{c['source']}",
            estimated: true,
        )),
"""


def roll_fade(f):
    return "" if f is None else f"        roll_fade_deg: ({f[0]}, {f[1]}),\n"


LAND_LEGS = """        // Land jets are designed for 10 ft/s (3 m/s) at landing weight (MIL-A-8862). What a leg bears beyond it is
        // an estimate.
        leg_breaks_mps: 5.5,"""
DECK_LEGS = """        // Built for decks: 24 ft/s (7.3 m/s) is the usual design figure of carrier jets. What a leg bears beyond
        // it is an estimate.
        leg_breaks_mps: 7.5,"""
HOLDS_NOSE = """        // "Naturally a pitch-rate-command system": D. Canin, Lockheed Martin, in
        // Avionics Magazine, December 2012. A centred stick then asks for none.
        hands_off: HoldsNose,
"""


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
{"    free_flight_only: true," + chr(10) if j.get('free_flight_only') else ""}    mass: MassSpec(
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
{"        elevons: true," + chr(10) if j.get("elevons") else ""}{canards(j.get('canards'))}    ),
    engine: EngineSpec(
        name: "{j['engine']}",
        source: "{j['engine_source']}",
        count: {j.get('count', 2)},
{pair(j)}        idle_thrust_sl_n: {j['thrust'][0]},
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
        // {'One engine' if j.get('count') == 1 else 'Two engines'} of this size, estimated from the F-16's.
        angular_momentum_kg_m2_s: {j['thrust'][2] / 129400.0 * 216.9:.1f},
        mach_dry_table: {t['dry']},
        mach_ab_table: {t['ab']},
{"        max_face_pressure_pa: Some(" + str(j['face']) + ")," + chr(10) if 'face' in j else ""}{vectoring(j.get('vectoring'))}{negative_g(j['negative_g'])}{start(*j['start'])}    ),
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
{roll_fade(j.get('roll_fade'))}{HOLDS_NOSE if j['id'] == 'f35a' else ''}    ),
    gear: GearSpec(
        // {j['wheel_source']}
        nose: {strut("gear_nose", nose[0], 0.0, nose[1], 0.38, nose_k, nose_k * 0.19, True)},
        main_l: {main("L", -my)},
        main_r: {main("R", my)},
        cycle_time_s: 6.0,
        max_steer_rad: 0.5585,
        taxi_steer_rad: Some(0.7854), // {j['taxi_steer']}
{DECK_LEGS if j['id'] == 'fa18c' else LAND_LEGS}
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
    os.makedirs(f"data/aircraft/{j['id']}", exist_ok=True)
    with open(f"data/aircraft/{j['id']}/aircraft.ron", "w") as f:
        f.write(out)


write(hornet())
write(eagle())
write(raptor())
write(lightning())
write(altair())
write(tejas())
