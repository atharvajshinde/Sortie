#!/usr/bin/env python3
"""Builds the exterior of the Tejas Mk 1: source GLB in, prepared High and
Potato GLBs out.

    blender -b --python tools/blender/tejas_external.py -- --jet tejas \
        --input assets/raw/tejas/mgg8/source/unpacked.glb \
        --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir assets/prepared/tejas

Skin, canopy, fin, rudder, elevons and refuelling probe come from the CC0 model
by mgg8. The landing gear, its bays and doors, the slats, the moving nozzle, the
pylons and all textures are made here. The rest works as in
`twin_jets_external.py`, whose helpers this script shares.

The jet has no tailplane. Its inner elevons are the nodes `stabilator_*` and the
outer ones `flaperon_*`, the names the game moves; both turn by the same angle.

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
import cockpit_kit as ck  # noqa: E402
import f16c_external as fx  # noqa: E402
import moving_nozzles  # noqa: E402
import stealth_jets_external as sj  # noqa: E402
import twin_jets_external as tj  # noqa: E402
from airframe_kit import Soup  # noqa: E402
from f16c_external import MID, MIRROR, SIX, V, at, frame_x, frame_z, lathe, log, merge, rot, sheet, unit  # noqa: E402
from twin_jets_external import SIDES, TWO, both, mir  # noqa: E402

JETS = {
    "tejas": dict(
        cg=V(0, 1.62, -1.22), eye=V(0, 2.46, 2.50),
        canopy_cut=2.90, canopy_hinge=V(-0.40, 2.06, 2.20), canopy_open=72.0,
        main=dict(pivot=V(0.66, 1.16, -1.62), end=V(0.90, 0.31, -1.76), wheels=[V(1.08, 0.29, -1.76)], radius=0.29, width=0.19, stow=V(-0.10, 0.04, 1.0),
                  bay=dict(x0=0.34, x1=0.80, z0=-1.92, z1=-0.52, depth=0.34), brace=V(0.50, 1.16, -0.95)),
        nose=dict(pivot=V(0, 1.12, 2.42), end=V(0, 0.20, 2.59), wheels=[V(0.105, 0.20, 2.59), V(-0.105, 0.20, 2.59)], radius=0.20, width=0.13, stow=V(0, 0.03, 1.0),
                  bay=dict(x0=-0.19, x1=0.19, z0=2.26, z1=3.62, depth=0.34), brace=V(0, 1.16, 3.05), doors=2),
        nozzles=[V(0, 1.63, -6.60)], bore=0.33, duct_front=1.45, tip=None,
        lights=dict(tip=V(4.06, 1.64, -4.17), tail=V(0, 4.10, -6.52), beacon=-2.95),
        # The twin 23 mm gun lies under the starboard intake.
        gun=V(-0.42, 1.02, 0.95),
        hardpoints={1: V(3.74, 1.40, -3.30), 2: V(2.64, 1.28, -2.40), 3: V(1.57, 1.24, -1.30), 4: V(0, 0.84, 0.24)},
    ),
}
tj.JETS.update(JETS)
# The F404's twelve petals, as on the F/A-18C.
moving_nozzles.SHAPES["tejas"] = dict(count=12, hinge=-5.98, root=0.400, narrow=0.27, wide=0.39, collar=-6.00, depth=1.10, links=False, single=True)


def airframe(j):
    m = j.m
    skin = "actuator_1_0"
    fus = j.pick(skin, (0, 1.79, 0.20))
    deck = j.pick(skin, (0, 2.42, 0.92))
    chute = j.pick(skin, (0, 2.26, -5.21))
    nac, nac_r = both(j, skin, (0.60, 1.43, -2.50))
    lip, lip_r = both(j, skin, (0.76, 1.47, 1.07))
    wing, wing_r = both(j, skin, (2.19, 1.81, -1.45))
    fin, top = j.pick(skin, (0, 3.13, -4.78)), j.pick(skin, (0, 4.13, -5.90))
    hi = [fus, deck, chute, nac, nac_r, lip, lip_r, wing, wing_r, fin, top]
    field = m.field = m.field_lazy = ak.NormalField(Soup.join(hi))
    # Where wing and body meet, each must take its own normals.
    j.wing_field = ak.NormalField(Soup.join([wing, wing_r]))
    lo = dict(fus=ak.decimate(fus.p, 8200), deck=ak.decimate(deck.p, 900), chute=ak.decimate(chute.p, 900))
    for k, s, n in (("nac", nac, 2300), ("lip", lip, 620), ("wing", wing, 1900)):
        lo[k] = ak.decimate(s.p, n)
        lo[k + "_r"] = mir(lo[k])
    lo["fin"], lo["top"] = tj.rooted(ak.decimate(fin.p, 640), 0.05), ak.decimate(top.p, 300)
    tj.trees(j, list(lo.values()))
    blockers = ak.bvh_of(np.concatenate(list(lo.values())))
    j.uncut = lo["fus"].copy()
    tj.add_shells(j, [(fus.p, ("fus",), 110), (deck.p, ("fus",), 12), (chute.p, ("fus",), 14), (nac.p, ("nac",), 26), (nac_r.p, ("nac",), 26),
                      (wing.p, ("wing",), 26), (wing_r.p, ("wing",), 26), (fin.p, ("fin",), 14), (top.p, ("fin",), 10), (lip.p, ("nac",), 12), (lip_r.p, ("nac",), 12)])
    tj.cut_bays(j, lo)
    # The opening, and the coaming round it, follow this jet's narrower canopy.
    fx.OPENING = [(x, z - tj.cockpit_shift(j)[2]) for x, z in OPENING]
    lo["fus"], lo["deck"] = tj.cut_cockpit(j, lo["fus"]), tj.cut_cockpit(j, lo["deck"])
    sj.leading_edge(j, lo, "wing", (1.72, 0.10), (3.72, -3.28))
    solids = [(lo[k], "fus", field, SIX, 1.0) for k in ("fus", "deck", "chute")]
    for k, mat, axes, f in (("nac", "nac", SIX, field), ("lip", "nac", SIX, field), ("wing", "wing", TWO, j.wing_field)):
        solids += [(lo[k], mat, f, axes, 1.0), (lo[k + "_r"], mat, f, axes, 1.0)]
    solids += [(lo["fin"], "fin", field, SIDES, 1.0), (lo["top"], "fin", field, SIDES, 1.0)]
    tj.finish_body(j, solids, blockers)

    parts = [tj.flap_node(j, "stabilator", [j.pick(skin, (1.44, 1.56, -4.35))], 300, "wing"),
             tj.flap_node(j, "flaperon", [j.pick(skin, (3.02, 1.58, -4.26))], 300, "wing")]
    for p in parts:
        tj.add_shells(j, [(p, ("wing",), 6), (mir(p), ("wing",), 6)])
    rudder(j, j.pick(skin, (0, 3.17, -5.97)))
    fittings(j, skin)
    moving_nozzles.build(j, lambda _: j.pick("adp_1", (0, 1.63, -5.79), 576))


# Inner edge of the source's canopy frame: half-width and place ahead of the CG,
# from the middle behind the seat to the middle in front.
OPENING = [(0, 2.84), (0.28, 2.84), (0.338, 2.88), (0.364, 3.13), (0.381, 3.43), (0.380, 3.73), (0.365, 4.18), (0.340, 4.47),
           (0.322, 4.62), (0.290, 4.77), (0.258, 4.92), (0.190, 5.07), (0.10, 5.14), (0, 5.15)]


def rudder(j, s):
    """One rudder, hinged on its front edge."""
    m = j.m
    a, b = tj.front_edge(s.p, 1)
    m.node("rudder", "root", frame_x((a + b) / 2, unit(b - a), (1, 0, 0)))
    m.skin("rudder", ak.decimate(s.p, 260), "fin", ak.NormalField(s), SIDES, edges=True, lod=(0.35, 0.12, 0))
    tj.add_shells(j, [(s.p, ("fin",), 6)])


def fittings(j, skin):
    """What the source has that only needs a coat of paint."""
    m = j.m
    for sx in (1, -1):
        m.skin("fuselage", ak.decimate(j.pick("intake_1", (sx * 0.76, 1.47, 0.79)).p, 420), "duct", None, SIX, density=0.4, lod=MID)
        for c, n in (((3.55, 1.52, -3.97), 120), ((2.75, 1.49, -3.97), 120), ((1.25, 1.44, -3.97), 120), ((4.03, 1.59, -4.09), 200)):
            m.skin("fuselage", ak.decimate(j.pick(skin, V(sx, 1, 1) * c).p, n), "wing", None, SIX, density=0.7, lod=MID)
        m.skin("fuselage", j.pick(skin, (sx * 0.53, 1.48, 1.59)).p, "nac", None, SIDES, density=0.8, lod=MID)
        m.skin("fuselage", j.pick(skin, (sx * 0.52, 1.48, 1.33)).p, "nac", None, SIDES, density=0.8, lod=MID)
    m.skin("fuselage", j.pick("adp_1", (-0.46, 2.34, 4.74)).p, "black", None, SIX, density=0.8, lod=(1.0, 0.4, 0))
    m.skin("fuselage", ak.decimate(j.pick("adp_1", (0, 1.49, 6.43)).p, 90), "probe", None, SIX, density=0.8, lod=MID)
    m.skin("fuselage", j.pick(skin, (0, 4.10, -5.51)).p, "antenna", None, SIDES, density=0.8, lod=MID)
    m.skin("fuselage", j.pick(skin, (0, 2.58, -2.95)).p, "antenna", None, SIX, density=0.8, lod=MID)
    for k in (1, 2, 3):
        pylon(j, k)


def pylon(j, k):
    """Wing pylon; the outermost one is a launch rail."""
    p = j.at(j.d["hardpoints"][k])
    x, rail = p[0], k == 1
    length, width = (1.50, 0.07) if rail else (2.05, 0.10)
    za, zb = p[2] + length / 2, p[2] - length / 2
    hit = lambda z: j.body_tree.ray_cast(Vector((x, -3.0, z)), Vector((0, 1, 0)))[0]  # noqa: E731
    # Above it the wing ends ahead of the elevons and behind the slats' edge.
    over = [z for z in np.linspace(zb, za, 60) if hit(z) is not None]
    back, front = over[0] + 0.03, over[-1] - 0.06
    under = lambda z: hit(min(max(z, back), front))[1]  # noqa: E731
    rings = []
    for y, a, b, w in ((None, front, back, width), (p[1] + 0.06, za - 0.04, zb + 0.03, width), (p[1], za - 0.16, zb + 0.12, width * 0.8)):
        ring = []
        for dx, z in ((0, a), (w * 0.5, a - 0.30), (w * 0.5, b + 0.30), (0.004, b), (-0.004, b), (-w * 0.5, b + 0.30), (-w * 0.5, a - 0.30)):
            ring.append(V(x + dx, under(z) + 0.02 if y is None else y, z) * 1000)
        rings.append(ring + [ring[0]])
    q = j.m.part("fuselage", ck.loft(rings, "rail" if rail else "tankfin", (False, True), 25), 0.6, (0.4, 0.15, 0))
    j.m.copy(q, "fuselage", MIRROR)


def canopy(j):
    """Fixed windscreen, and a hood that swings open to starboard."""
    m = j.m
    glass = max(j.src.pieces["canopy"], key=lambda s: len(s.p))
    n, c = ak.face_normals(glass.p), glass.p.mean(1)
    outward = np.einsum("ij,ij->i", n, c - np.array([0, c[:, 1].min(), 0]) * 1.0 - V(0, 0, 1) * c[:, 2:3])
    v, f = ak.weld(glass.p[outward > 0])
    lab = ak.components(f, len(v))
    dome = glass.p[outward > 0][lab == np.bincount(lab).argmax()]
    dome = ak.decimate(dome, 1100)
    cut = j.d["canopy_cut"] - j.cg[2]
    planes = [(V(0, 0, cut), V(0, 0, -1))]
    fixed, moving = ak.carve(dome, planes)
    hinge = j.at(j.d["canopy_hinge"])
    fr = frame_z(hinge, (0, 0, 1))
    m.node("canopy", "root", fr, alt=rot((0, 0, 1), math.radians(j.d["canopy_open"]), hinge) @ fr)
    field = ak.NormalField(glass)
    for node, p in (("canopy", moving), ("fuselage", fixed)):
        q = m.skin(node, p, "glass", field, [(0, 1, 0)], density=0.15, lod=(0.3, 0.08, 0.02))
        q.glass = True
    j.glass = glass.p
    for sx in (1, -1):
        front, back = ak.carve(ak.decimate(j.pick("adp_1", (sx * 0.30, 2.18, 2.77)).p, 190), planes)
        m.skin("canopy", back, "frame", None, SIX, density=0.6, lod=MID)
        m.skin("fuselage", front, "frame", None, SIX, density=0.6, lod=MID)
    tree = ak.bvh_of(glass.p)
    base = j.at((0, 2.10, 0))[1]
    for node, z, half in (("canopy", cut - 0.03, 0.028), ("fuselage", cut + 0.025, 0.020), ("canopy", j.at((0, 0, 1.72))[2], 0.034)):
        arc = []
        for a in np.linspace(0, math.pi, 25):
            o, d = V(0, base, z), V(math.cos(a), math.sin(a), 0)
            h = tree.ray_cast(Vector(o + d * 2), Vector(-d))[0]
            if h is not None:
                arc.append(np.array(h))
        arc = np.array(arc)
        mid = arc.mean(0)
        rows = [[q + unit(q - mid) * o + V(0, 0, s) for q in arc] for o, s in ((-0.030, half), (0.005, half), (0.005, -half), (-0.030, -half), (-0.030, half))]
        m.part(node, sheet(rows, "frame", 30), 0.6, (0.5, 0.2, 0))


def lamps(j):
    """Position lights and beacon; also the points the game reads."""
    m, d, l = j.m, j.d, j.d["lights"]
    tip, tail = j.at(l["tip"]), j.at(l["tail"])
    b = V(0, 0, l["beacon"]) - V(0, 0, j.cg[2])
    b[1] = j.top_y(0, b[2])
    for sx, lens in ((1, "red"), (-1, "green")):
        m.part("fuselage", lathe([(0.030, -0.02), (0.028, 0.006), (0.015, 0.018), (0.0005, 0.022)], 12, lens, frame_z(tip * V(sx, 1, 1), (sx, 0, 0), (0, 0, 1))), 0.8)
    m.part("fuselage", lathe([(0.028, -0.01), (0.024, 0.012), (0.0005, 0.022)], 12, "white_lamp", frame_z(tail, (0, 0, -1))), 0.8)
    m.part("fuselage", merge(lathe([(0.050, -0.010), (0.048, 0.006), (0.036, 0.008)], 16, "steel", frame_z(b, (0, 1, 0))),
                             lathe([(0.035, 0.006), (0.030, 0.024), (0.0005, 0.038)], 16, "red", frame_z(b, (0, 1, 0)))), 0.8)
    n = j.at(d["nozzles"][0])
    nose, main = j.at(d["nose"]["wheels"][0]), j.at(d["main"]["wheels"][0])
    ground, wing_y = -j.cg[1], tip[1]
    e = {
        "cg": (0, 0, 0), "eye_point_cockpit": j.at(d["eye"]), "nozzle_center_0": n, "afterburner_plume": n,
        "contrail_L": tip + V(0, 0, -0.4), "contrail_R": (tip + V(0, 0, -0.4)) * V(-1, 1, 1), "gun_muzzle_0": j.at(d["gun"]),
        "wheel_contact_nose": (0, ground, nose[2]), "wheel_contact_main_L": (main[0], ground, main[2]), "wheel_contact_main_R": (-main[0], ground, main[2]),
        "countermeasure_dispenser": (0.35, ground + 1.15, -2.6), "landing_light": (0, ground + 0.75, nose[2] + 0.2),
        "nav_light_L": tip, "nav_light_R": tip * V(-1, 1, 1), "nav_light_tail": tail - V(0, 0, 0.03), "beacon": b + V(0, 0.03, 0),
        "damage_smoke_engine": n + V(0, 0.3, 1.2), "damage_smoke_wing_L": (1.9, wing_y, -1.0), "damage_smoke_wing_R": (-1.9, wing_y, -1.0),
        "rig_hinged": (0, 0, 0),
    }
    # `stores.ron` holds the same points; a test compares them.
    for k, p in d["hardpoints"].items():
        e[f"hardpoint_{k}"] = j.at(p)
        if p[0] > 0.01:
            e[f"hardpoint_{8 - k}"] = j.at(p) * V(-1, 1, 1)
    for k, v in e.items():
        m.node(k, "root", at(np.array(v, float)))
        if k.startswith(("hardpoint", "wheel", "nozzle", "eye")):
            log(f"{k}: ({v[0]:.3f}, {v[1]:.3f}, {v[2]:.3f})")
    log(f"belly {-min(j.belly_y(0, z) for z in np.linspace(-3, 3, 13)):.2f} m below the CG")


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--jet", default="tejas", choices=JETS)
    ap.add_argument("--input", required=True)
    ap.add_argument("--cockpit", required=True, help="the F-16C's Potato cockpit")
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--preview", action="store_true", help="half-size textures, few occlusion samples")
    args = ap.parse_args(argv)
    os.makedirs(args.out_dir, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    j = tj.Jet(args.jet, args.input)
    airframe(j)
    log("airframe cut")
    tj.gear(j)
    canopy(j)
    tj.crew(j, args.cockpit)
    lamps(j)
    import tejas_paint

    tj.save_all(j, args, tejas_paint)


if __name__ == "__main__":
    main()
