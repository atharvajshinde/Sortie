#!/usr/bin/env python3
"""Builds the F-15C and F/A-18C exteriors: source GLB in, prepared High and
Potato GLBs out.

    blender -b --python tools/blender/twin_jets_external.py -- --jet f15c \
        --input assets/raw/f15c/mgg8/source/unpacked.glb \
        --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir assets/prepared/f15c

The skin, control surfaces, canopy and nozzles come from the CC0 models by
mgg8. The landing gear, bays, doors, airbrakes, F/A-18C leading-edge flaps and
all textures are made here. The pilot, the inside of the cockpit and the
missiles are the F-16C's, from `f16c_external.py`, whose rig rules and mesh
helpers this script shares.

Frame: +X port, +Y up, +Z forward, metres, origin at the sim's CG. Positions
in `JETS` are in the source's frame, whose ground is y = 0.
"""

from __future__ import annotations

import argparse
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import bmesh  # noqa: E402
import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector  # noqa: E402
from mathutils.kdtree import KDTree  # noqa: E402

import airframe_kit as ak  # noqa: E402
import cockpit_kit as ck  # noqa: E402
import f16c_external as fx  # noqa: E402
import moving_nozzles  # noqa: E402
from airframe_kit import Soup  # noqa: E402
from f16c_external import FINE, MID, MIRROR, SIX, V, at, bx, fan, frame_x, frame_y, frame_z, lathe, log, merge, rot, sheet, shortest, tb, unit  # noqa: E402

TWO = [(0, 1, 0), (0, -1, 0)]
SIDES = [(1, 0, 0), (-1, 0, 0)]

# `cg` puts the main wheels where tools/aero/twin_jets.py has them.
JETS = {
    "f15c": dict(
        cg=V(0, 2.30, -1.42), eye=V(0, 3.30, 4.30),
        canopy_cut=5.52, canopy_hinge=V(0, 3.02, 2.50), canopy_open=28.0,
        airbrake=dict(x=0.36, z0=-1.30, z1=1.15),
        main=dict(pivot=V(1.42, 1.66, -2.15), end=V(1.60, 0.46, -2.19), wheels=[V(1.375, 0.44, -2.19)], radius=0.44, width=0.25, stow=V(0.02, 0.02, 1.0),
                  bay=dict(x0=1.00, x1=1.46, z0=-2.32, z1=-0.52, depth=0.46), brace=V(1.30, 1.66, -1.45)),
        nose=dict(pivot=V(0, 1.66, 3.42), end=V(0, 0.28, 3.13), wheels=[V(0, 0.28, 3.13)], radius=0.28, width=0.17, stow=V(0, 0.03, 1.0),
                  bay=dict(x0=-0.20, x1=0.20, z0=3.20, z1=5.10, depth=0.40), brace=V(0, 1.66, 4.25), doors=1),
        nozzles=[V(0.675, 2.28, -8.37), V(-0.675, 2.28, -8.37)], bore=0.44, duct_front=3.3,
        hook=(V(0, 1.62, -6.60), V(0, 1.80, -8.05)), hook_drop=-32.0,
        tip=None,
    ),
    "fa18c": dict(
        cg=V(0, 2.05, -1.74), eye=V(0, 3.10, 3.10),
        canopy_cut=3.81, canopy_hinge=V(0, 2.78, 1.72), canopy_open=30.0,
        airbrake=dict(x=0.30, z0=-5.70, z1=-4.45),
        main=dict(pivot=V(0.86, 1.48, -2.10), end=V(1.36, 0.42, -2.52), wheels=[V(1.55, 0.37, -2.54)], radius=0.37, width=0.28, stow=V(-0.05, 0.06, -1.0),
                  bay=dict(x0=0.52, x1=1.00, z0=-3.72, z1=-1.95, depth=0.42), brace=V(0.75, 1.50, -2.95)),
        nose=dict(pivot=V(0, 1.50, 3.10), end=V(0, 0.28, 2.97), wheels=[V(0.15, 0.28, 2.97), V(-0.15, 0.28, 2.97)], radius=0.28, width=0.17, stow=V(0, 0.03, 1.0),
                  bay=dict(x0=-0.25, x1=0.25, z0=2.85, z1=4.68, depth=0.36), brace=V(0, 1.50, 2.30), doors=2),
        nozzles=[V(0.47, 1.94, -8.02), V(-0.47, 1.94, -8.02)], bore=0.33, duct_front=-0.1,
        hook=(V(0, 1.42, -5.90), V(0, 1.36, -7.55)), hook_drop=-34.0,
        tip=V(5.86, 1.965, -4.12),
    ),
}


class Jet:
    """A model being built, with its source and its size table."""

    def __init__(self, name, path):
        self.name, self.d = name, JETS[name]
        self.cg = self.d["cg"]
        fx.SOURCE_CG = self.cg
        self.src = fx.Source(path)
        self.m = fx.Model()
        self.m.alts = {}
        self.shells = []  # (surface, materials, triangles) of LOD3

    def pick(self, mesh, centre, tris=None):
        return self.src.pick(mesh, np.asarray(centre, float) - self.cg, tris)

    def at(self, p):
        return np.asarray(p, float) - self.cg


def mir(p):
    return p[:, ::-1] * V(-1, 1, 1)


def both(j, mesh, c, tris=None):
    """A piece and its mirror twin from the source."""
    return j.pick(mesh, c, tris), j.pick(mesh, np.asarray(c, float) * V(-1, 1, 1), tris)


def front_edge(p, span):
    """Two ends of a surface's hinge: the middle of its thick front edge."""
    q = p.reshape(-1, 3)
    lo, hi = q[:, span].min(), q[:, span].max()
    out = []
    for end, d in ((lo, 1), (hi, -1)):
        g = q[(q[:, span] - end) * d < 0.04 * (hi - lo)]
        g = g[g[:, 2] > g[:, 2].max() - 0.05]
        out.append((g.min(0) + g.max(0)) / 2)
    return out


def flap_node(j, name, parts, count, mat, span=0, axes=TWO, share=True):
    """A movable solid of the source, hinged on its front edge, on both sides."""
    m = j.m
    p = np.concatenate([q.p for q in parts])
    a, b = front_edge(parts[0].p, span)
    axis = unit(b - a)
    m.node(f"{name}_L", "root", frame_x((a + b) / 2, axis, (0, 1, 0) if span == 0 else (1, 0, 0)))
    field = ak.NormalField(Soup.join(parts))
    q = m.skin(f"{name}_L", np.concatenate([ak.decimate(s.p, max(60, int(count * len(s.p) / len(p)))) for s in parts]), mat, field, axes, edges=True, lod=(0.35, 0.12, 0))
    del share
    # Local +X must point to port, or up, on both sides.
    c = (a + b) / 2 * V(-1, 1, 1)
    ax = axis * (V(1, -1, -1) if span == 0 else V(-1, 1, 1))
    m.node(f"{name}_R", "root", frame_x(c, ax, (0, 1, 0) if span == 0 else (1, 0, 0)))
    m.copy(q, f"{name}_R", MIRROR)
    return p


# --------------------------------------------------------------------------
# Airframe
# --------------------------------------------------------------------------
def bay_planes(b):
    return [(V(b["x0"], 0, 0), V(1, 0, 0)), (V(b["x1"], 0, 0), V(-1, 0, 0)), (V(0, 0, b["z0"]), V(0, 0, 1)), (V(0, 0, b["z1"]), V(0, 0, -1))]


def in_frame(j, b):
    """A bay box of the size table in the CG frame."""
    return dict(b, z0=b["z0"] - j.cg[2], z1=b["z1"] - j.cg[2])


def mirrored(b):
    return dict(b, x0=-b["x1"], x1=-b["x0"])


def door_panel(j, b):
    """The belly's own shape inside a bay box, as one clean panel."""
    xs, zs = np.linspace(b["x0"], b["x1"], 7), np.linspace(b["z0"], b["z1"], 12)
    p = sheet([[V(x, j.belly_y(x, z), z) for x in xs] for z in zs], "nac").facing(V(xs.mean(), -9, zs.mean()) * 1000)
    return np.array(p.p) / 1000


def opened(j, p, b):
    """`p` without anything that lies in a bay box, up to the bay's roof."""
    roof = bay_top(j, b)
    return ak.carve(p, bay_planes(b), lambda c, n: c[1] < roof)[0]


def bay_top(j, b):
    zs, xs = np.linspace(b["z0"], b["z1"], 5), np.linspace(b["x0"], b["x1"], 5)
    return max(j.belly_y(x, z) for x in xs for z in zs) + b["depth"]


def cut_bays(j, lo):
    """Opens the gear bays in the body solids and makes their doors."""
    j.nose_bay, j.main_bay = in_frame(j, j.d["nose"]["bay"]), in_frame(j, j.d["main"]["bay"])
    j.nose_door, j.main_door = door_panel(j, j.nose_bay), door_panel(j, j.main_bay)
    lo["fus"] = opened(j, lo["fus"], j.nose_bay)
    for k in [k for k in ("fus", "nac", "nac_r", "cheek", "cheek_r") if k in lo]:
        for b in (j.main_bay, mirrored(j.main_bay)):
            lo[k] = opened(j, lo[k], b)


def cut_top(j, body):
    """Cuts the airbrake panel out of the back."""
    a = j.d["airbrake"]
    b = dict(x0=-a["x"], x1=a["x"], z0=a["z0"] - j.cg[2], z1=a["z1"] - j.cg[2])
    top = j.top_y(0, (b["z0"] + b["z1"]) / 2)
    body, j.brake = ak.carve(body, bay_planes(b), lambda c, n: n[1] > 0.25 and c[1] > top - 0.35)
    j.brake_box = b
    return body


def add_shells(j, named):
    """Shapes of the farthest model. Thin parts become their convex hull,
    which thins cleanly to a handful of triangles."""
    for p, mats, n in named:
        j.shells.append((fx.hull(p) if mats[0] in ("wing", "stab", "fin") else p, mats, n))


def body_of(j, picks, keep):
    """Joined solids decimated to `keep` triangles each."""
    return [ak.decimate(s.p, n) for s, n in zip(picks, keep)]


def rooted(p, by):
    """Pushes a fin's bottom edge `by` metres into the body it stands on, so
    simplified shapes leave no gap between them."""
    q = p.copy()
    low = q[..., 1].min()
    q[..., 1] -= by * np.clip(1 - (q[..., 1] - low) / 0.25, 0, 1)
    return q


def finish_body(j, solids, blockers):
    """Skins the body solids after the openings have been cut."""
    for p, mat, field, axes, density in solids:
        # A fin's long faces run into the body; dropping them would leave holes.
        q = p if mat == "fin" else ak.drop_hidden(p, blockers)
        if len(q):
            j.m.skin("fuselage", q, mat, field, axes, density=density)


def trees(j, solids):
    j.body_tree = ak.bvh_of(np.concatenate(solids))
    up, down = Vector((0, 1, 0)), Vector((0, -1, 0))

    def ray(x, z, y, d):
        h = j.body_tree.ray_cast(Vector((x, y, z)), d)[0]
        assert h is not None, (x, z)
        return h[1]

    j.belly_y = lambda x, z: ray(x, z, -4.0, up)
    j.top_y = lambda x, z: ray(x, z, 4.0, down)


def cockpit_shift(j):
    """Moves the F-16C's cockpit so its eye point meets this jet's."""
    return j.at(j.d["eye"]) - (fx.CK_ORIGIN + V(0, 0.92, 0.04))


def cut_cockpit(j, body):
    d = cockpit_shift(j)
    planes = [(q + d, n) for q, n in fx.opening_planes()]
    low = d[1] + 0.05
    body, _ = ak.carve(body, planes, lambda c, n: c[1] > low and n[1] > -0.2)
    return body


def airframe_f15c(j):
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
    lo = dict(fus=ak.decimate(fus.p, 6200), spine=ak.decimate(spine.p, 1100))
    for k, s, n in (("boom", boom, 620), ("cheek", cheek, 500), ("wing", wing, 900), ("fin", fin, 420), ("pod", pod, 120)):
        lo[k] = ak.decimate(s.p, n)
        if k == "fin":
            lo[k] = rooted(lo[k], 0.05)
        lo[k + "_r"] = mir(lo[k])
    trees(j, list(lo.values()))
    blockers = ak.bvh_of(np.concatenate(list(lo.values())))
    j.uncut = lo["fus"].copy()
    add_shells(j, [(fus.p, ("fus",), 90), (spine.p, ("fus",), 20), (wing.p, ("wing",), 22), (wing_r.p, ("wing",), 22), (fin.p, ("fin",), 12), (fin_r.p, ("fin",), 12),
                   (boom.p, ("fus",), 14), (boom_r.p, ("fus",), 14), (cheek.p, ("fus",), 14), (cheek_r.p, ("fus",), 14)])
    cut_bays(j, lo)
    lo["fus"] = cut_cockpit(j, lo["fus"])
    # The spine lies on the fuselage, so the airbrake comes out of both.
    lo["spine"] = cut_top(j, lo["spine"])
    solids = [(lo["fus"], "fus", field, SIX, 1.0), (lo["spine"], "fus", field, SIX, 1.0)]
    for k, mat, axes in (("boom", "fus", SIX), ("cheek", "fus", SIX), ("wing", "wing", TWO), ("fin", "fin", SIDES), ("pod", "fin", SIDES)):
        solids += [(lo[k], mat, field, axes, 1.0), (lo[k + "_r"], mat, field, axes, 1.0)]
    finish_body(j, solids, blockers)

    parts = [flap_node(j, "flap", [j.pick("aileron", (2.86, 2.55, -5.09))], 160, "wing"),
             flap_node(j, "flaperon", [j.pick("aileron", (4.86, 2.51, -5.34))], 160, "wing"),
             flap_node(j, "rudder", [j.pick("fin_1", (1.70, 3.67, -7.99))], 160, "fin", 1, SIDES)]
    stab = [j.pick("aileron", (3.62, 2.19, -8.40)), j.pick("aileron", (2.37, 2.20, -7.87))]
    parts.append(tailplane(j, stab, 520, V(1.86, 2.18, -8.02)))
    for p, mat, n in zip(parts, ("wing", "wing", "fin", "stab"), (4, 4, 4, 12)):
        add_shells(j, [(p, (mat,), n), (mir(p), (mat,), n)])

    for sx in (1, -1):
        m.skin("fuselage", j.pick("intake_1", (sx * 1.17, 2.10, 2.08)).p, "duct", None, SIX, density=0.4, lod=MID)
        pylon(j, sx)
    for c in ((0, 3.30, 1.01), (0, 1.39, 5.01), (0, 1.43, -4.97)):
        m.skin("fuselage", ak.decimate(j.pick("iff_ventral", c).p, 60), "antenna", None, SIDES, density=0.8, lod=MID)
    moving_nozzles.build(j, lambda sx: j.pick("aces_ii", (sx * 0.675, 2.28, -7.18), 384))


def pylon(j, sx):
    """Inner wing pylon of the F-15C with a launch rail on each side."""
    x = sx * 2.98
    under = lambda z: j.body_tree.ray_cast(Vector((x, -2.0, z - j.cg[2])), Vector((0, 1, 0)))[0][1] + j.cg[1]  # noqa: E731
    rings = []
    for y, za, zb, w in ((None, -1.05, -4.00, 0.10), (2.24, -1.10, -4.02, 0.10), (2.08, -1.45, -3.85, 0.085)):
        ring = []
        for a, z in ((0, za), (w * 0.5, za - 0.45), (w * 0.5, zb + 0.45), (0.004, zb), (-0.004, zb), (-w * 0.5, zb + 0.45), (-w * 0.5, za - 0.45)):
            ring.append(j.at((x + a, under(min(z, -1.2)) + 0.02 if y is None else y, z)) * 1000)
        rings.append(ring + [ring[0]])
    parts = [ck.loft(rings, "tankfin", (False, True), 25)]
    for s in (1, -1):
        rail = []
        for z, w, h in ((-1.08, 0.03, 0.035), (-1.20, 0.07, 0.085), (-3.42, 0.07, 0.085), (-3.52, 0.045, 0.06)):
            ring = [j.at((x + s * 0.135 + a, 2.20 + b, z)) * 1000 for a, b in ck.round_rect(w, h, 0.012, 1)]
            rail.append(ring + [ring[0]])
        parts.append(ck.loft(rail, "rail"))
        parts += [bx(j.at((x + s * 0.085, 2.20, z)), (0.09, 0.05, 0.22), "tankfin") for z in (-1.75, -2.85)]
    j.m.part("fuselage", merge(*parts), 0.6, (0.4, 0.15, 0))


def outer_pylon(j):
    """Outer wing pylon of the F/A-18C with an empty launcher."""
    x = 3.42
    rings = []
    for y, za, zb, w in ((None, 0.10, -1.55, 0.085), (-0.31, 0.02, -1.62, 0.075)):
        ring = []
        for a, z in ((0, za), (w * 0.5, za - 0.28), (w * 0.5, zb + 0.28), (0.004, zb), (-0.004, zb), (-w * 0.5, zb + 0.28), (-w * 0.5, za - 0.28)):
            ring.append(V(x + a, j.belly_y(x, z) + 0.02 if y is None else y, z) * 1000)
        rings.append(ring + [ring[0]])
    rail = []
    for z, w, h in ((0.22, 0.030, 0.035), (0.12, 0.070, 0.090), (-2.25, 0.070, 0.090), (-2.34, 0.045, 0.060)):
        ring = [V(x + a, -0.36 + b, z) * 1000 for a, b in ck.round_rect(w, h, 0.012, 1)]
        rail.append(ring + [ring[0]])
    q = j.m.part("fuselage", merge(ck.loft(rings, "tankfin", (False, False), 25), ck.loft(rail, "rail")), 0.6, (0.4, 0.15, 0))
    j.m.copy(q, "fuselage", MIRROR)


def airframe_fa18c(j):
    m = j.m
    fus = biggest(j, (0, 2.06, 0.95), 15.15)
    spine = biggest(j, (0, 2.68, -1.17), 7.0)
    nac, nac_r = [biggest(j, (sx * 0.70, 1.66, -3.08), 5.98, True) for sx in (1, -1)]
    lex, lex_r = [biggest(j, (sx * 0.92, 2.36, 1.92), 6.28, True) for sx in (1, -1)]
    inner, inner_r = [biggest(j, (sx * 2.35, 2.14, -2.12), 4.20) for sx in (1, -1)]
    outer, outer_r = [biggest(j, (sx * 4.74, 2.03, -2.82), 2.69) for sx in (1, -1)]
    fin, fin_r = [biggest(j, (sx * 1.31, 3.46, -4.64), 3.65) for sx in (1, -1)]
    rail, rail_r = [biggest(j, (sx * 5.70, 1.98, -2.81), 2.92) for sx in (1, -1)]
    tail = biggest(j, (0, 1.78, -6.80), 0.85)
    hi = [fus, spine, nac, nac_r, lex, lex_r, inner, inner_r, outer, outer_r, fin, fin_r, rail, rail_r, tail]
    field = m.field = m.field_lazy = ak.NormalField(Soup.join(hi))
    lo = dict(fus=ak.decimate(fus.closed, 5600), spine=ak.decimate(spine.closed, 700), tail=ak.decimate(tail.closed, 160))
    for k, s, n in (("nac", nac, 700), ("lex", lex, 420), ("inner", inner, 560), ("outer", outer, 420), ("fin", fin, 460), ("rail", rail, 120)):
        lo[k] = ak.decimate(s.closed, n)
        if k == "fin":
            lo[k] = rooted(lo[k], 0.05)
        lo[k + "_r"] = mir(lo[k])
    # The pylons reach back under the flaps, so those count as surface here.
    flaps = {n: biggest(j, c, length) for n, c, length in (("flap", (2.63, 2.12, -3.54), 1.34), ("flaperon", (4.62, 2.03, -3.70), 0.92))}
    trees(j, list(lo.values()) + [q for f in flaps.values() for q in (f.p, mir(f.p))])
    blockers = ak.bvh_of(np.concatenate(list(lo.values())))
    j.uncut = lo["fus"].copy()
    add_shells(j, [(fus.closed, ("fus",), 90), (spine.closed, ("fus",), 14), (nac.closed, ("nac",), 24), (nac_r.closed, ("nac",), 24), (lex.closed, ("fus",), 12), (lex_r.closed, ("fus",), 12),
                   (inner.closed, ("wing",), 18), (inner_r.closed, ("wing",), 18), (outer.closed, ("wing",), 14), (outer_r.closed, ("wing",), 14), (fin.closed, ("fin",), 14), (fin_r.closed, ("fin",), 14)])
    lo["fus"] = cut_cockpit(j, cut_top(j, lo["fus"]))
    cut_bays(j, lo)

    # Leading-edge flaps, cut from both wing panels along one line.
    g = j.cg[2]
    c0, c1 = (1.60, -0.80 - g), (5.55, -2.62 - g)
    line = lambda x: c0[1] + (c1[1] - c0[1]) * (x - c0[0]) / (c1[0] - c0[0])  # noqa: E731
    lefs = []
    for k, a, b in (("inner", 1.62, 3.74), ("outer", 3.86, 5.56)):
        blade = fx.Blade(lo[k], 1, 0)
        rest, lef, lef_x, wing_x, o, ax = fx.cut_surface(blade, (a, line(a)), (b, line(b)), 1, 0.002, "innards")
        lo[k], lo[k + "_r"] = rest, mir(rest)
        lefs.append((lef, lef_x, wing_x, o, ax))
    o, ax = lefs[0][3], unit(lefs[1][3] - lefs[0][3])
    m.node("lef_L", "root", frame_x(o, ax))
    m.node("lef_R", "root", frame_x(o * V(-1, 1, 1), ax * V(1, -1, -1)))
    for lef, lef_x, wing_x, _, _ in lefs:
        q = m.skin("lef_L", lef, "wing", field, TWO, edges=True, lod=(0.4, 0.15, 0))
        m.copy(q, "lef_R", MIRROR)
        m.copy(m.part("lef_L", lef_x, 0.4, MID), "lef_R", MIRROR)
        m.copy(m.part("fuselage", wing_x, 0.4), "fuselage", MIRROR)

    solids = [(lo["fus"], "fus", field, SIX, 1.0), (lo["spine"], "fus", field, SIX, 1.0), (lo["tail"], "fus", field, SIX, 1.0)]
    for k, mat, axes in (("nac", "nac", SIX), ("lex", "fus", SIX), ("inner", "wing", TWO), ("outer", "wing", TWO), ("fin", "fin", SIDES), ("rail", "rail", SIX)):
        solids += [(lo[k], mat, field, axes, 1.0), (lo[k + "_r"], mat, field, axes, 1.0)]
    finish_body(j, solids, blockers)

    parts = [flap_node(j, "flap", [flaps["flap"]], 200, "wing"),
             flap_node(j, "flaperon", [flaps["flaperon"]], 160, "wing"),
             flap_node(j, "rudder", [biggest(j, (1.23, 3.18, -5.74), 0.91)], 160, "fin", 1, SIDES),
             tailplane(j, [biggest(j, (2.06, 1.86, -6.66), 3.73)], 420, V(0.98, 1.86, -6.75))]
    for p, mat, n in zip(parts, ("wing", "wing", "fin", "stab"), (4, 4, 4, 12)):
        add_shells(j, [(p, (mat,), n), (mir(p), (mat,), n)])
    for sx in (1, -1):
        m.skin("fuselage", ak.decimate(j.pick("nacelle", (sx * 0.87, 1.64, -1.28)).p, 300), "duct", None, SIX, density=0.4, lod=MID)
        m.skin("fuselage", j.pick("lex_fence_1", (sx * 0.80, 2.65, -0.73)).p, "antenna", None, SIDES, density=0.8, lod=MID)
    for c, length in (((0, 3.10, -0.82), 0.29), ((0, 1.31, 1.00), 0.26), ((0, 3.00, -2.17), 0.20)):
        m.skin("fuselage", ak.decimate(biggest(j, c, length).p, 60), "antenna", None, SIDES, density=0.8, lod=MID)
    outer_pylon(j)
    moving_nozzles.build(j, lambda sx: j.pick("canopy_sill_1", (sx * 0.47, 1.94, -7.25), 624))


def biggest(j, centre, length, strips=False):
    """One solid of the F/A-18, whose painted skin lies in two meshes: joins
    the pieces of both that are this long and lie about `centre`. `strips`
    adds the narrow ones that lie wholly within its bounds: never for the
    wings, whose flaps would come with them and be drawn twice."""
    c = j.at(centre)
    got = []
    for mesh in ("aileron_port", "aoa_1"):
        for s in j.src.pieces[mesh]:
            q = s.p.reshape(-1, 3)
            lo, hi = q.min(0), q.max(0)
            mid = (lo + hi) / 2
            side = abs(c[0]) < 0.1 or mid[0] * c[0] > 0
            if side and abs(hi[2] - lo[2] - length) < 0.04 * length + 0.01 and (np.abs(mid - c) < (0.45, 0.55, 0.10)).all():
                got.append((mesh, s))
    assert got, (centre, length)
    if strips:
        q = np.concatenate([s.p.reshape(-1, 3) for _, s in got])
        lo, hi = q.min(0) - 0.01, q.max(0) + 0.01
        have = {id(s) for _, s in got}
        for mesh in ("aileron_port", "aoa_1"):
            for s in j.src.pieces[mesh]:
                r = s.p.reshape(-1, 3)
                if id(s) not in have and (r.min(0) > lo).all() and (r.max(0) < hi).all():
                    got.append((mesh, s))
    out = Soup(snapped([s.p for _, s in got], [m for m, _ in got]), *(np.concatenate([getattr(s, k) for _, s in got]) for k in ("n", "uv", "mat")))
    out.closed = closed(out.p) if fx.boundary(out.p).any() else out.p
    return out


def closed(p):
    """`p` with the last hairline gaps welded, so it thins without cracks."""
    bm = ak.to_bmesh(p)
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=0.002)
    out = ak.bm_tris(bm)
    bm.free()
    return out


def snapped(parts, meshes):
    """The two meshes were rounded apart, so their shared edges differ by up
    to a few millimetres. Moves the second mesh's points onto the first's."""
    base = [p.reshape(-1, 3) for p, m in zip(parts, meshes) if m == meshes[0]]
    pts = np.unique(np.round(np.concatenate(base), 5), axis=0)
    tree = KDTree(len(pts))
    for i, q in enumerate(pts):
        tree.insert(q, i)
    tree.balance()
    out = []
    for p, m in zip(parts, meshes):
        p = p.copy()
        if m != meshes[0]:
            q = p.reshape(-1, 3)
            for i in range(len(q)):
                co, _, d = tree.find(q[i])
                if d < 0.008:
                    q[i] = co
        out.append(p)
    return np.concatenate(out)


def tailplane(j, parts, count, pivot):
    m = j.m
    p = np.concatenate([q.p for q in parts])
    piv = j.at(pivot)
    m.node("stabilator_L", "root", frame_x(piv, (1, 0, 0)))
    low = np.concatenate([ak.decimate(q.p, int(count * len(q.p) / len(p))) for q in parts])
    m.skin("stabilator_L", low, "stab", ak.NormalField(Soup.join(parts)), TWO)
    m.part("stabilator_L", tb([piv - V(0.16, 0, 0), piv + V(0.05, 0, 0)], 0.055, 12, "steel"), 0.6, MID)
    m.mirror_nodes(["stabilator_L"])
    return p


def nozzles(j, pieces):
    """Fixed nozzles, for a jet that has no moving ones here, with a hot
    section inside."""
    m = j.m
    for sx, c in zip((1, -1), j.d["nozzles"]):
        got = pieces(sx)
        for s in got:
            m.skin("fuselage", ak.decimate(s.p, 460), "petal", None, SIX, density=0.7, lod=(0.35, 0.12, 0.0), deg=50)
        e, r = j.at((c[0], c[1], 0)), j.d["bore"]
        z = c[2] - j.cg[2]
        liner = fx.inward(lathe([(r * 0.98, z + 0.30), (r, z + 0.7), (r * 0.96, z + 1.9)], 28, "liner", at(V(e[0], e[1], 0))), V(e[0], e[1], 0))
        parts = [liner]
        for k in (0.40, 0.74):
            parts.append(lathe([(r * k - 0.018, z + 1.24), (r * k, z + 1.29), (r * k + 0.018, z + 1.24)], 24, "burner", at(V(e[0], e[1], 0))))
        for a in np.linspace(0, 2 * math.pi, 8, endpoint=False):
            d = V(math.cos(a), math.sin(a), 0)
            parts.append(tb([V(e[0], e[1], z + 1.28) + d * r * 0.25, V(e[0], e[1], z + 1.27) + d * r], 0.010, 4, "burner", (False, False)))
        parts.append(lathe([(r, z + 1.88), (0.14, z + 1.88), (0.11, z + 1.66), (0.0005, z + 1.42)], 24, "turbine", at(V(e[0], e[1], 0))))
        m.part("fuselage", merge(*parts), 0.45, MID)
        add_shells(j, [(np.concatenate([s.p for s in got]), ("petal",), 10)])


# --------------------------------------------------------------------------
# Airbrake, hook
# --------------------------------------------------------------------------
def airbrake(j):
    """Panel on the back, hinged at its front edge."""
    m, b = j.m, j.brake_box
    y = min(j.top_y(x, b["z1"] - 0.02) for x in (0.0, b["x1"] * 0.6))
    hinge = V(0, y - 0.01, b["z1"])
    m.node("airbrake", "root", frame_x(hinge, (1, 0, 0)))
    fx.add_door(m, "airbrake", j.brake, [(0, 1, 0)], 0.030, "fus")
    zs = np.linspace(b["z0"], b["z1"], 9)
    xs = np.linspace(b["x0"], b["x1"], 7)
    floor = [[V(x, j.top_y(x, z) - 0.10, z) for x in xs] for z in zs]
    walls = [sheet(floor, "bay", 20).facing(V(0, 9, zs.mean()) * 1000)]
    mid = V(0, hinge[1] - 0.05, zs.mean()) * 1000
    for x in (b["x0"], b["x1"]):
        walls.append(sheet([[V(x, j.top_y(x, z) - 0.001, z) for z in zs], [V(x, j.top_y(x, z) - 0.10, z) for z in zs]], "bay").facing(mid))
    for z in (b["z0"], b["z1"]):
        walls.append(sheet([[V(x, j.top_y(x, z) - 0.001, z) for x in xs], [V(x, j.top_y(x, z) - 0.10, z) for x in xs]], "bay").facing(mid))
    m.part("fuselage", merge(*walls), 0.5, MID)
    far = V(0, hinge[1] - 0.05, b["z1"] - 0.55 * (b["z1"] - b["z0"]))
    m.part("airbrake", tb([hinge - V(0, 0.07, 0.25), far], 0.022, 8, "chrome"), 0.6, MID)


def hook(j):
    m = j.m
    h, tip = (j.at(p) for p in j.d["hook"])
    f = frame_x(h, (1, 0, 0))
    m.node("tailhook", "root", f, alt=rot((1, 0, 0), math.radians(j.d["hook_drop"]), h) @ f)
    m.part("tailhook", merge(
        tb([h, h * 0.3 + tip * 0.7, tip], [0.034, 0.026, 0.024], 8, "hook"),
        tb([h - V(0.08, 0, 0), h + V(0.08, 0, 0)], 0.026, 8, "steel"),
        bx((0, 0, 0), (0.085, 0.06, 0.12), "steel", frame_z(tip - V(0, 0.005, 0.02), (0, 0.15, -1)), 0.010),
    ), 0.8, (0.3, 0, 0))


# --------------------------------------------------------------------------
# Landing gear
# --------------------------------------------------------------------------
def bay_box(j, b, sides=(1,)):
    """Lined box behind an opening in the belly."""
    m = j.m
    zs, xs = np.linspace(b["z0"], b["z1"], 9), np.linspace(b["x0"], b["x1"], 5)
    top = bay_top(j, b)
    inside = V((b["x0"] + b["x1"]) / 2, top - 0.2, zs.mean()) * 1000
    parts = []
    for x in (b["x0"], b["x1"]):
        parts.append(sheet([[V(x, j.belly_y(x, z), z) for z in zs], [V(x, top, z) for z in zs]], "bay").facing(inside))
    for z in (b["z0"], b["z1"]):
        parts.append(sheet([[V(x, j.belly_y(x, z), z) for x in xs], [V(x, top, z) for x in xs]], "bay").facing(inside))
    parts.append(sheet([[V(x, top, z) for x in (b["x0"], b["x1"])] for z in (b["z0"], b["z1"])], "bay").facing(inside))
    w = b["x1"] - b["x0"]
    for z in np.linspace(b["z0"] + 0.13, b["z1"] - 0.13, 8):
        parts.append(bx((inside[0] / 1000, top - 0.011, z), (w, 0.022, 0.018), "bay"))
    for k, r, mt in ((0.12, 0.010, "steel"), (0.20, 0.007, "rubber"), (0.86, 0.012, "steel")):
        parts.append(tb([V(b["x0"] + w * k, top - 0.03, b["z0"] + 0.02), V(b["x0"] + w * k, top - 0.03, b["z1"] - 0.02)], r, 6, mt, (False, False)))
    q = m.part("fuselage", merge(*parts), 0.6)
    if len(sides) > 1:
        m.copy(q, "fuselage", MIRROR)


def leg(j, name, spec, nose):
    """A telescopic strut with its wheels, torque links and folding brace."""
    m = j.m
    piv, end = j.at(spec["pivot"]), j.at(spec["end"])
    up = unit(piv - end)
    total = np.linalg.norm(piv - end)
    r = 0.052 if nose else 0.070
    along = lambda s, o=0.0: piv - up * s + unit(np.cross(V(1, 0, 0), up)) * o  # noqa: E731
    swing = at(piv) @ shortest(end - piv, spec["stow"]) @ at(-piv)
    f = frame_y(piv, up)
    m.node(name, "root", f, alt=swing @ f)
    barrel = total * 0.60
    m.part(name, merge(
        tb([along(-0.04), along(0.05), along(0.06), along(barrel - 0.07), along(barrel - 0.06), along(barrel)], [r * 1.2, r * 1.2, r, r, r * 1.16, r * 1.16], 12, "white"),
        tb([piv - V(0.17, 0, 0), piv + V(0.17, 0, 0)] if nose else [piv - V(0.10, 0, 0.14), piv + V(0.10, 0, 0.14)], r * 0.6, 10, "steel"),
        bx((0, 0, 0), (r * 2.4, 0.13, r * 2.6), "white", frame_y(along(0.05), up), 0.012),
        *[tb([along(0.02, r * 1.25), along(barrel * 0.5, r * 1.35), along(barrel - 0.02, r * 1.4)], 0.007, 5, "rubber")],
        *[lathe([(r * 1.04, -0.010), (r * 1.10, -0.010), (r * 1.10, 0.010), (r * 1.04, 0.010)], 12, "steel", frame_z(along(s), up)) for s in (barrel * 0.35, barrel * 0.65)],
    ), 1.0, (0.2, 0.05, 0))
    if nose:
        lamp = along(barrel * 0.62, 0) + V(0, 0, r + 0.05)
        m.part(name, merge(*[lathe([(0.0005, -0.05), (0.034, -0.045), (0.052, 0.0), (0.056, 0.022), (0.050, 0.022)], 14, "white", frame_z(lamp + V(sx * 0.07, 0, 0), (0, -0.1, 1))) for sx in (1, -1)],
                           *[lathe([(0.050, 0.020), (0.030, 0.030), (0.0005, 0.034)], 14, "lens", frame_z(lamp + V(sx * 0.07, 0, 0), (0, -0.1, 1))) for sx in (1, -1)]), 1.0, MID)
    m.node(f"{name}_oleo", name, frame_y(along(barrel), up))
    m.part(f"{name}_oleo", tb([along(barrel - 0.30), along(total - 0.05)], r * 0.72, 12, "chrome", (False, False)), 1.0, (0.2, 0, 0))
    wheels = [j.at(w) for w in spec["wheels"]]
    rad, width = spec["radius"], spec["width"]
    lo_x, hi_x = min(w[0] for w in wheels), max(w[0] for w in wheels)
    if nose:
        # Below the piston everything steers. This wheel does not turn flat.
        foot = f"{name}_fork"
        m.node(foot, f"{name}_oleo", frame_y(along(total - 0.30), up))
        parts = [tb([along(total - 0.40), along(total - 0.38), along(total - 0.28), along(total - 0.27)], [r * 0.8, r, r, r * 0.8], 12, "white")]
        if len(wheels) == 1:
            side = width / 2 + 0.035
            parts.append(bx((0, 0, 0), (side * 2 + 0.03, 0.045, 0.08), "white", frame_y(end + up * (rad + 0.035), up), 0.010))
            parts.append(tb([along(total - 0.34), end + up * (rad + 0.03)], r * 0.8, 10, "white"))
            parts += [fx.sheet_arm(end + up * (rad + 0.02) + V(s * side, 0, 0), end + V(s * side, 0, 0), 0.028, 0.07, 0.055, "white") for s in (1, -1)]
            parts.append(tb([end - V(side + 0.02, 0, 0), end + V(side + 0.02, 0, 0)], 0.022, 10, "steel"))
        else:
            parts.append(tb([along(total - 0.30), end], [r * 0.85, r * 0.95], 12, "white"))
            parts.append(tb([V(lo_x - 0.02, end[1], end[2]), V(hi_x + 0.02, end[1], end[2])], 0.030, 12, "steel"))
            # Catapult launch bar, held up.
            bar = [end + V(0, 0.10, 0.03), end + V(0, 0.26, 0.42), end + V(0, 0.28, 0.50)]
            parts += [tb(bar, 0.020, 8, "white"), bx(bar[-1], (0.12, 0.035, 0.06), "white", None, 0.006)]
        m.part(foot, merge(*parts), 1.0, (0.25, 0, 0))
        parent = foot
    else:
        foot = f"{name}_knuckle"
        kn = frame_x(end, (1, 0, 0))
        # The wheel turns to lie flat in its bay, above the leg and not below it.
        axis = unit(swing[:3, :3] @ -up)
        side = swing[:3, :3] @ (wheels[0] - end)
        turn = 90.0 if np.cross(axis, side)[1] > 0 else -90.0
        flat = rot(axis, math.radians(turn), (swing @ np.append(end, 1))[:3]) @ swing
        lying = (flat @ np.append(wheels[0], 1))[:3]
        print(f"STOWED {name}: wheel {lying.round(3)}, bottom {lying[1] - width / 2:.3f}, top {lying[1] + width / 2:.3f}, leg {(swing @ np.append(end, 1))[:3].round(3)}")
        m.node(foot, f"{name}_oleo", kn, alt=flat @ kn)
        w = wheels[0]
        s = 1 if w[0] > end[0] else -1
        m.part(foot, merge(
            bx((0, 0.02, 0), (0.13, 0.19, 0.15), "white", frame_y(end, up), 0.018),
            tb([V(end[0], w[1], w[2]), V(w[0] + s * width * 0.45, w[1], w[2])], 0.040, 12, "steel"),
            lathe([(0.05, -0.05), (rad * 0.40, -0.05), (rad * 0.42, -0.03), (rad * 0.42, 0.03), (rad * 0.40, 0.045), (0.05, 0.045)], 20, "brake", frame_z(V(w[0] - s * width * 0.30, w[1], w[2]), (1, 0, 0), (0, 0, 1))),
        ), 1.0, (0.2, 0, 0))
        parent = foot
    axle = sum(wheels) / len(wheels)
    m.node(f"{name}_wheel", parent, frame_x(axle, (1, 0, 0)))
    for w in wheels:
        s = 1 if nose and w[0] >= axle[0] or not nose and w[0] > end[0] else -1
        m.part(f"{name}_wheel", fx.wheel(w, rad, width, 28, s), 1.1, (0.24, 0.07, 0.04))
    j.wheels = getattr(j, "wheels", []) + [(w, rad) for w in wheels]
    back = unit(np.cross(V(1, 0, 0), up)) * -1
    a, b = along(barrel - 0.03) + back * r * 1.2, along(total - (0.30 if nose else 0.12)) + back * r * 0.95
    span = np.linalg.norm(b - a)
    fx.gear_links(m, name, name, f"{name}_oleo", a, b, (a + b) / 2 + back * max(0.11, span * 0.45), 0.030)
    anchor = j.at(spec["brace"])
    apex = along(barrel * 0.72) + unit(anchor - along(barrel * 0.72)) * r
    m.node(f"{name}_brace", "root", frame_z(anchor, apex - anchor))
    m.node(f"{name}_brace_aim", name, at(apex))
    mid = (anchor + apex) / 2
    m.part(f"{name}_brace", merge(tb([anchor, mid], 0.026, 10, "white"), tb([mid, apex], 0.018, 8, "chrome"), tb([anchor - V(0.06, 0, 0), anchor + V(0.06, 0, 0)], 0.022, 8, "steel")), 0.7, (0.2, 0, 0))


def door(j, name, skin, x, z, deg):
    """Door hinged along z at `x`, exported open by `deg`."""
    hinge = V(x, j.belly_y(x, z), z)
    bind = at(hinge)
    j.m.node(name, "root", bind, rot((0, 0, 1), math.radians(deg), hinge) @ bind, bind)
    fx.add_door(j.m, name, skin, [(0, -1, 0)], 0.022, "nac")


def gear(j):
    m, nb, mb = j.m, j.nose_bay, j.main_bay
    bay_box(j, nb)
    leg(j, "gear_nose", j.d["nose"], True)
    z = (nb["z0"] + nb["z1"]) / 2
    if j.d["nose"]["doors"] == 1:
        door(j, "gear_door_nose", j.nose_door, nb["x0"], z, -95)
    else:
        right, left = ak.carve(j.nose_door, [(V(0, 0, 0), V(1, 0, 0))])
        door(j, "gear_door_nose_L", left, nb["x1"], z, 92)
        door(j, "gear_door_nose_R", right, nb["x0"], z, -92)
    bay_box(j, mb, (1, -1))
    leg(j, "gear_main_L", j.d["main"], False)
    door(j, "gear_door_main_L", j.main_door, mb["x0"], (mb["z0"] + mb["z1"]) / 2, -88)
    m.mirror_nodes([n for n in m.nodes if n.startswith("gear_main_L") or n == "gear_door_main_L"])


# --------------------------------------------------------------------------
# Canopy, crew, missiles, lamps
# --------------------------------------------------------------------------
def canopy(j, frame_mesh, rail_c, hoop_c):
    m = j.m
    glass = j.src.pieces["canopy"][0]
    n, c = ak.face_normals(glass.p), glass.p.mean(1)
    sill = np.quantile(c[:, 1], 0.10)
    dome = glass.p[(n[:, 1] > -0.05) | (c[:, 1] > sill + 0.12)]
    v, f = ak.weld(dome)
    lab = ak.components(f, len(v))
    dome = ak.decimate(dome[lab == np.bincount(lab).argmax()], 950)
    cut = j.d["canopy_cut"] - j.cg[2]
    planes = [(V(0, 0, cut), V(0, 0, -1))]
    fixed, moving = ak.carve(dome, planes)
    hinge = j.at(j.d["canopy_hinge"])
    fr = frame_x(hinge, (1, 0, 0))
    m.node("canopy", "root", fr, alt=rot((1, 0, 0), math.radians(-j.d["canopy_open"]), hinge) @ fr)
    field = ak.NormalField(glass)
    for node, p in (("canopy", moving), ("fuselage", fixed)):
        q = m.skin(node, p, "glass", field, [(0, 1, 0)], density=0.15, lod=(0.3, 0.08, 0.02))
        q.glass = True
    j.glass = glass.p
    for sx in (1, -1):
        rail = j.pick(frame_mesh, rail_c * V(sx, 1, 1))
        front, back = ak.carve(ak.decimate(rail.p, 240), planes)
        m.skin("canopy", back, "frame", None, SIX, density=0.6, lod=MID)
        m.skin("fuselage", front, "frame", None, SIX, density=0.6, lod=MID)
    # Bow frame: follows the glass at the split.
    tree = ak.bvh_of(glass.p)
    base = j.at((0, rail_c[1] - 0.05, 0))[1]
    arc = []
    for a in np.linspace(0, math.pi, 19):
        o, d = V(0, base, cut - 0.03), V(math.cos(a), math.sin(a), 0)
        h = tree.ray_cast(Vector(o + d * 2), Vector(-d))[0]
        if h is not None:
            arc.append(np.array(h))
    arc = np.array(arc)
    c = arc.mean(0)
    rows = [[q + unit(q - c) * o + V(0, 0, z) for q in arc] for o, z in ((-0.030, 0.028), (0.006, 0.028), (0.006, -0.028), (-0.030, -0.028))]
    m.part("canopy", sheet(rows, "frame", 30), 0.6, (0.5, 0.2, 0))
    m.part("canopy", sheet([rows[3], rows[0]], "frame", 30), 0.6, MID)
    del hoop_c


def crew(j, path):
    """The F-16C's pilot and cockpit, built in its own frame and moved here."""
    m, d = j.m, cockpit_shift(j)
    t = fx.Model()
    t.fus_tree, t.uncut_tree = ak.bvh_of(j.uncut - d), ak.bvh_of(j.uncut - d)
    t.lo = {"fus": j.uncut - d}
    fx.build_cockpit(t, path)
    fx.build_pilot(t)
    for q in t.pieces:
        q.p = q.p + d
        if q.source is None:
            m.pieces.append(q)
    t.ck_hi.p = t.ck_hi.p + d
    m.ck_hi, m.ck_img, m.ck_tree = t.ck_hi, t.ck_img, ak.bvh_of(t.ck_hi.p)


def tip_missiles(j):
    """AIM-9Ms on the F/A-18C's wing tips; the rails are the source's."""
    t = fx.Model()
    fx.build_missile(t)
    tip = j.at(j.d["tip"])
    d = tip - V(4.815, -0.110, -2.63)
    for sx, side in ((1, "L"), (-1, "R")):
        j.m.node(f"missile_tip_{side}", "root", at(tip * V(sx, 1, 1)))
    q = next(p for p in t.pieces if p.node == "missile_tip_L")
    q.p = q.p + d
    j.m.pieces.append(q)
    j.m.copy(q, "missile_tip_R", MIRROR)


def lamps(j):
    """Position lights, beacon and tail light; also the points the game reads."""
    m, d = j.m, j.d
    f15 = j.name in ("f15c", "xf15")
    tip = j.at((6.51, 2.48, -4.62) if f15 else (5.70, 2.045, -2.25))
    tail = j.at((1.70, 2.29, -9.13) if f15 else (0.0, 1.78, -7.23))
    b = V(0, 0, 0.30 if f15 else -1.10) - V(0, 0, j.cg[2])
    b[1] = j.top_y(0, b[2])
    for sx, lens in ((1, "red"), (-1, "green")):
        m.part("fuselage", lathe([(0.032, -0.02), (0.030, 0.008), (0.016, 0.022), (0.0005, 0.026)], 12, lens, frame_z(tip * V(sx, 1, 1), (sx, 0, 0) if f15 else (0, 1, 0), (0, 0, 1))), 0.8)
    m.part("fuselage", lathe([(0.030, -0.01), (0.026, 0.012), (0.0005, 0.024)], 12, "white_lamp", frame_z(tail, (0, 0, -1))), 0.8)
    m.part("fuselage", merge(lathe([(0.060, -0.010), (0.058, 0.008), (0.044, 0.010)], 16, "steel", frame_z(b, (0, 1, 0))),
                             lathe([(0.043, 0.008), (0.040, 0.034), (0.026, 0.052), (0.0005, 0.058)], 16, "red", frame_z(b, (0, 1, 0)))), 0.8)
    n0, n1 = (j.at(q) for q in d["nozzles"])
    nose, main = j.at(d["nose"]["wheels"][0]), j.at(d["main"]["wheels"][0])
    ground = -j.cg[1]
    wing_y = tip[1]
    e = {
        "cg": (0, 0, 0), "eye_point_cockpit": j.at(d["eye"]),
        "nozzle_center_0": n0, "nozzle_center_1": n1, "afterburner_plume_0": n0, "afterburner_plume_1": n1,
        "contrail_L": tip + V(0, 0, -0.9), "contrail_R": (tip + V(0, 0, -0.9)) * V(-1, 1, 1),
        "gun_muzzle_0": j.at((-1.62, 2.75, 1.75)) if f15 else j.at((0, 2.05, 7.30)),
        "wheel_contact_nose": (0, ground, nose[2]), "wheel_contact_main_L": (main[0], ground, main[2]), "wheel_contact_main_R": (-main[0], ground, main[2]),
        "countermeasure_dispenser": (0.45, ground + 1.45, -3.6), "landing_light": (0, ground + 0.95, nose[2] + 0.2),
        "nav_light_L": tip, "nav_light_R": tip * V(-1, 1, 1), "nav_light_tail": tail - V(0, 0, 0.03), "beacon": b + V(0, 0.045, 0),
        "damage_smoke_engine": n0 * V(0, 1, 1) + V(0, 0.3, 1.2), "damage_smoke_wing_L": (2.4, wing_y, -1.0), "damage_smoke_wing_R": (-2.4, wing_y, -1.0),
        "rig_hinged": (0, 0, 0),
    }
    # `stores.ron` holds the same points; a test compares them.
    points = {1: (3.23, -0.10, -0.88), 2: (2.73, -0.10, -0.88), 3: (0, -0.815, -0.70)} if f15 else {
        1: (5.86, -0.085, -0.98), 2: (3.42, -0.36, -1.06), 5: (0, -0.87, -0.70)}
    for k, p in points.items():
        p = np.array(p, float)
        e[f"hardpoint_{k}"] = p
        if abs(p[0]) > 0.01:
            e[f"hardpoint_{(6 if f15 else 10) - k}"] = p * V(-1, 1, 1)
    for k, v in e.items():
        m.node(k, "root", at(np.array(v, float)))
        if k.startswith(("hardpoint", "wheel", "nozzle", "eye")):
            log(f"{k}: ({v[0]:.3f}, {v[1]:.3f}, {v[2]:.3f})")
    log(f"belly {-min(j.belly_y(0, z) for z in np.linspace(-3, 3, 13)):.2f} m below the CG")


# --------------------------------------------------------------------------
# Levels of detail
# --------------------------------------------------------------------------
TARGET = {"high": 39000, "potato": 21500, 1: 7800, 2: 2000}
LEAST = {"high": 12, "potato": 12, 1: 4, 2: 3}


def slim(p, t, level):
    """`p` thinned to `t` triangles. Far away a movable surface is its hull."""
    if level in (1, 2) and p.node != "fuselage" and p.mat[0] in ("wing", "fin", "stab"):
        q = fx.thinned(p, 0)
        q.p, q.n, q.uv = ak.simplify(p.p, p.n, p.uv, p.isl, max(12, int(t)), shape=fx.hull(p.p))
        return q
    return fx.thinned(p, t)


def far_pieces(j, level):
    m = j.m
    petals = moving_nozzles.far_petals(m) if level in (2, 3) else []
    if level == 3:
        out = [fx.shell_piece(m.pieces, k, p, n) for p, k, n in j.shells]
        out.append(fx.shell_piece(m.pieces, ("black", "well"), fx.hull(j.glass), 16))
        for p in m.pieces:
            if p.node.startswith("missile"):
                r = np.hypot(*np.moveaxis(p.p[..., :2] - np.median(p.p.reshape(-1, 3), 0)[:2], -1, 0)).max(1)
                q = fx.thinned(p, 0)
                q.p, q.n, q.uv = ak.simplify(p.p, p.n, p.uv, p.isl, 14, shape=fx.hull(p.p[r < 0.09]))
                out.append(q)
        out += petals
        log("LOD3 shells: " + ", ".join(f"{k[0]} {len(q.p)}/{n}" for q, (_, k, n) in zip(out, j.shells)))
        return out
    # These one-piece wings fall apart at this size, so a thinned solid
    # stands in for it, as on the farthest model.
    solid = [fx.shell_piece(m.pieces, k, p, 64) for p, k, n in j.shells if k == ("wing",) and n >= 20] if level == 2 and j.name in ("f15c", "xf15", "f35a") else []
    for q in solid:
        # Its corners all lie on sharp edges, whose normals would streak it.
        face = np.cross(q.p[:, 1] - q.p[:, 0], q.p[:, 2] - q.p[:, 0])
        q.n = np.repeat((face / np.maximum(np.linalg.norm(face, axis=1, keepdims=True), 1e-12))[:, None], 3, 1)
    whole = bool(solid)
    gone = lambda p: whole and p.node == "fuselage" and p.mat[0] == "wing"  # noqa: E731
    want = [0 if gone(p) or p.close and level != "high" else len(p.p) * (1.0 if isinstance(level, str) else p.lod[level - 1]) for p in m.pieces]
    target = j.d.get("high_tris", TARGET[level]) if level == "high" else TARGET[level]
    if level == "high" and sum(want) <= target:
        return m.pieces
    solid += petals
    room = target - sum(len(q.p) for q in solid)
    goal = room * 0.97
    for _ in range(3):
        k = 1.0
        for _ in range(20):
            n = [0 if w <= 0 else min(len(p.p), max(LEAST[level], w * k)) for w, p in zip(want, m.pieces)]
            k *= goal / sum(n)
        out = [(p, t, slim(p, t, level)) for p, t in zip(m.pieces, n) if t >= 1.5]
        over = sum(len(q.p) for _, _, q in out) - room
        if over <= 0:
            break
        # Some parts cannot be thinned that far; the others make up for them.
        goal -= over
    stuck = [f"{p.node}/{p.mat[0]} {len(q.p)}/{t:.0f}" for p, t, q in out if len(q.p) > 1.4 * t + 4]
    if stuck:
        log(f"LOD{level}, hard to thin: " + ", ".join(stuck))
    return solid + [q for _, _, q in out]


def save_all(j, args, look):
    """Paints the model in the colours of the module `look` and writes it with
    all its levels of detail."""
    m = j.m
    counts = {}
    for p in m.pieces:
        counts[p.mat[0]] = counts.get(p.mat[0], 0) + len(p.p)
    log(f"{sum(counts.values())} triangles: " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items(), key=lambda i: -i[1])))

    size = 1024 if args.preview else 2048
    uniq, scale = fx.atlas_layout(m, size)
    maps = look.paint(j, uniq, scale, size, args.preview, log, fx.FONT)
    save = lambda tag, images, pieces: fx.export(m, os.path.join(args.out_dir, f"{args.jet}_{tag}.glb"), images, pieces, look.SCRIPT)  # noqa: E731
    save("high_master", {k: fx.png(maps[k]) for k in ("albedo", "orm", "normal")}, far_pieces(j, "high"))
    save("potato_master", {"albedo": fx.png(maps["potato"])}, far_pieces(j, "potato"))
    for level in (1, 2, 3):
        far = far_pieces(j, level)
        log(f"LOD{level}: {sum(len(p.p) for p in far)} triangles")
        for tier in ("high", "potato"):
            save(f"{tier}_master_lod{level}", {}, far)


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--jet", required=True, choices=JETS)
    ap.add_argument("--input", required=True)
    ap.add_argument("--cockpit", required=True, help="the F-16C's Potato cockpit")
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--preview", action="store_true", help="half-size textures, few occlusion samples")
    args = ap.parse_args(argv)
    os.makedirs(args.out_dir, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)

    j = Jet(args.jet, args.input)
    m = j.m
    if args.jet == "f15c":
        airframe_f15c(j)
        frame = ("aces_ii", V(0.385, 2.98, 4.42), None)
    else:
        airframe_fa18c(j)
        frame = ("canopy_sill_1", V(0.35, 2.83, 3.38), None)
    log("airframe cut")
    airbrake(j)
    gear(j)
    hook(j)
    canopy(j, *frame)
    crew(j, args.cockpit)
    if j.d["tip"] is not None:
        tip_missiles(j)
    lamps(j)
    import twin_jets_paint

    save_all(j, args, twin_jets_paint)


if __name__ == "__main__":
    main()
