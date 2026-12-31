#!/usr/bin/env python3
"""Builds the exterior of the XF-15 Altair, a fictional experimental F-15.

    blender -b --python tools/blender/altair_external.py -- \
        --input assets/raw/f15c/mgg8/source/unpacked.glb \
        --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir assets/prepared/xf15

The airframe is the F-15C's, from the same CC0 model by mgg8 and with the
helpers of `twin_jets_external.py`, but without gun, pylons and missile rails.
Canards, their shoulders, the two round nozzles that swing every way, the
fittings and the lettering on the canopy rail are made here. The idea of canards
and nozzles is NASA's F-15 ACTIVE; shapes and places are this game's own.

Frame: +X port, +Y up, +Z forward, metres, origin at the sim's CG. Positions
are in the source's frame, whose ground is y = 0, unless a name says CG.
"""

from __future__ import annotations

import argparse
import copy
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector  # noqa: E402

import airframe_kit as ak  # noqa: E402
import f16c_external as fx  # noqa: E402
import stealth_jets_detail as dt  # noqa: E402
import twin_jets_external as tj  # noqa: E402
from airframe_kit import Soup  # noqa: E402
from f16c_external import MID, MIRROR, SIX, V, at, bx, frame_x, frame_y, frame_z, lathe, log, merge, sheet, tb, unit  # noqa: E402
from twin_jets_external import SIDES, TWO, both, mir  # noqa: E402


# --- Canards: the size and raised tips of the F-15 ACTIVE's, which were F/A-18
# tailplanes. Root edge on the intake's shoulder, just above its corner.
CANARD_ROOT = V(1.62, 2.60, 3.42)  # front of the root chord
CANARD_CHORDS = (2.52, 1.10)
CANARD_SPAN = 2.27  # along the surface, from root to tip
CANARD_SWEEP = 46.0  # of the leading edge
CANARD_RAISED = 20.0
CANARD_AXIS = 0.46  # hinge, share of the root chord
CANARD_THICK = (0.045, 0.030)  # share of the chord at root and tip

# --- Nozzles: they swing about a point inside a round collar.
SWING_Z = -7.10
SWING_R = 0.640  # of the ball that turns in the collar
LIP_Z = -8.52
PETALS = 15

tj.JETS["xf15"] = dict(copy.deepcopy(tj.JETS["f15c"]), high_tris=math.inf, nozzles=[V(0.675, 2.28, LIP_Z), V(-0.675, 2.28, LIP_Z)])


# --------------------------------------------------------------------------
# Airframe
# --------------------------------------------------------------------------
def airframe(j):
    m = j.m
    fus = j.pick("boom_1", (0, 2.15, 1.21))
    spine = j.pick("boom_1", (0, 2.95, -2.22))
    boom, boom_r = both(j, "boom_1", (1.70, 2.46, -6.49))
    cheek, cheek_r = both(j, "boom_1", (1.17, 2.10, 1.08))
    wing, wing_r = both(j, "aileron", (3.72, 2.56, -2.30))
    fin, fin_r = both(j, "fin_1", (1.70, 4.14, -6.95))
    pod, pod_r = both(j, "fin_1", (1.70, 5.57, -7.73))
    hi = [fus, spine, boom, boom_r, cheek, cheek_r, wing, wing_r, fin, fin_r, pod, pod_r]
    field = m.field = m.field_lazy = ak.NormalField(Soup.join(hi))
    lo = dict(fus=ak.decimate(fus.p, 11500), spine=ak.decimate(spine.p, 2300))
    for k, s, n in (("boom", boom, 1300), ("cheek", cheek, 448), ("wing", wing, 2100), ("fin", fin, 900), ("pod", pod, 260)):
        lo[k] = ak.decimate(s.p, n)
        if k == "fin":
            lo[k] = tj.rooted(lo[k], 0.05)
        lo[k + "_r"] = mir(lo[k])
    tj.trees(j, list(lo.values()))
    blockers = ak.bvh_of(np.concatenate(list(lo.values())))
    j.uncut = lo["fus"].copy()
    tj.add_shells(j, [(fus.p, ("fus",), 90), (spine.p, ("fus",), 20), (wing.p, ("wing",), 22), (wing_r.p, ("wing",), 22), (fin.p, ("fin",), 12), (fin_r.p, ("fin",), 12),
                      (boom.p, ("fus",), 14), (boom_r.p, ("fus",), 14), (cheek.p, ("fus",), 14), (cheek_r.p, ("fus",), 14)])
    tj.cut_bays(j, lo)
    lo["fus"] = tj.cut_cockpit(j, lo["fus"])
    lo["spine"] = tj.cut_top(j, lo["spine"])
    # The source closes its body with one flat wall across both engines, inside
    # the nozzles. Behind it lie the burner and the turbine, so each gets a hole.
    for sx in (1, -1):
        e = j.at((sx * 0.675, 2.28, -7.0))
        sides = [(e + V(math.cos(t), math.sin(t), 0) * 0.52, V(-math.cos(t), -math.sin(t), 0)) for t in np.linspace(0, 2 * math.pi, 14, endpoint=False)]
        lo["fus"], wall = ak.carve(lo["fus"], [(e, V(0, 0, -1)), *sides], lambda c, n: n[2] < -0.7)
        log(f"hole in the aft wall: {len(wall)} triangles")
    solids = [(lo["fus"], "fus", field, SIX, 1.0), (lo["spine"], "fus", field, SIX, 1.0)]
    for k, mat, axes in (("boom", "fus", SIX), ("cheek", "fus", SIX), ("wing", "wing", TWO), ("fin", "fin", SIDES), ("pod", "fin", SIDES)):
        solids += [(lo[k], mat, field, axes, 1.0), (lo[k + "_r"], mat, field, axes, 1.0)]
    tj.finish_body(j, solids, blockers)

    parts = [tj.flap_node(j, "flap", [j.pick("aileron", (2.86, 2.55, -5.09))], 300, "wing"),
             tj.flap_node(j, "flaperon", [j.pick("aileron", (4.86, 2.51, -5.34))], 300, "wing"),
             tj.flap_node(j, "rudder", [j.pick("fin_1", (1.70, 3.67, -7.99))], 300, "fin", 1, SIDES),
             tj.tailplane(j, [j.pick("aileron", (3.62, 2.19, -8.40)), j.pick("aileron", (2.37, 2.20, -7.87))], 900, V(1.86, 2.18, -8.02))]
    for p, mat, n in zip(parts, ("wing", "wing", "fin", "stab"), (4, 4, 4, 12)):
        tj.add_shells(j, [(p, (mat,), n), (mir(p), (mat,), n)])
    for sx in (1, -1):
        m.skin("fuselage", j.pick("intake_1", (sx * 1.17, 2.10, 2.08)).p, "duct", None, SIX, density=0.4, lod=MID)
    # Aerials behind the canopy and under the tail; the one under the nose
    # belonged to the radar warning set.
    for c in ((0, 3.30, 1.01), (0, 1.43, -4.97)):
        m.skin("fuselage", ak.decimate(j.pick("iff_ventral", c).p, 120), "antenna", None, SIDES, density=0.8, lod=MID)


# --------------------------------------------------------------------------
# Canards
# --------------------------------------------------------------------------
def foil(t):
    """Half thickness of the section at share `t` of the chord, largest 0.5."""
    return 0.5 * (math.sin(math.pi / 2 * (t / 0.40) ** 0.5) if t < 0.40 else 1.0 - ((t - 0.40) / 0.60) ** 1.35)


def canards(j):
    """One movable surface on each intake shoulder, all of it turning."""
    m = j.m
    up = math.radians(CANARD_RAISED)
    out, normal = V(math.cos(up), math.sin(up), 0), V(-math.sin(up), math.cos(up), 0)
    root = j.at(CANARD_ROOT)
    c0, c1 = CANARD_CHORDS
    tan = math.tan(math.radians(CANARD_SWEEP))
    ts = [0.0, 0.006, 0.02, 0.05, 0.10, 0.18, 0.28, 0.40, 0.54, 0.68, 0.82, 0.93, 1.0]
    spans = [0.0, 0.04, 0.18, 0.36, 0.54, 0.72, 0.88, 0.96, 0.985, 1.0]
    upper, lower = [], []
    for s in spans:
        c = c0 + (c1 - c0) * s
        thick = c * (CANARD_THICK[0] + (CANARD_THICK[1] - CANARD_THICK[0]) * s)
        # The tip is rounded off in plan and in thickness.
        round_off = math.sqrt(max(1 - max((s - 0.94) / 0.06, 0.0) ** 2, 0.0))
        front = root + out * (s * CANARD_SPAN) - V(0, 0, 1) * (s * CANARD_SPAN * tan + (1 - round_off) * 0.10)
        c = c - (1 - round_off) * 0.13
        rows = [[front - V(0, 0, 1) * (c * t) + normal * (side * max(thick * foil(t) * max(round_off, 0.08), 0.0015 if t < 1 else 0.001)) for t in ts] for side in (1, -1)]
        upper.append(rows[0])
        lower.append(rows[1])
    far = np.mean([r[5] for r in upper], axis=0)
    skin = [sheet(upper, "stab", 40).facing((far + normal * 9) * 1000), sheet(lower, "stab", 40).facing((far - normal * 9) * 1000)]
    # Front and back edges, root and tip close the solid.
    rims = []
    for k, look in ((0, V(0, 0, 9)), (-1, V(0, 0, -9))):
        rims.append(sheet([[r[k] for r in upper], [r[k] for r in lower]], "stab").facing((far + look) * 1000))
    for k, look in ((0, -9), (-1, 9)):
        rims.append(sheet([upper[k], lower[k]], "stab").facing((far + out * look) * 1000))
    p = np.concatenate([np.array(q.p) for q in (*skin, *rims)]) / 1000
    hinge = root - V(0, 0, 1) * (c0 * CANARD_AXIS)
    j.canard = dict(hinge=hinge, out=out, normal=normal, root=root)
    m.node("canard_L", "root", frame_x(hinge, out, normal))
    m.skin("canard_L", p, "stab", None, [normal, -normal], density=1.0, lod=(0.45, 0.16, 0), deg=40, edges=False)
    shaft = tb([hinge - out * 0.16, hinge + out * 0.03], 0.062, 16, "steel")
    disc = lathe([(0.0005, 0.0), (0.21, 0.0), (0.24, -0.012), (0.24, -0.05), (0.0005, -0.05)], 28, "stab", frame_z(hinge - out * 0.004, -out, V(0, 0, 1)))
    m.part("canard_L", merge(shaft, disc), 0.7, MID)
    # Area and lever arm for tools/aero/twin_jets.py.
    flat = []
    for s in np.linspace(0, 1, 41):
        c = c0 + (c1 - c0) * s
        flat.append((c, CANARD_ROOT[2] - s * CANARD_SPAN * tan - 0.25 * c - j.cg[2], root[0] + out[0] * s * CANARD_SPAN))
    c, z, x = np.array(flat).T
    log(f"canard: {2 * np.trapezoid(c, dx=CANARD_SPAN / 40):.2f} m2 for both, quarter chord {np.trapezoid(c * z) / np.trapezoid(c):.2f} m ahead and {np.trapezoid(c * x) / np.trapezoid(c):.2f} m beside the CG")
    shoulder(j)
    m.mirror_nodes(["canard_L"])
    tj.add_shells(j, [(p, ("stab",), 12), (mir(p), ("stab",), 12)])


def shoulder(j):
    """A long blister on the corner of the intake, which holds the bearing."""
    m = j.m
    h = j.canard["hinge"]
    z0, z1 = j.at((0, 0, 3.78))[2], j.at((0, 0, 0.42))[2]
    side = dt.side(j, 1, 3.0)
    rows = []
    for t in np.linspace(0, 1, 23):
        z = z0 + (z1 - z0) * t
        k = min(math.sin(math.pi * min(t / 0.36, 1.0) / 2) ** 0.75, math.cos(math.pi / 2 * max((t - 0.62) / 0.38, 0.0)) ** 0.85)
        row = []
        for a in np.linspace(-1, 1, 11):
            # From under the corner, round it and up onto the shoulder.
            y = h[1] - 0.03 + a * 0.20 * (0.30 + 0.70 * k)
            try:
                p, _ = side(z, y)
            except LookupError:
                p = V(h[0] - 0.12, y, z)
            bulge = math.cos(a * math.pi / 2) ** 0.75 if abs(a) < 1 else 0.0
            # Flat where the canard's root turns against it.
            reach = max(h[0] - 0.012 - p[0], 0.0)
            row.append(V(p[0] - 0.012 + (reach + 0.012) * bulge * k, y, z))
        rows.append(row)
    p = np.array(sheet(rows, "fus", 60).facing(V(9, h[1], h[2]) * 1000).p) / 1000
    q = m.skin("fuselage", p, "fus", None, [(1, 0, 0), (0, 1, 0)], density=1.0, lod=(0.45, 0.16, 0), deg=60)
    m.copy(q, "fuselage", MIRROR)


# --------------------------------------------------------------------------
# Nozzles
# --------------------------------------------------------------------------
def nozzles(j):
    """A fixed collar with the hot section, and a ball and fifteen petals that
    swing in it, on a node of their own."""
    m = j.m
    c = j.at((0.675, 2.28, 0))
    o = V(c[0], c[1], 0)
    Z = lambda z: z - j.cg[2]  # noqa: E731
    pivot = V(c[0], c[1], Z(SWING_Z))
    f = at(o)
    # The source's shroud stays as the collar, cut short where the ball begins.
    shroud = j.pick("aces_ii", (0.675, 2.28, -7.18), 384).p
    keep, _ = ak.carve(shroud, [(V(0, 0, pivot[2] - 0.02), V(0, 0, -1))])
    q = m.skin("fuselage", keep, "petal", None, SIX, density=0.7, lod=(0.45, 0.20, 0.0), deg=50)
    m.copy(q, "fuselage", MIRROR)
    near = keep.reshape(-1, 3)
    end = near[near[:, 2] < near[:, 2].min() + 0.03]
    lip = float(np.median(np.hypot(end[:, 0] - c[0], end[:, 1] - c[1])))
    log(f"collar: {len(keep)} triangles, radius {lip:.3f} at its end, ball {SWING_R:.3f}")
    ball = min(SWING_R, lip - 0.012)
    z = pivot[2]
    ring = lathe([(lip - 0.030, z + 0.10), (lip - 0.004, z + 0.04), (lip + 0.006, z - 0.02), (lip + 0.004, z - 0.05), (ball + 0.004, z - 0.055), (ball + 0.004, z + 0.10)], 60, "petal", f)
    q = m.part("fuselage", ring, 0.6, (0.4, 0.15, 0))
    m.copy(q, "fuselage", MIRROR)

    # What one sees inside, ahead of the pivot: it does not swing.
    r = 0.47
    liner = fx.inward(lathe([(r + 0.02, z - 0.02), (r, z + 0.45), (r * 0.97, z + 1.35)], 40, "liner", f), o)
    parts = [liner]
    for k in (0.36, 0.70):
        parts.append(lathe([(r * k - 0.018, z + 0.62), (r * k, z + 0.68), (r * k + 0.018, z + 0.62)], 32, "burner", f))
    for a in np.linspace(0, 2 * math.pi, 12, endpoint=False):
        d = V(math.cos(a), math.sin(a), 0)
        parts.append(tb([o + V(0, 0, z + 0.67) + d * r * 0.22, o + V(0, 0, z + 0.66) + d * r], 0.010, 4, "burner", (False, False)))
    parts.append(lathe([(r, z + 1.33), (0.15, z + 1.33), (0.12, z + 1.10), (0.0005, z + 0.86)], 32, "turbine", f))
    q = m.part("fuselage", merge(*parts), 0.45, MID)
    m.copy(q, "fuselage", MIRROR)

    m.node("nozzle_L", "root", frame_x(pivot, (1, 0, 0)))
    end = Z(LIP_Z)
    turn = np.linspace(0, 2 * math.pi, PETALS * 6 + 1)

    def round_row(radius, zz, tooth=0.0):
        saw = np.abs((turn / (2 * math.pi) * PETALS) % 1 - 0.5) * 2
        return [V(c[0] + radius * math.cos(a), c[1] + radius * math.sin(a), zz + tooth * s) for a, s in zip(turn, saw)]

    # The ball reaches ahead of the pivot, so no gap opens when it swings.
    outer = [round_row(ball * math.cos(b), z + ball * math.sin(b)) for b in np.radians([28, 18, 8, 0, -8, -16])]
    back = z + ball * math.sin(math.radians(-16))
    r0 = ball * math.cos(math.radians(-16))
    outer += [round_row(r0 - 0.012, back - 0.02), round_row(r0 - 0.030, back - 0.34), round_row(0.520, end + 0.42), round_row(0.455, end, 0.075)]
    skin = turned_to(np.array(sheet(outer, "petal", 30).p) / 1000, o)
    m.skin("nozzle_L", skin, "petal", None, SIX, density=0.8, lod=(0.30, 0.10, 0.0), deg=30)
    # Inside: throat, then the flaps that open towards the lip.
    inner = [round_row(0.440, end + 0.004, 0.075), round_row(0.425, end + 0.30), round_row(0.392, end + 0.62), round_row(0.410, end + 0.80), round_row(0.480, z - 0.10), round_row(0.500, z + 0.12)]
    hot = np.array(sheet(inner, "petal_in", 30).p) / 1000
    hot = turned_to(hot, o, inwards=True)
    m.skin("nozzle_L", hot, "petal_in", None, SIX, density=0.7, lod=(0.35, 0.12, 0.0), deg=30)
    rim = np.array(sheet([outer[-1], inner[0]], "petal").p) / 1000
    m.skin("nozzle_L", rim, "petal", None, [(0, 0, -1)], density=0.6, lod=(0.3, 0.0, 0.0), deg=30)
    petals(j, o, z, back, end, ball)
    m.mirror_nodes(["nozzle_L"])
    for sx in (1, -1):
        tj.add_shells(j, [(skin if sx > 0 else mir(skin), ("petal",), 12)])


def turned_to(p, axis_pt, inwards=False):
    """Turns every face away from the line along z through `axis_pt`."""
    n, c = ak.face_normals(p), p.mean(1) - axis_pt
    bad = (n[:, 0] * c[:, 0] + n[:, 1] * c[:, 1] > 0) == inwards
    p = p.copy()
    p[bad] = p[bad][:, ::-1]
    return p


def petals(j, o, z, back, end, ball):
    """Raised petals with seals between them, the links that move them and
    the tiles inside. Only the High model has these."""
    m = j.m
    m.close = True
    pitch = 2 * math.pi / PETALS
    outside, walls, hot, hot_walls, parts = [], [], [], [], []

    def shell(rows, half, lift, sign, tip, faces, rims):
        for i in range(PETALS):
            a = (i + 0.5) * pitch
            grid = []
            for k, (r, zz, w) in enumerate(rows):
                last = tip if k == len(rows) - 1 else 0.0
                grid.append([V(o[0] + (r + sign * lift) * math.cos(a + s * half * w), o[1] + (r + sign * lift) * math.sin(a + s * half * w), zz - last * (1 - abs(s))) for s in (-1, -0.5, 0, 0.5, 1)])
            t = np.array(sheet(grid, "petal").p) / 1000
            t = turned_to(t, o, inwards=sign < 0)
            d = V(math.cos(a), math.sin(a), 0) * sign
            for f, k in zip(*np.nonzero(fx.boundary(t))):
                q, w = t[f, k], t[f, (k + 1) % 3]
                e = d * (lift + 0.004)
                rims.extend([(w, q, q - e), (w, q - e, w - e)])
            faces.append(t)

    h = pitch / 2
    r0 = ball * math.cos(math.radians(-16))
    shell([(r0 - 0.013, back - 0.03, 0.80), (r0 - 0.030, back - 0.32, 0.80)], h, 0.012, 1, 0.045, outside, walls)
    shell([(r0 - 0.036, back - 0.38, 0.80), (0.522, end + 0.42, 0.80), (0.458, end + 0.045, 0.60)], h, 0.010, 1, 0.045, outside, walls)
    for ra, za, rb, zb in ((0.427, end + 0.30, 0.440, end + 0.05), (0.394, end + 0.60, 0.424, end + 0.32), (0.478, z - 0.12, 0.412, end + 0.80)):
        shell([(ra, za, 0.90), (rb, zb, 0.90)], h, 0.004, -1, 0.0, hot, hot_walls)
    m.skin("nozzle_L", np.concatenate(outside), "petal", None, SIX, density=0.8, lod=dt.NONE, deg=25)
    m.skin("nozzle_L", np.concatenate(hot), "petal_in", None, SIX, density=0.6, lod=dt.NONE, deg=25)
    dt.plain(j, m.skin("nozzle_L", np.array(walls), "petal_side", None, SIX, lod=dt.NONE))
    dt.plain(j, m.skin("nozzle_L", np.array(hot_walls), "petal_side", None, SIX, lod=dt.NONE))
    # A hinge pin and a link over every joint.
    for i in range(PETALS):
        a = i * pitch
        d, t = V(math.cos(a), math.sin(a), 0), V(-math.sin(a), math.cos(a), 0)
        q = o + d * (r0 - 0.004) + V(0, 0, back - 0.36)
        parts.append(tb([q - t * 0.045, q + t * 0.045], 0.011, 6, "steel"))
        parts.append(tb([o + d * (r0 + 0.004) + V(0, 0, back - 0.05), o + d * (r0 - 0.006) + V(0, 0, back - 0.33)], 0.008, 5, "steel"))
    # The ring that swings the nozzle, on the ball.
    parts.append(lathe([(ball * 0.985, back + 0.055), (ball * 0.985 + 0.014, back + 0.045), (ball * 0.985 + 0.014, back + 0.015), (ball * 0.975, back + 0.005)], 60, "steel", at(o)))
    dt.small(j, "nozzle_L", *parts)
    # Three actuators from the collar to that ring: they do not turn with it,
    # so they end just inside the collar.
    rods = []
    for a in np.radians([30, 150, 270]):
        d = V(math.cos(a), math.sin(a), 0)
        rods.append(tb([o + d * (ball - 0.05) + V(0, 0, z + 0.10), o + d * (ball - 0.06) + V(0, 0, z + 0.42)], 0.030, 10, "steel"))
    dt.twin(j, [dt.small(j, "fuselage", *rods)])
    m.close = False


# --------------------------------------------------------------------------
# Landing gear, canopy and fittings
# --------------------------------------------------------------------------
def gear(j):
    tj.gear(j)
    nb, mb = j.nose_bay, j.main_bay
    dt.door_detail(j, "gear_door_nose", nb, nb["x0"], nb["x1"], nb["x0"], 3, 0.0)
    dt.bay_detail(j, nb, tj.bay_top(j, nb), sides=1)
    dt.leg_detail(j, "gear_nose", j.d["nose"], True)
    dt.door_detail(j, "gear_door_main_L", mb, mb["x0"], mb["x1"], mb["x0"], 3, 0.0)
    dt.leg_detail(j, "gear_main_L", j.d["main"], False)
    for q in [p for p in j.m.pieces[:] if p.close and p.node.startswith(("gear_main_L", "gear_door_main_L"))]:
        j.m.copy(q, q.node.replace("_L", "_R", 1), MIRROR)
    dt.bay_detail(j, mb, tj.bay_top(j, mb))


def canopy_fittings(j):
    """Seal, hooks, mirrors and handles of the canopy."""
    m = j.m
    glass = np.concatenate([p.p for p in m.pieces if p.glass and p.node == "canopy"])
    dt.canopy_latches(j, glass)
    m.close = True
    front = j.d["canopy_cut"] - j.cg[2]
    parts = []
    tree = ak.bvh_of(j.glass)
    for a in np.radians([50, 90, 130]):
        o, d = V(0, j.at((0, 3.0, 0))[1], front - 0.07), V(math.cos(a), math.sin(a), 0)
        h = tree.ray_cast(Vector(o + d * 2), Vector(-d))[0]
        if h is None:
            continue
        p = np.array(h) - d * 0.075
        parts.append(bx((0, 0, 0), (0.115, 0.045, 0.012), "frame", frame_z(p, V(0, -0.1, -1), V(-d[1], d[0], 0)), 0.004))
        parts.append(tb([np.array(h) - d * 0.03, p], 0.006, 5, "steel"))
    dt.small(j, "canopy", *parts)
    m.close = False


def fittings(j):
    m = j.m
    m.close = True
    t, b = dt.top(j), dt.belly(j)
    Z = lambda z: z - j.cg[2]  # noqa: E731
    Y = lambda y: y - j.cg[1]  # noqa: E731
    port = dt.side(j, 1)

    def tried(what, *args, **kw):
        """Places a fitting; one that misses the skin is named, not hidden."""
        try:
            what(j, *args, **kw)
        except LookupError as e:
            log(f"LEFT OUT: {what.__name__} {[round(a, 2) for a in args if isinstance(a, float)][:4]}: {e}")

    # Air data probes on the nose, and the long one of a test aircraft.
    tried(dt.probe, port, Z(8.35), Y(2.16))
    tried(dt.probe, port, Z(7.60), Y(1.96), 0.09)
    q = np.concatenate([p.p.reshape(-1, 3) for p in m.pieces if p.node == "fuselage" and not p.close and p.mat[0] == "fus"])
    tip = q[q[:, 2].argmax()]
    boom = [tip - V(0, 0, 0.10), tip + V(0, 0, 0.05), tip + V(0, 0, 0.60), tip + V(0, 0, 0.64), tip + V(0, 0, 1.05), tip + V(0, 0, 1.12)]
    parts = [tb(boom, [0.030, 0.026, 0.018, 0.011, 0.009, 0.002], 12, "white")]
    for z, ax in ((0.42, V(1, 0, 0)), (0.52, V(0, 1, 0))):
        # Vanes for the angles of attack and sideslip.
        a = tip + V(0, 0, z)
        parts.append(tb([a, a + ax * 0.075], 0.005, 6, "steel"))
        parts.append(bx(a + ax * 0.085 - V(0, 0, 0.035), (0.004, 0.030, 0.075) if ax[1] else (0.030, 0.004, 0.075), "steel"))
    dt.small(j, "fuselage", *parts)
    # Bleed and bypass doors on top of the intakes, outlets of the coolers.
    tried(dt.vent, t, 0.98, 1.38, Z(2.62), Z(2.20), 9)
    tried(dt.vent, t, 0.98, 1.38, Z(1.10), Z(0.62), 9)
    tried(dt.vent, t, 0.52, 0.72, Z(0.40), Z(0.08), 6)
    tried(dt.vent, b, 0.98, 1.32, Z(2.50), Z(2.18), 7)
    tried(dt.vent, b, 0.14, 0.38, Z(-0.55), Z(-0.90), 6)
    # Refuelling door on the port shoulder.
    tried(dt.hatch, t, 0.56, 0.80, Z(-0.50), Z(-1.22), 1, 3, 0.0, 0.07)
    for sx in (1, -1):
        s = dt.side(j, sx)
        for a, c in ((-1.70, -2.45), (-2.85, -3.55), (-3.90, -4.70)):
            tried(dt.hatch, t, sx * 0.62, sx * 1.12, Z(a), Z(c), 2, 2, 0.0, 0.075)
        for a, c in ((-5.05, -5.55),):
            tried(dt.hatch, t, sx * 0.55, sx * 0.95, Z(a), Z(c), 2, 2, 0.0, 0.075)
        for a, c in ((-2.70, -3.40), (-3.75, -4.55), (-4.90, -5.55)):
            tried(dt.hatch, b, sx * 0.40, sx * 0.92, Z(a), Z(c), 3, 2, 0.0, 0.08)
        tried(dt.hatch, b, sx * 0.30, sx * 0.62, Z(2.75), Z(2.05), 2, 2, 0.0, 0.08)
        # Equipment doors of the nose, where radar and gun drum were.
        for a, c, y0, y1 in ((7.35, 6.75, 2.02, 2.32), (6.60, 5.95, 1.92, 2.24), (5.80, 5.30, 1.80, 2.06), (4.95, 4.45, 1.78, 2.04)):
            tried(dt.hatch, s, Z(a), Z(c), Y(y0), Y(y1), 2, 2, 0.0, 0.07)
        # Intake sides: actuators of the ramps.
        tried(dt.hatch, s, Z(3.10), Z(2.55), Y(1.78), Y(2.08), 2, 2, 0.0, 0.07)
        tried(dt.hatch, s, Z(1.95), Z(1.35), Y(1.78), Y(2.08), 2, 2, 0.0, 0.07)
        for x, z in ((2.45, -1.35), (3.35, -2.30), (4.25, -3.15), (5.10, -4.00)):
            tried(dt.hatch, t, sx * (x - 0.18), sx * (x + 0.18), Z(z), Z(z - 0.36), 2, 1, 0.0, 0.08, "wing")
            tried(dt.hatch, b, sx * (x - 0.18), sx * (x + 0.18), Z(z - 0.15), Z(z - 0.50), 2, 1, 0.0, 0.08, "wing")
    # Drives of flaps and ailerons under the wing.
    for x, z in ((2.35, -4.78), (3.40, -4.78), (4.60, -4.92)):
        dt.twin(j, dt.fairing(j, b, x, Z(z + 0.95), Z(z - 0.02), 0.15, 0.075, cut1=True))
    tried(dt.strip, port, (Z(5.55), Y(2.36)), (Z(4.95), Y(2.36)), 0.050)
    # Static wicks along wings, tails and canards.
    wicks = []
    for x, z in ((5.75, -5.30), (6.05, -5.32), (6.35, -5.34)):
        wicks.append(fx.wick(j.at((x, 2.50, z))))
    dt.twin(j, [dt.small(j, "fuselage", *wicks)])
    m.close = False


# --------------------------------------------------------------------------
# The name under the canopy rail
# --------------------------------------------------------------------------
def name_mark(j):
    """`SORTIE` in letters 5 cm tall under the port canopy rail. The skin has
    about one texel per centimetre, too few for them, so on the High model
    they are thin plates; `altair_paint` puts a speck of the same colour into
    Potato's picture."""
    m = j.m
    m.close = True
    text = bpy.data.curves.new("name", "FONT")
    text.body = "SORTIE"
    text.font = bpy.data.fonts.load(fx.FONT)
    text.space_character = 1.12
    text.resolution_u = 4
    ob = bpy.data.objects.new("name", text)
    bpy.context.collection.objects.link(ob)
    bpy.context.view_layer.update()
    mesh = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
    mesh.calc_loop_triangles()
    v = np.array([q.co[:2] for q in mesh.vertices])
    f = np.array([t.vertices[:] for t in mesh.loop_triangles])
    lo, hi = v.min(0), v.max(0)
    v = (v - (lo + hi) / 2) * NAME_HEIGHT / (hi[1] - lo[1])
    bpy.data.objects.remove(ob)
    z, y = NAME_AT
    # Seen from port the nose is on the left, so the text runs aft.
    flat = [[(z - j.cg[2] - v[k][0], y - j.cg[1] + v[k][1]) for k in t] for t in f]
    p = dt.laid(dt.side(j, 1), flat, 0.003)
    dt.plain(j, m.skin("fuselage", p, "name", None, [(1, 0, 0)], lod=dt.NONE, deg=30))
    m.close = False
    log(f"name: {len(p)} triangles, {np.ptp(v[:, 0]) * 100:.0f} by {NAME_HEIGHT * 100:.0f} cm at x {p[..., 0].mean():.2f}")


# Middle of the word (z, y) in the source's frame and the height of its capitals.
NAME_AT = (4.62, 2.70)
NAME_HEIGHT = 0.05


def lamps(j):
    """As on the F-15C, without the points for weapons."""
    tj.lamps(j)
    for k in [k for k in j.m.nodes if k.startswith(("hardpoint", "gun_muzzle", "countermeasure"))]:
        del j.m.nodes[k]
    for i, sx in enumerate((1, -1)):
        # Flames start at the lip and swing about the pivot with the nozzle.
        c = j.at((sx * 0.675, 2.28, LIP_Z + 0.12))
        for k in ("nozzle_center", "afterburner_plume"):
            j.m.nodes[f"{k}_{i}"].bind = j.m.nodes[f"{k}_{i}"].rest = at(c)


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--input", required=True)
    ap.add_argument("--cockpit", required=True, help="the F-16C's Potato cockpit")
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--liveries", help="folder for the pictures of the other liveries")
    ap.add_argument("--preview", action="store_true", help="half-size textures, few occlusion samples")
    args = ap.parse_args(argv)
    args.jet = "xf15"
    os.makedirs(args.out_dir, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)

    j = tj.Jet("xf15", args.input)
    airframe(j)
    nozzles(j)
    log("airframe cut")
    tj.airbrake(j)
    gear(j)
    tj.hook(j)
    tj.canopy(j, "aces_ii", V(0.385, 2.98, 4.42), None)
    canards(j)
    tj.crew(j, args.cockpit)
    lamps(j)
    canopy_fittings(j)
    fittings(j)
    name_mark(j)
    import altair_paint

    altair_paint.LIVERIES_TO = args.liveries
    tj.save_all(j, args, altair_paint)


if __name__ == "__main__":
    main()
