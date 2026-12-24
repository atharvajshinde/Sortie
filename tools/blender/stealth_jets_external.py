#!/usr/bin/env python3
"""Builds the F-22A and F-35A exteriors: source GLB in, prepared High and
Potato GLBs out.

    blender -b --python tools/blender/stealth_jets_external.py -- --jet f22a \
        --input assets/raw/f22a/mgg8/source/unpacked.glb \
        --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir assets/prepared/f22a

Skin, canopy, fins and nozzles come from the CC0 models by mgg8. The landing
gear, gear and weapon bays, their doors, the leading-edge flaps, the F-35's
flaperons and all textures are made here. The source of the F-35 is a model of
the B: `lower_back` takes away the hump of its lift fan, and its fan doors and
markings are left out. Everything else works as in `twin_jets_external.py`,
whose helpers this script shares.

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

import bpy  # noqa: E402
import numpy as np  # noqa: E402
from mathutils import Vector  # noqa: E402

import airframe_kit as ak  # noqa: E402
import f16c_external as fx  # noqa: E402
import stealth_jets_detail as dt  # noqa: E402
import twin_jets_external as tj  # noqa: E402
from airframe_kit import Soup  # noqa: E402
from f16c_external import MID, MIRROR, SIX, V, at, bx, fan, frame_x, frame_z, lathe, log, merge, rot, sheet, tb  # noqa: E402
from twin_jets_external import SIDES, TWO, both, mir  # noqa: E402

# `cg` puts the main wheels where tools/aero/twin_jets.py has them. Each entry
# of `bays` is one weapon bay on the port side with the line between its two
# doors; the other side mirrors it.
JETS = {
    "f22a": dict(
        cg=V(0, 2.05, -1.53), eye=V(0, 2.98, 4.85),
        canopy_hinge=V(0, 2.98, 3.80), canopy_open=-30.0,
        main=dict(pivot=V(1.30, 1.56, -2.45), end=V(1.40, 0.50, -2.33), wheels=[V(1.62, 0.47, -2.33)], radius=0.47, width=0.30, stow=V(0.10, 0.10, 1.0),
                  bay=dict(x0=1.02, x1=1.86, z0=-2.72, z1=-0.84, depth=0.20, split=1.38, swing=(-128, 52)), brace=V(1.25, 1.60, -1.50)),
        nose=dict(pivot=V(0, 1.44, 3.86), end=V(0, 0.29, 3.75), wheels=[V(0, 0.29, 3.75)], radius=0.29, width=0.19, stow=V(0, 0.02, 1.0),
                  bay=dict(x0=-0.24, x1=0.24, z0=3.58, z1=5.34, depth=0.44), brace=V(0, 1.50, 4.75), doors=2),
        bays=dict(main=dict(x0=0.07, x1=0.96, z0=-1.62, z1=2.38, depth=0.52, split=0.52), side=dict(x0=1.24, x1=1.82, z0=-0.62, z1=2.50, depth=0.10, split=1.54)),
        nozzles=[V(0.665, 1.85, -7.45), V(-0.665, 1.85, -7.45)], bore=0.40, duct_front=4.6, tip=None,
        lights=dict(tip=V(6.77, 1.83, -3.85), tip_out=(1, 0, 0), tail=V(0, 1.92, -8.25), beacon=2.2),
        gun=V(-1.62, 2.30, 0.95),
        hardpoints={1: V(1.56, 1.74, 0.96), 2: V(0.29, 1.29, 0.38), 3: V(0.52, 1.36, 0.38), 4: V(0.75, 1.29, 0.38)},
    ),
    "f35a": dict(
        cg=V(0, 1.95, -0.85), eye=V(0, 2.79, 4.22),
        canopy_hinge=V(0, 2.44, 5.86), canopy_open=32.0,
        main=dict(pivot=V(1.30, 1.36, -1.72), end=V(1.50, 0.42, -1.60), wheels=[V(1.72, 0.395, -1.60)], radius=0.395, width=0.27, stow=V(0.05, 0.10, 1.0),
                  bay=dict(x0=1.02, x1=1.74, z0=-1.98, z1=-0.30, depth=0.20, split=1.42, swing=(-104, 44)), brace=V(1.22, 1.40, -0.85)),
        nose=dict(pivot=V(0, 1.42, 4.20), end=V(0, 0.28, 4.30), wheels=[V(0, 0.28, 4.30)], radius=0.28, width=0.18, stow=V(0, 0.02, 1.0),
                  bay=dict(x0=-0.23, x1=0.23, z0=3.96, z1=5.64, depth=0.40), brace=V(0, 1.44, 5.05), doors=2),
        bays=dict(main=dict(x0=0.09, x1=0.94, z0=-2.60, z1=1.42, depth=0.56, split=0.38)),
        nozzles=[V(0, 1.80, -6.36)], bore=0.44, duct_front=3.4, tip=None,
        lights=dict(tip=V(5.33, 1.80, -2.75), tip_out=(1, 0, 0), tail=V(1.12, 1.97, -7.72), beacon=0.9),
        gun=V(1.02, 2.58, 1.10),
        hardpoints={1: V(0.27, 1.20, -0.70), 2: V(0.50, 1.32, -0.60), 3: V(0.74, 1.20, -0.60)},
    ),
}
for _jet in JETS.values():
    # No limit: every small part is kept as it was built.
    _jet["high_tris"] = math.inf
tj.JETS.update(JETS)


# --------------------------------------------------------------------------
# Bodies
# --------------------------------------------------------------------------
def lower_back(j, s):
    """Takes the hump off the F-35B's back: the A has no lift fan behind the
    seat, so there its spine falls away behind the canopy. The skin above the
    shoulders sinks by up to 30 %; the shape was judged against photographs."""
    knee = 2.20 - j.cg[1]
    zs = np.array([-5.6, -4.4, -2.6, 0.4, 1.4, 2.4, 3.35]) - j.cg[2]
    ks = np.array([1.0, 0.82, 0.68, 0.66, 0.68, 0.79, 1.0])
    fine = np.linspace(zs[0], zs[-1], 200)
    curve = fx.monotone(zs, ks, fine)
    slope = np.gradient(curve, fine)
    y, z = s.p[..., 1], s.p[..., 2]
    k = np.interp(z, fine, curve)
    d = np.interp(z, fine, slope, 0, 0)
    up = np.maximum(y - knee, 0)
    high = up > 0
    p, n = s.p.copy(), s.n.copy()
    # Rounded into the shoulder, so that no crease runs along it.
    soft = np.clip(up / 0.25, 0, 1)
    k = 1 - (1 - k) * soft
    p[..., 1] = np.where(high, knee + up * k, y)
    n[..., 1] = np.where(high, n[..., 1] / k, n[..., 1])
    n[..., 2] = np.where(high, n[..., 2] - up * d * soft * n[..., 1], n[..., 2])
    n /= np.maximum(np.linalg.norm(n, axis=-1, keepdims=True), 1e-9)
    return Soup(p, n, s.uv, s.mat)


def cockpit_deck(j, body):
    """Closes the hole that the source has under its canopy with a level deck,
    so that the cockpit's own opening can be cut into it."""
    tree = ak.bvh_of(body)
    low = j.at(j.d["eye"])[1] - 0.80

    def top(x, z):
        h = tree.ray_cast(Vector((x, 4.0, z)), Vector((0, -1, 0)))[0]
        return -9.0 if h is None else h[1]

    zs = np.arange(-1.5, 2.2, 0.06) + j.at(j.d["eye"])[2]
    hole = [z for z in zs if top(0.0, z) < low]
    rows = [[V(x, top(x, hole[0] - 0.06), hole[0] - 0.06) for x in np.linspace(-0.3, 0.3, 9)]]
    for z in hole:
        half = next(x for x in np.arange(0.0, 1.2, 0.01) if top(x, z) > low)
        y = top(half + 0.01, z)
        rows.append([V(x, y, z) for x in np.linspace(-half - 0.01, half + 0.01, 9)])
    end = hole[-1] + 0.06
    rows.append([V(x, top(x, end), end) for x in np.linspace(-0.05, 0.05, 9)])
    p = np.array(sheet(rows, "fus").facing(V(0, 9, rows[0][0][2]) * 1000).p) / 1000
    log(f"cockpit deck from {hole[0]:.2f} to {hole[-1]:.2f}")
    return np.concatenate([body, p])


def weapon_boxes(j):
    return {k: tj.in_frame(j, b) for k, b in j.d["bays"].items()}


def cut_all_bays(j, lo, bodies):
    """Opens gear and weapon bays in the body solids and keeps their doors."""
    j.nose_bay, j.main_bay = tj.in_frame(j, j.d["nose"]["bay"]), tj.in_frame(j, j.d["main"]["bay"])
    j.weapon_bays = weapon_boxes(j)
    j.nose_door = tj.door_panel(j, j.nose_bay)
    j.weapon_doors = {k: [tj.door_panel(j, dict(b, x1=b["split"])), tj.door_panel(j, dict(b, x0=b["split"]))] for k, b in j.weapon_bays.items()}
    b = j.main_bay
    j.main_doors = [tj.door_panel(j, dict(b, x1=b["split"])), tj.door_panel(j, dict(b, x0=b["split"]))]
    boxes = [j.nose_bay] + [q for b in (j.main_bay, *j.weapon_bays.values()) for q in (b, tj.mirrored(b))]
    for k in bodies:
        for b in boxes:
            lo[k] = tj.opened(j, lo[k], b)


def leading_edge(j, lo, key, a, b):
    """Cuts a leading-edge flap out of the port wing and mirrors it."""
    g = j.cg[2]
    cut_flap(j, lo, key, "lef", (a[0], a[1] - g), (b[0], b[1] - g), 1)


def cut_flap(j, lo, key, name, a, b, side):
    m = j.m
    blade = fx.Blade(lo[key], 1, 0)
    rest, flap, flap_x, wing_x, o, ax = fx.cut_surface(blade, a, b, side, 0.002, "innards")
    lo[key], lo[key + "_r"] = rest, mir(rest)
    m.node(f"{name}_L", "root", frame_x(o, ax))
    m.node(f"{name}_R", "root", frame_x(o * V(-1, 1, 1), ax * V(1, -1, -1)))
    q = m.skin(f"{name}_L", flap, "wing", j.wing_field, TWO, edges=True, lod=(0.4, 0.15, 0))
    m.copy(q, f"{name}_R", MIRROR)
    m.copy(m.part(f"{name}_L", flap_x, 0.4, MID), f"{name}_R", MIRROR)
    m.copy(m.part("fuselage", wing_x, 0.4), "fuselage", MIRROR)
    return flap


def airframe_f22a(j):
    m = j.m
    fus = j.pick("boom_1", (0, 2.06, 1.52))
    sting = j.pick("boom_1", (0, 1.92, -7.09))
    boom, boom_r = both(j, "boom_1", (1.26, 1.97, -5.91))
    lip, lip_r = both(j, "boom_1", (1.23, 1.53, 3.29))
    wing, wing_r = both(j, "aileron", (4.25, 2.05, -2.65), 2028)
    fin, fin_r = both(j, "fin_1", (2.10, 3.68, -5.84), 648)
    hi = [fus, sting, boom, boom_r, lip, lip_r, wing, wing_r, fin, fin_r]
    field = m.field = m.field_lazy = ak.NormalField(Soup.join(hi))
    # Where wing and body meet, each must take its own normals.
    j.wing_field = ak.NormalField(Soup.join([wing, wing_r]))
    fields = dict(wing=j.wing_field)
    lo = dict(fus=cockpit_deck(j, ak.decimate(fus.p, 7600)), sting=ak.decimate(sting.p, 300))
    for k, s, n in (("boom", boom, 192), ("lip", lip, 320), ("wing", wing, 1500), ("fin", fin, 520)):
        lo[k] = ak.decimate(s.p, n)
        if k == "fin":
            lo[k] = tj.rooted(lo[k], 0.05)
        lo[k + "_r"] = mir(lo[k])
    # The nozzles are open boxes here; the source shuts them with a wall.
    for sx in (1, -1):
        c = j.at((sx * 0.665, 1.865, 0))
        box = [(V(c[0] - 0.46, 0, 0), V(1, 0, 0)), (V(c[0] + 0.46, 0, 0), V(-1, 0, 0)), (V(0, c[1] - 0.29, 0), V(0, 1, 0)), (V(0, c[1] + 0.29, 0), V(0, -1, 0)),
               (V(0, 0, -7.6 - j.cg[2]), V(0, 0, 1)), (V(0, 0, -5.3 - j.cg[2]), V(0, 0, -1))]
        lo["fus"], wall = ak.carve(lo["fus"], box)
        log(f"nozzle wall: {len(wall)} triangles cut")
    tj.trees(j, list(lo.values()))
    blockers = ak.bvh_of(np.concatenate(list(lo.values())))
    j.uncut = lo["fus"].copy()
    tj.add_shells(j, [(fus.p, ("fus",), 130), (wing.p, ("wing",), 22), (wing_r.p, ("wing",), 22), (fin.p, ("fin",), 12), (fin_r.p, ("fin",), 12), (boom.p, ("fus",), 12), (boom_r.p, ("fus",), 12)])
    cut_all_bays(j, lo, ("fus", "lip", "lip_r"))
    lo["fus"] = tj.cut_cockpit(j, lo["fus"])
    leading_edge(j, lo, "wing", (2.80, -0.42), (6.60, -3.46))
    solids = [(lo["fus"], "fus", field, SIX, 1.0), (lo["sting"], "fus", field, SIX, 1.0)]
    for k, mat, axes in (("boom", "fus", SIX), ("lip", "fus", SIX), ("wing", "wing", TWO), ("fin", "fin", SIDES)):
        solids += [(lo[k], mat, fields.get(k, field), axes, 1.0), (lo[k + "_r"], mat, fields.get(k, field), axes, 1.0)]
    tj.finish_body(j, solids, blockers)
    parts = [tj.flap_node(j, "flap", [j.pick("aileron", (3.69, 2.07, -5.32))], 260, "wing"),
             tj.flap_node(j, "flaperon", [j.pick("aileron", (5.14, 1.98, -4.99))], 220, "wing"),
             tj.flap_node(j, "rudder", [j.pick("fin_1", (2.22, 3.79, -6.66), 392)], 240, "fin", 1, SIDES),
             tj.tailplane(j, [j.pick("aileron", (2.83, 2.15, -7.10))], 620, V(1.55, 2.15, -7.05))]
    for p, mat, n in zip(parts, ("wing", "wing", "fin", "stab"), (6, 4, 4, 12)):
        tj.add_shells(j, [(p, (mat,), n), (mir(p), (mat,), n)])
    for sx in (1, -1):
        m.skin("fuselage", slim_duct(j.pick("inlet", (sx * 1.15, 1.54, 3.58)).p), "duct", None, SIX, density=0.4, lod=MID)
        for c in ((1.58, 2.47, -5.36), (1.64, 2.52, -7.23)):
            m.skin("fuselage", ak.decimate(j.pick("fin_root_fairing_1", V(sx, 1, 1) * c).p, 170), "fus", field, SIDES, density=0.8, lod=MID)
    flat_nozzles(j)


def slim_duct(p):
    """Narrows an intake duct behind its mouth: the sources' ducts stick out
    through the skin in places."""
    q = p.reshape(-1, 3)
    lo, hi = q.min(0), q.max(0)
    k = 1 - 0.17 * np.clip((hi[2] - 0.45 - p[..., 2]) / 0.6, 0, 1)
    c = (lo + hi) / 2
    out = p.copy()
    out[..., 0] = c[0] + (p[..., 0] - c[0]) * k
    out[..., 1] = c[1] + (p[..., 1] - c[1]) * k
    return out


def flat_nozzles(j):
    """Two flaps per engine that swing up and down between fixed side walls,
    with a square hot section in front of them."""
    m = j.m
    c = j.at((0.665, 1.85, 0))
    for name, pieces, y in (("upper", ((0.66, 2.07, -6.80), (0.66, 2.09, -6.80)), 2.13), ("lower", ((0.66, 1.54, -6.95), (0.66, 1.56, -6.95)), 1.56)):
        node = f"nozzle_flap_{name}_L"
        h = j.at((0.665, y, -6.27))
        m.node(node, "root", frame_x(h, (1, 0, 0)))
        p = np.concatenate([j.pick("aces_ii", q).p for q in pieces])
        m.skin(node, p, "flapmetal", None, SIX, density=1.0, lod=(1.0, 0.6, 0.0), deg=30)
        dt.nozzle_flap(j, node, p, name == "upper")
        m.mirror_nodes([node])
        tj.add_shells(j, [(p, ("flapmetal",), 12), (mir(p), ("flapmetal",), 12)])
    for x in (0.17, 1.16):
        q = m.skin("fuselage", j.pick("aces_ii", (x, 1.82, -6.81)).p, "flapmetal", None, SIX, density=0.8, lod=(1.0, 0.5, 0.0), deg=30)
        m.copy(q, "fuselage", MIRROR)
    w, h = 0.47, 0.30
    ring = lambda z, k: [V(c[0] + a * w * k, c[1] + b * h * k, z - j.cg[2]) for a, b in ((-1, -1), (1, -1), (1, 1), (-1, 1), (-1, -1))]  # noqa: E731
    mid = V(c[0], c[1], -6.0 - j.cg[2])
    liner = fx.inward(sheet([ring(-6.66, 0.98), ring(-6.1, 1.0), ring(-5.35, 0.94)], "liner", 20), mid)
    parts = [liner, fan(ring(-5.37, 0.94)[:4], "turbine", (0, 0, -1))]
    for k in (0.35, 0.68):
        parts.append(tb([*ring(-5.75, k)], 0.014, 5, "burner"))
    for a in (-0.5, 0.0, 0.5):
        parts.append(tb([V(c[0] + a * w, c[1] - h, -5.72 - j.cg[2]), V(c[0] + a * w, c[1] + h, -5.72 - j.cg[2])], 0.010, 4, "burner", (False, False)))
    q = m.part("fuselage", merge(*parts), 0.45, MID)
    m.copy(q, "fuselage", MIRROR)


def airframe_f35a(j):
    m = j.m
    fus = lower_back(j, j.pick("boom_1", (0, 1.97, -1.21)))
    fwd = lower_back(j, j.pick("boom_1", (0, 2.00, 4.02)))
    boom, boom_r = both(j, "boom_1", (1.13, 1.96, -6.06))
    lip, lip_r = both(j, "boom_1", (1.33, 1.56, 2.06))
    bump, bump_r = both(j, "boom_1", (0.88, 1.66, 2.92))
    wing, wing_r = both(j, "boom_1", (3.23, 1.80, -1.80))
    fin, fin_r = both(j, "boom_1", (1.80, 3.30, -5.38))
    deck = j.pick("boom_1", (0, 2.84, 3.63))
    hi = [fus, fwd, boom, boom_r, lip, lip_r, bump, bump_r, wing, wing_r, fin, fin_r, deck]
    field = m.field = m.field_lazy = ak.NormalField(Soup.join(hi))
    # Where wing and body meet, each must take its own normals.
    j.wing_field = ak.NormalField(Soup.join([wing, wing_r]))
    fields = dict(wing=j.wing_field)
    lo = dict(fus=ak.decimate(fus.p, 5200), fwd=cockpit_deck(j, ak.decimate(fwd.p, 4400)), deck=ak.decimate(deck.p, 260))
    for k, s, n in (("boom", boom, 700), ("lip", lip, 560), ("bump", bump, 160), ("wing", wing, 1500), ("fin", fin, 560)):
        lo[k] = ak.decimate(s.p, n)
        if k == "fin":
            lo[k] = tj.rooted(lo[k], 0.05)
        lo[k + "_r"] = mir(lo[k])
    # The source's body runs on across the nozzle; that part is open here.
    c = j.at((0, 1.80, 0))
    bore = [(c + 0.525 * V(math.cos(a), math.sin(a), 0), V(-math.cos(a), -math.sin(a), 0)) for a in np.arange(20) * math.pi / 10]
    bore += [(V(0, 0, -7.0 - j.cg[2]), V(0, 0, 1)), (V(0, 0, -4.9 - j.cg[2]), V(0, 0, -1))]
    lo["fus"], wall = ak.carve(lo["fus"], bore)
    log(f"nozzle wall: {len(wall)} triangles cut")
    q = lo["boom"].reshape(-1, 3)
    j.boom_end = q[q[:, 2].argmin()]
    tj.trees(j, list(lo.values()))
    blockers = ak.bvh_of(np.concatenate(list(lo.values())))
    j.uncut = lo["fwd"].copy()
    tj.add_shells(j, [(fus.p, ("fus",), 90), (fwd.p, ("fus",), 60), (wing.p, ("wing",), 24), (wing_r.p, ("wing",), 24), (fin.p, ("fin",), 12), (fin_r.p, ("fin",), 12),
                      (boom.p, ("fus",), 14), (boom_r.p, ("fus",), 14), (lip.p, ("fus",), 12), (lip_r.p, ("fus",), 12)])
    cut_all_bays(j, lo, ("fus", "fwd", "lip", "lip_r", "wing", "wing_r"))
    lo["fwd"] = tj.cut_cockpit(j, lo["fwd"])
    g = j.cg[2]
    leading_edge(j, lo, "wing", (2.36, -0.62), (5.22, -2.42))
    flaperon = cut_flap(j, lo, "wing", "flaperon", (2.02, -3.74 - g), (4.50, -3.40 - g), -1)
    solids = [(lo[k], "fus", field, SIX, 1.0) for k in ("fus", "fwd", "deck")]
    for k, mat, axes in (("boom", "fus", SIX), ("lip", "fus", SIX), ("bump", "fus", SIX), ("wing", "wing", TWO), ("fin", "fin", SIDES)):
        solids += [(lo[k], mat, fields.get(k, field), axes, 1.0), (lo[k + "_r"], mat, fields.get(k, field), axes, 1.0)]
    tj.finish_body(j, solids, blockers)
    parts = [flaperon,
             tj.flap_node(j, "rudder", [j.pick("boom_1", (1.84, 3.41, -6.29))], 260, "fin", 1, SIDES),
             tj.tailplane(j, [j.pick("boom_1", (2.35, 2.11, -6.13))], 620, V(1.35, 2.11, -6.25))]
    for p, mat, n in zip(parts, ("wing", "fin", "stab"), (6, 4, 12)):
        tj.add_shells(j, [(p, (mat,), n), (mir(p), (mat,), n)])
    for sx in (1, -1):
        m.skin("fuselage", slim_duct(ak.decimate(j.pick("intake_1", (sx * 1.31, 1.66, 2.51)).p, 360)), "duct", None, SIX, density=0.4, lod=MID)
    # Window of the sight under the nose.
    sight = ak.decimate(j.pick("boom_1", (0, 1.23, 6.14)).p, 260)
    dt.sight_frame(j, sight)
    m.skin("fuselage", sight, "podglass", None, SIX, density=1.0, lod=MID)
    gun_fairing(j)
    round_nozzle(j)


def round_nozzle(j):
    """The F135's nozzle: fifteen petals, each ending in a point."""
    c, lip = j.at((0, 1.80, 0)), j.at(j.d["nozzles"][0])[2]
    turn = np.linspace(0, 2 * math.pi, 61)

    def ring(r, z, tooth=0.0):
        saw = np.abs((turn / (2 * math.pi) * 15) % 1 - 0.5) * 2
        return [V(c[0] + r * math.cos(a), c[1] + r * math.sin(a), z + tooth * s) for a, s in zip(turn, saw)]

    rows = [ring(0.512, lip + 1.30), ring(0.518, lip + 0.85), ring(0.505, lip + 0.52), ring(0.462, lip, 0.10)]
    inner = [ring(0.446, lip, 0.10), ring(0.480, lip + 0.52), ring(0.470, lip + 1.20)]
    out = sheet(rows, "petal", 40)
    back = fx.inward(sheet([rows[-1], *inner], "petal", 40), V(c[0], c[1], lip + 0.6))
    p = [np.array(q.p).reshape(-1, 3, 3) / 1000 for q in (out, back)]
    face = ak.face_normals(p[0])
    away = np.einsum("ij,ij->i", face, p[0].mean(1) - V(c[0], c[1], lip + 0.6)) < 0
    p[0][away] = p[0][away][:, ::-1]
    tj.nozzles(j, lambda _: [Soup(q, q, q[..., :2]) for q in p])
    dt.round_tiles(j, c, lip)


def gun_fairing(j):
    """The bulge over the port intake that holds the A's cannon."""
    m, g = j.m, j.d["gun"]
    rows = []
    zs = np.linspace(1.75, -1.55, 15)
    for z in zs:
        t = (1.75 - z) / 3.3
        r = 0.21 * math.sin(math.pi * min(max(t, 0.0), 1.0) ** 0.62) ** 0.8 if 0 < t < 1 else 0.0
        row = []
        for a in np.linspace(-1, 1, 9):
            x = g[0] + a * 0.30 * (0.35 + 0.65 * r / 0.21)
            zz = z - j.cg[2]
            y = j.top_y(x, zz)
            row.append(V(x, y - 0.012 + (r * 0.62 + 0.012) * math.cos(a * math.pi / 2) ** 0.8 if abs(a) < 1 else y - 0.012, zz))
        rows.append(row)
    p = sheet(rows, "fus", 60).facing(V(g[0], 9, 0) * 1000)
    m.skin("fuselage", np.array(p.p) / 1000, "fus", None, [(0, 1, 0)], density=1.0, lod=(0.3, 0.1, 0), deg=70)
    z = 1.36 - j.cg[2]
    m.part("fuselage", bx(V(g[0], j.top_y(g[0], z) + 0.095, z), (0.055, 0.045, 0.20), "gun", None, 0.01), 0.6, MID)


# --------------------------------------------------------------------------
# Landing gear
# --------------------------------------------------------------------------
def gear(j):
    """Legs as on the other jets; each main bay has a door on either side."""
    m, nb, mb = j.m, j.nose_bay, j.main_bay
    tj.bay_box(j, nb)
    tj.leg(j, "gear_nose", j.d["nose"], True)
    z = (nb["z0"] + nb["z1"]) / 2
    right, left = ak.carve(j.nose_door, [(V(0, 0, 0), V(1, 0, 0))])
    tj.door(j, "gear_door_nose_L", left, nb["x1"], z, 92)
    tj.door(j, "gear_door_nose_R", right, nb["x0"], z, -92)
    dt.door_detail(j, "gear_door_nose_L", nb, 0.0, nb["x1"], nb["x1"], 2)
    dt.door_detail(j, "gear_door_nose_R", nb, nb["x0"], 0.0, nb["x0"], 2)
    dt.bay_detail(j, nb, tj.bay_top(j, nb), sides=1)
    dt.leg_detail(j, "gear_nose", j.d["nose"], True)
    tj.bay_box(j, mb, (1, -1))
    tj.leg(j, "gear_main_L", j.d["main"], False)
    z = (mb["z0"] + mb["z1"]) / 2
    doors = ("gear_door_main_L", "gear_door_main_L_out")
    for name, skin, x, deg in zip(doors, j.main_doors, (mb["x0"], mb["x1"]), mb["swing"]):
        tj.door(j, name, skin, x, z, deg)
        a, b = (mb["x0"], mb["split"]) if x == mb["x0"] else (mb["split"], mb["x1"])
        dt.door_detail(j, name, mb, a, b, x, 2)
    dt.bay_detail(j, mb, tj.bay_top(j, mb))
    dt.leg_detail(j, "gear_main_L", j.d["main"], False)
    m.mirror_nodes([n for n in m.nodes if n.startswith("gear_main_L") or n in doors])


# --------------------------------------------------------------------------
# Weapon bays
# --------------------------------------------------------------------------
def weapon_bays(j):
    """Lined boxes with two doors each, exported shut."""
    m = j.m
    for k, b in j.weapon_bays.items():
        tj.bay_box(j, b, (1, -1))
        points = [j.at(p) for p in j.d["hardpoints"].values()]
        dt.bay_detail(j, b, tj.bay_top(j, b), [p for p in points if b["x0"] < p[0] < b["x1"]], deep=k == "main")
        z = (b["z0"] + b["z1"]) / 2
        for part, skin, x, deg in (("in", j.weapon_doors[k][0], b["x0"], -86), ("out", j.weapon_doors[k][1], b["x1"], 86 if k == "main" else 112)):
            name = f"bay_{k}_{part}_L"
            hinge = V(x, j.belly_y(x, z), z)
            bind = at(hinge)
            m.node(name, "root", bind, bind, rot((0, 0, 1), math.radians(deg), hinge) @ bind)
            fx.add_door(m, name, skin, [(0, -1, 0)], 0.022, "nac")
            a, c = (b["x0"], b["split"]) if part == "in" else (b["split"], b["x1"])
            dt.door_detail(j, name, b, a, c, x, 3 if c - a > 0.4 else 2)
            m.mirror_nodes([name])


# --------------------------------------------------------------------------
# Canopy and lamps
# --------------------------------------------------------------------------
def canopy(j):
    """One piece of glass with its frame; the F-22's tips up at the front, the
    F-35's at the back."""
    m = j.m
    f22 = j.name == "f22a"
    glass = max(j.src.pieces["canopy"], key=lambda s: len(s.p))
    n, c = ak.face_normals(glass.p), glass.p.mean(1)
    sill = np.quantile(c[:, 1], 0.10)
    dome = glass.p[(n[:, 1] > -0.05) | (c[:, 1] > sill + 0.12)]
    v, f = ak.weld(dome)
    lab = ak.components(f, len(v))
    dome = ak.decimate(dome[lab == np.bincount(lab).argmax()], 1100)
    hinge = j.at(j.d["canopy_hinge"])
    fr = frame_x(hinge, (1, 0, 0))
    m.node("canopy", "root", fr, alt=rot((1, 0, 0), math.radians(j.d["canopy_open"]), hinge) @ fr)
    q = m.skin("canopy", dome, "glass", ak.NormalField(glass), [(0, 1, 0)], density=0.15, lod=(0.3, 0.08, 0.02))
    q.glass = True
    j.glass = glass.p
    dt.canopy_latches(j, dome)
    rails = [("aces_ii", (0.31, 2.78, 5.28), 320), ("aces_ii", (-0.31, 2.78, 5.28), 320)] if f22 else [("bearing_0", (0.47, 2.48, 4.80), 240), ("bearing_0", (-0.47, 2.48, 4.80), 240), ("bearing_0", (0, 2.85, 3.80), 320)]
    for mesh, centre, tris in rails:
        m.skin("canopy", ak.decimate(j.pick(mesh, centre, tris).p, 260), "frame", None, SIX, density=0.6, lod=MID)
    if f22:
        return
    # The bow under the F-35's glass, ahead of the pilot.
    tree = ak.bvh_of(glass.p)
    z = 5.04 - j.cg[2]
    base = j.at((0, 2.44, 0))[1]
    arc = []
    for a in np.linspace(0, math.pi, 23):
        o, d = V(0, base, z), V(math.cos(a), math.sin(a), 0)
        h = tree.ray_cast(Vector(o + d * 2), Vector(-d))[0]
        if h is not None:
            arc.append(np.array(h))
    arc = np.array(arc)
    c = arc.mean(0)
    rows = [[q + fx.unit(q - c) * o + V(0, 0, s) for q in arc] for o, s in ((-0.040, 0.030), (-0.006, 0.030), (-0.006, -0.030), (-0.040, -0.030), (-0.040, 0.030))]
    m.part("canopy", sheet(rows, "frame", 30), 0.6, (0.5, 0.2, 0))


def lamps(j):
    """Position lights and beacon; also the points the game reads."""
    m, d, l = j.m, j.d, j.d["lights"]
    tip, tail = j.at(l["tip"]), j.at(l["tail"])
    tip[1] = (j.belly_y(tip[0] - 0.04, tip[2]) + j.top_y(tip[0] - 0.04, tip[2])) / 2
    if j.name == "f35a":
        # On the very end of the port tail boom.
        tail = j.boom_end + V(0, 0, 0.01)
    b = V(0, 0, l["beacon"]) - V(0, 0, j.cg[2])
    b[1] = j.top_y(0, b[2])
    for sx, lens in ((1, "red"), (-1, "green")):
        m.part("fuselage", lathe([(0.030, -0.02), (0.028, 0.004), (0.015, 0.012), (0.0005, 0.015)], 12, lens, frame_z(tip * V(sx, 1, 1), np.array(l["tip_out"]) * V(sx, 1, 1), (0, 0, 1))), 0.8)
    m.part("fuselage", lathe([(0.028, -0.01), (0.024, 0.012), (0.0005, 0.022)], 12, "white_lamp", frame_z(tail, (0, 0, -1))), 0.8)
    m.part("fuselage", merge(lathe([(0.050, -0.010), (0.048, 0.004), (0.036, 0.006)], 16, "steel", frame_z(b, (0, 1, 0))),
                             lathe([(0.035, 0.004), (0.030, 0.016), (0.0005, 0.024)], 16, "red", frame_z(b, (0, 1, 0)))), 0.8)
    n = [j.at(q) for q in d["nozzles"]]
    nose, main = j.at(d["nose"]["wheels"][0]), j.at(d["main"]["wheels"][0])
    ground, wing_y = -j.cg[1], tip[1]
    e = {
        "cg": (0, 0, 0), "eye_point_cockpit": j.at(d["eye"]),
        **{f"nozzle_center_{i}": q for i, q in enumerate(n)}, **{f"afterburner_plume_{i}": q for i, q in enumerate(n)},
        "contrail_L": tip + V(0, 0, -0.5), "contrail_R": (tip + V(0, 0, -0.5)) * V(-1, 1, 1), "gun_muzzle_0": j.at(d["gun"]),
        "wheel_contact_nose": (0, ground, nose[2]), "wheel_contact_main_L": (main[0], ground, main[2]), "wheel_contact_main_R": (-main[0], ground, main[2]),
        "countermeasure_dispenser": (0.45, ground + 1.35, -3.2), "landing_light": (0, ground + 0.95, nose[2] + 0.2),
        "nav_light_L": tip, "nav_light_R": tip * V(-1, 1, 1), "nav_light_tail": tail - V(0, 0, 0.03), "beacon": b + V(0, 0.02, 0),
        "damage_smoke_engine": n[0] * V(0, 1, 1) + V(0, 0.3, 1.2), "damage_smoke_wing_L": (2.8, wing_y, -1.0), "damage_smoke_wing_R": (-2.8, wing_y, -1.0),
        "rig_hinged": (0, 0, 0),
    }
    if j.name == "f22a":
        # Half the width and height of the square flame.
        e["nozzle_half_size"] = (0.46, 0.20, 0.0)
    # `stores.ron` holds the same points; a test compares them.
    count = len(d["hardpoints"])
    for k, p in d["hardpoints"].items():
        e[f"hardpoint_{k}"] = j.at(p)
        e[f"hardpoint_{2 * count + 1 - k}"] = j.at(p) * V(-1, 1, 1)
    for k, v in e.items():
        m.node(k, "root", at(np.array(v, float)))
        if k.startswith(("hardpoint", "wheel", "nozzle", "eye")):
            log(f"{k}: ({v[0]:.3f}, {v[1]:.3f}, {v[2]:.3f})")
    log(f"belly {-min(j.belly_y(0, z) for z in np.linspace(-3, 3, 13)):.2f} m below the CG")


def build(name, path, cockpit):
    j = tj.Jet(name, path)
    (airframe_f22a if name == "f22a" else airframe_f35a)(j)
    log("airframe cut")
    gear(j)
    weapon_bays(j)
    canopy(j)
    tj.crew(j, cockpit)
    lamps(j)
    (dt.fittings_f22a if name == "f22a" else dt.fittings_f35a)(j)
    return j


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
    j = build(args.jet, args.input, args.cockpit)
    import stealth_jets_paint

    tj.save_all(j, args, stealth_jets_paint)


if __name__ == "__main__":
    main()
