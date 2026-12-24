#!/usr/bin/env python3
"""Builds the F-16C exterior: source GLB in, prepared High and Potato GLBs out.

    python f16c_external.py --input assets/raw/f16c/mgg8/source/...glb \
        --cockpit data/aircraft/f16c/f16c_cockpit_potato.glb --out-dir assets/prepared/f16c

Runs under `blender --background --python` or the `bpy` module. The airframe
skin comes from the CC0 model by mgg8; gear, bays, nozzle, intake duct, pilot,
missiles, control-surface edges and all texturing are made here.

Frame: +X port, +Y up, +Z forward, metres, origin at the sim's CG. The source
is moved so that its main wheels sit on the sim's main-gear contact points.

Rig conventions read by `crates/sortie-render/src/rig.rs`:
  * a moving node's origin lies on its hinge and its local +X is the hinge line;
  * `<node>_alt` holds the other end of a two-position part (stowed gear, closed
    door, open canopy), `<node>_aim` a point a brace keeps pointing at;
  * oleo nodes slide along local +Y.
"""

from __future__ import annotations

import argparse
import io
import math
import os
import sys
import time

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import bmesh  # noqa: E402
import bpy  # noqa: E402
from mathutils import Vector  # noqa: E402
from PIL import Image, ImageDraw, ImageFont  # noqa: E402

import airframe_kit as ak  # noqa: E402
import cockpit_kit as ck  # noqa: E402
from airframe_kit import Soup  # noqa: E402

# Source position of the sim's CG: main wheels at z = -0.65, ground 1.92 below.
SOURCE_CG = np.array([0.0, 1.92, -0.975])
FONT = os.path.join(HERE, "..", "..", "data", "fonts", "src", "B612-Bold.ttf")
MIRROR = np.diag([-1.0, 1.0, 1.0, 1.0])
T0 = time.time()


def log(msg: str) -> None:
    print(f"[{time.time() - T0:6.1f}s] {msg}", flush=True)


# --------------------------------------------------------------------------
# Small vector helpers
# --------------------------------------------------------------------------
def V(*c):
    return np.array(c, float)


def unit(v):
    return np.asarray(v, float) / np.linalg.norm(v)


def frame_x(origin, x, up=(0, 1, 0)):
    """Frame at `origin` whose local +X runs along `x`."""
    x = unit(x)
    z = np.cross(x, up)
    z = unit(z)
    m = np.eye(4)
    m[:3, 0], m[:3, 1], m[:3, 2], m[:3, 3] = x, np.cross(z, x), z, origin
    return m


def frame_y(origin, y, fwd=(0, 0, 1)):
    y = unit(y)
    x = unit(np.cross(y, fwd))
    m = np.eye(4)
    m[:3, 0], m[:3, 1], m[:3, 2], m[:3, 3] = x, y, np.cross(x, y), origin
    return m


def frame_z(origin, z, up=(1, 0, 0)):
    z = unit(z)
    y = unit(np.cross(z, up))
    m = np.eye(4)
    m[:3, 0], m[:3, 1], m[:3, 2], m[:3, 3] = np.cross(y, z), y, z, origin
    return m


def rot(axis, rad, at=(0, 0, 0)):
    axis = unit(axis)
    k = np.array([[0, -axis[2], axis[1]], [axis[2], 0, -axis[0]], [-axis[1], axis[0], 0]])
    r = np.eye(3) + math.sin(rad) * k + (1 - math.cos(rad)) * k @ k
    m = np.eye(4)
    m[:3, :3] = r
    m[:3, 3] = np.array(at) - r @ np.array(at)
    return m


def shortest(a, b):
    a, b = unit(a), unit(b)
    c = np.cross(a, b)
    s = np.linalg.norm(c)
    return np.eye(4) if s < 1e-9 else rot(c / s, math.atan2(s, a @ b))


def at(origin):
    m = np.eye(4)
    m[:3, 3] = origin
    return m


def pt(m, p):
    return (m @ np.append(p, 1.0))[:3]


# --------------------------------------------------------------------------
# Parts in metres, on top of the millimetre primitives of cockpit_kit
# --------------------------------------------------------------------------
def tb(path, r, seg, mat, caps=(True, True)):
    r = np.asarray(r, float) * 1000
    return ck.tube(np.array(path, float) * 1000, float(r) if r.ndim == 0 else r, seg, mat, caps)


def lathe(profile, seg, mat, m=None, deg=40.0):
    """Revolves (radius, z) metres about z, then places it with `m`."""
    part = ck.lathe([(a * 1000, b * 1000) for a, b in profile], seg, mat, deg)
    return part if m is None else put(part, m)


def put(part, m):
    q = m.copy()
    q[:3, 3] *= 1000
    part.xform(q)
    return part.flip() if np.linalg.det(m[:3, :3]) < 0 else part


def bx(c, size, mat, m=None, chamfer=0.0):
    w, h, d = (s * 1000 for s in size)
    p = ck.box(w, h, d, mat, chamfer * 1000)
    ck.polygon([(x, y) for x, y in ck.rect(w, h)], 0.0, mat, p)
    for k in (-1, -2):
        p.p[k], p.uv[k] = p.p[k][::-1].copy(), p.uv[k][::-1].copy()
    p.moved(z=-d / 2)
    f = np.eye(4) if m is None else m.copy()
    f[:3, 3] = np.asarray(c) if m is None else pt(m, c)
    return put(p, f)


def sheet(rows, mat, deg=40.0):
    return ck.grid(np.array(rows, float) * 1000, mat, smooth_deg=deg)


def fan(points, mat, normal):
    """Flat polygon through coplanar 3D points, facing `normal`."""
    p = np.array(points, float)
    n = unit(normal)
    x = unit(np.cross((0, 1, 0) if abs(n[1]) < 0.9 else (1, 0, 0), n))
    y = np.cross(n, x)
    c = p.mean(0)
    part = ck.polygon([((q - c) @ x * 1000, (q - c) @ y * 1000) for q in p], 0.0, mat)
    m = np.eye(4)
    m[:3, 0], m[:3, 1], m[:3, 2], m[:3, 3] = x, y, n, c
    return put(part, m)


def merge(*parts):
    out = ck.Part()
    for p in parts:
        out.merge(p)
    return out


# --------------------------------------------------------------------------
# The model under construction
# --------------------------------------------------------------------------
SKIN_LOD = (0.27, 0.075, 0.016)
FINE = (0.0, 0.0, 0.0)
MID = (0.35, 0.0, 0.0)
SIX = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)]


class Node:
    def __init__(self, parent, bind, rest, alt):
        self.parent, self.bind, self.rest, self.alt = parent, bind, rest, alt


class Piece:
    __slots__ = ("node", "p", "n", "uv", "isl", "mat", "density", "lod", "glass", "source", "matrix", "edge", "close", "flat")


class Model:
    def __init__(self):
        self.nodes = {}
        self.pieces = []
        # Set while parts are added that only the High LOD0 shows.
        self.close = False
        self.node("root", None, np.eye(4))
        self.node("fuselage", "root", np.eye(4))

    def node(self, name, parent, bind, rest=None, alt=None):
        """`bind` is the pose the geometry is given in, `rest` the exported
        pose and `alt` the other end of the travel (all in airframe space)."""
        self.nodes[name] = Node(parent, bind, bind if rest is None else rest, alt)

    def skin(self, node, p, mat, field=None, axes=SIX, density=1.0, lod=SKIN_LOD, deg=35.0, edges=False):
        if not len(p):
            return None
        q = Piece()
        q.close, q.flat = self.close, None
        q.node, q.p, q.density, q.lod, q.glass = node, p, density, lod, False
        q.source, q.matrix = None, np.eye(4)
        q.n = ak.smooth_normals(p, deg)
        if field is not None:
            inner = (p * 0.96 + p.mean(1, keepdims=True) * 0.04).reshape(-1, 3)
            f = field.lookup(inner, np.repeat(ak.face_normals(p), 3, 0)).reshape(-1, 3, 3)
            ok = np.linalg.norm(f, axis=2) > 0.5
            q.n[ok] = f[ok]
        q.isl = ak.chart_labels(p, axes)
        q.uv = ak.unwrap(p, q.isl)
        q.mat = np.array([mat] * len(p))
        q.edge = boundary(p) if edges else np.zeros((len(p), 3), bool)
        self.pieces.append(q)
        return q

    def part(self, node, part, density=1.0, lod=FINE):
        if not part.p:
            return None
        q = Piece()
        q.close, q.flat = self.close, None
        q.node, q.density, q.lod, q.glass = node, density, lod, False
        q.source, q.matrix = None, np.eye(4)
        q.p = np.array(part.p) / 1000
        q.n = part.normals()
        q.uv = np.array(part.uv) / 1000
        q.isl = np.array(part.chart)
        q.mat = np.array(part.mat)
        q.edge = np.zeros((len(q.p), 3), bool)
        self.pieces.append(q)
        return q

    def copy(self, piece, node, m):
        """Another placement that shares `piece`'s texels."""
        q = Piece()
        for k in Piece.__slots__:
            setattr(q, k, getattr(piece, k))
        q.node, q.source, q.matrix = node, piece, m
        q.p = piece.p @ m[:3, :3].T + m[:3, 3]
        q.n = piece.n @ m[:3, :3].T
        if np.linalg.det(m[:3, :3]) < 0:
            q.p, q.n = q.p[:, ::-1], q.n[:, ::-1]
        self.pieces.append(q)
        return q

    def mirror_nodes(self, names):
        for a in names:
            n = self.nodes[a]

            def mm(m):
                return None if m is None else MIRROR @ m @ MIRROR

            b = swap(a)
            self.nodes[b] = Node(swap(n.parent), mm(n.bind), mm(n.rest), mm(n.alt))
        for p in list(self.pieces):
            if p.node in names:
                self.copy(p, swap(p.node), MIRROR)


def swap(name):
    if name.endswith("_L"):
        return name[:-2] + "_R"
    return name.replace("_L_", "_R_")


def boundary(p):
    """Marks corner edges (k, k+1) that belong to one face only."""
    _, f = ak.weld(p)
    count = {}
    for tri in f.tolist():
        for k in range(3):
            e = (tri[k], tri[(k + 1) % 3])
            count[(min(e), max(e))] = count.get((min(e), max(e)), 0) + 1
    out = np.zeros((len(p), 3), bool)
    for t, tri in enumerate(f.tolist()):
        for k in range(3):
            e = (tri[k], tri[(k + 1) % 3])
            out[t, k] = count[(min(e), max(e))] == 1
    return out


def thicken(p, t, mat):
    """Inner face and rim that turn a skin panel into a plate of thickness `t`."""
    n = ak.smooth_normals(p, 60)
    inner = (p - n * t)[:, ::-1]
    e = boundary(p)
    rim = []
    for i, k in zip(*np.nonzero(e)):
        a, b = p[i, k], p[i, (k + 1) % 3]
        a2, b2 = a - n[i, k] * t, b - n[i, (k + 1) % 3] * t
        rim += [(b, a, a2), (b, a2, b2)]
    return inner, np.array(rim)


# --------------------------------------------------------------------------
# Source pieces
# --------------------------------------------------------------------------
class Source:
    def __init__(self, path):
        self.glb = ak.Glb(path)
        self.pieces = {}
        for name, s in ak.read_soups(self.glb).items():
            s.p = s.p - SOURCE_CG
            self.pieces[name] = ak.split_pieces(s)

    def pick(self, mesh, centre, tris=None) -> Soup:
        """The piece whose bounds centre is nearest `centre`."""
        best, score = None, 1e9
        for s in self.pieces[mesh]:
            q = s.p.reshape(-1, 3)
            d = np.linalg.norm((q.min(0) + q.max(0)) / 2 - np.array(centre))
            if tris is not None:
                d += abs(len(s.p) - tris) * 0.01
            if d < score:
                best, score = s, d
        assert score < 0.12, (mesh, centre, score)
        return best


# --------------------------------------------------------------------------
# Control surfaces cut out of a wing-like solid
# --------------------------------------------------------------------------
class Blade:
    """A thin surface described by thickness axis `t`, span axis `s` and
    chord axis z. Rays along `t` give the section at any station."""

    def __init__(self, tris, t, s):
        self.tris, self.t, self.s = tris, t, s
        self.tree = ak.bvh_of(tris)

    def pos(self, span, chord, thick):
        q = np.zeros(3)
        q[self.s], q[2], q[self.t] = span, chord, thick
        return q

    def section(self, span, chord):
        """Lower and upper thickness coordinate, or None outside."""
        d = np.zeros(3)
        d[self.t] = 1.0
        lo = self.tree.ray_cast(Vector(self.pos(span, chord, -3)), Vector(d))[0]
        hi = self.tree.ray_cast(Vector(self.pos(span, chord, 5)), Vector(-d))[0]
        return None if lo is None or hi is None else (lo[self.t], hi[self.t])


def cut_surface(blade, hinge_a, hinge_b, side, gap, inner_mat):
    """Cuts a flap whose hinge line runs between (span, chord) points a and b.
    `side` is -1 for a trailing-edge flap and +1 for a leading-edge one.
    Returns rest skin, flap skin, flap extras, wing extras, hinge origin, axis."""
    (s0, c0), (s1, c1) = hinge_a, hinge_b
    slope = (c1 - c0) / (s1 - s0)

    def hinge_c(s):
        return c0 + slope * (s - s0)

    span = blade.pos(1, 0, 0)
    nrm = blade.pos(-slope, 1, 0) * side
    planes = [
        (blade.pos(s0, c0, 0), nrm),
        (blade.pos(s0, c0, 0), span),
        (blade.pos(s1, c1, 0), -span),
    ]
    rest, flap = ak.carve(blade.tris, planes)
    # Trim a small gap off the flap's ends.
    for s, d in ((s0 + gap, 1), (s1 - gap, -1)):
        _, flap = ak.carve(flap, [(blade.pos(s, 0, 0), span * d)])
    n = 6
    spans = np.linspace(s0, s1, n)
    mids, rad = [], []
    for s in spans:
        lo, hi = blade.section(min(max(s, s0 + 1e-3), s1 - 1e-3), hinge_c(s))
        mids.append((lo + hi) / 2)
        rad.append((hi - lo) / 2)
    fit = np.polyfit(spans, mids, 1)
    origin = blade.pos(0.5 * (s0 + s1), hinge_c(0.5 * (s0 + s1)), np.polyval(fit, 0.5 * (s0 + s1)))
    axis = unit(blade.pos(1, slope, fit[0]))
    # Round nose on the flap, matching cove in the wing. Both stay just under
    # the skin, or their edges speckle through it along the hinge.
    ang = np.linspace(-math.pi / 2, math.pi / 2, 7)

    def strip(lo_s, hi_s, k):
        rows = []
        for a in ang:
            row = []
            for s in np.linspace(lo_s, hi_s, n):
                r, m = np.interp(s, spans, rad) * k, np.interp(s, spans, mids)
                row.append(blade.pos(s, hinge_c(s) - side * r * math.cos(a), m + r * math.sin(a)))
            rows.append(row)
        return rows

    centre = blade.pos(0.5 * (s0 + s1), hinge_c(0.5 * (s0 + s1)) + side * 5.0, mids[n // 2])
    nose = sheet(strip(s0 + gap, s1 - gap, 0.955), inner_mat)
    away = blade.pos(0.5 * (s0 + s1), hinge_c(0.5 * (s0 + s1)) - side * 5.0, mids[n // 2])
    nose.facing(away * 1000)
    cove = sheet(strip(s0, s1, 0.97), inner_mat)
    cove.facing(centre * 1000)

    def end(s, face, k0):
        # Section polygon from the hinge to the outer edge.
        c, pts_lo, pts_hi = hinge_c(s), [], []
        reach = 0.0
        while blade.section(s, c + side * (reach + 0.01)) and reach < 3:
            reach += 0.01
        for f in (0.0, 0.12, 0.3, 0.5, 0.7, 0.85, 0.96, 1.0):
            z = c + side * reach * f
            sec = blade.section(s, z)
            if sec:
                pts_lo.append(blade.pos(s, z, sec[0]))
                pts_hi.append(blade.pos(s, z, sec[1]))
        r, m = np.interp(s, spans, rad) * k0, np.interp(s, spans, mids)
        round_ = [blade.pos(s, c - side * r * math.cos(a), m + r * math.sin(a)) for a in ang[1:-1]]
        return fan(pts_lo[::-1] + round_ + pts_hi, inner_mat, span * face)

    eps = 1e-3
    flap_x = merge(nose, end(s0 + gap + eps, -1, 0.955), end(s1 - gap - eps, 1, 0.955))
    wing_x = merge(cove, end(s0 + eps, 1, 0.97), end(s1 - eps, -1, 0.97))
    return rest, flap, flap_x, wing_x, origin, axis


# --------------------------------------------------------------------------
# Airframe skin
# --------------------------------------------------------------------------
def build_airframe(m: Model, src: Source):
    fus = src.pick("aft_body", (0, 0.32, 1.305))
    aft = src.pick("aft_body", (0, -0.17, -3.7))
    nac = src.pick("aft_body", (0, -0.44, 0))
    shelf = src.pick("aft_body", (0.92, -0.27, -4.02))
    wing = src.pick("flaperon", (2.76, -0.065, -0.27), 2040)
    # The source models flaperon and rudder as separate solids behind the wing and fin.
    flap_in = src.pick("flaperon", (2.49, -0.12, -1.935), 1040)
    rud_in = src.pick("fin", (0, 1.885, -5.52), 936)
    stab = src.pick("flaperon", (1.885, -0.39, -4.76))
    fin = src.pick("fin", (0, 1.92, -4.62), 1530)
    cap = src.pick("fin", (0, 3.015, -5.835), 1040)
    base = [src.pick("fin", (sx * 0.07, 0.735, -3.135), 1418) for sx in (1, -1)] + [src.pick("fin_base", (0, 0.735, -3.135))]
    # The CG datum moved, so centres above are in the CG frame.
    hi = [fus, aft, nac, shelf, wing, stab, fin, cap, flap_in, rud_in, *base]
    field = ak.NormalField(Soup.join(hi + [Soup(s.p[:, ::-1] * V(-1, 1, 1), s.n[:, ::-1] * V(-1, 1, 1), s.uv, s.mat) for s in (shelf, wing, stab, flap_in)]))
    lo = {
        "fus": ak.decimate(fus.p, 4000), "aft": ak.decimate(aft.p, 1250), "nac": nac.p,
        "shelf": ak.decimate(shelf.p, 460), "wing": np.concatenate([ak.decimate(wing.p, 940), ak.decimate(flap_in.p, 170)]), "stab": ak.decimate(stab.p, 360),
        "fin": np.concatenate([ak.decimate(fin.p, 500), ak.decimate(rud_in.p, 170)]), "cap": ak.decimate(cap.p, 260),
        "base": np.concatenate([ak.decimate(b.p, 420) for b in base]),
    }
    # The source has a wall across the tail and a floor along the engine.
    # Neither may cross the bore.
    bore = [(NOZ_C + 0.472 * V(math.cos(a), math.sin(a), 0), V(-math.cos(a), -math.sin(a), 0)) for a in np.arange(16) * math.pi / 8]
    bore += [(V(0, 0, -5.60), V(0, 0, 1)), (V(0, 0, -3.70), V(0, 0, -1))]
    for k in ("aft", "fus", "base"):
        lo[k], wall = ak.carve(lo[k], bore)
        log(f"nozzle wall: {len(wall)} triangles cut from {k}")
    mir = lambda p: p[:, ::-1] * V(-1, 1, 1)  # noqa: E731
    solid = [lo["fus"], lo["aft"], lo["nac"], lo["fin"], lo["base"], lo["wing"], mir(lo["wing"])]
    front = [s for s in (cut_front(lo["shelf"]), mir(cut_front(lo["shelf"])))]
    blockers = ak.bvh_of(np.concatenate(solid + front))
    # The source cuts the cockpit opening in steps; trim it to a clean outline.
    m.uncut_tree = ak.bvh_of(fus.p)
    m.far_fus = ak.decimate(fus.p, 400)
    lo["fus"], _ = ak.carve(lo["fus"], opening_planes(), lambda c, n: c[1] > 0.3 and n[1] > 0.1)
    log("airframe decimated")

    m.nac_tree = ak.bvh_of(lo["nac"])
    m.fus_tree = ak.bvh_of(np.concatenate([lo["fus"], lo["nac"], lo["aft"]]))

    # Gear bays and doors come out of the nacelle.
    nacelle = lo["nac"]
    nose_planes = [(V(NB["x0"], 0, 0), V(1, 0, 0)), (V(NB["x1"], 0, 0), V(-1, 0, 0)),
                   (V(0, 0, NB["z0"]), V(0, 0, 1)), (V(0, 0, NB["z1"]), V(0, 0, -1)), (V(0, -0.6, 0), V(0, -1, 0))]
    nacelle, door = ak.carve(nacelle, nose_planes)
    m.door_nose = door
    for sx in (1, -1):
        pl = [(V(sx * MB["x0"], 0, 0), V(sx, 0, 0)), (V(0, MB["y1"], 0), V(0, -1, 0)),
              (V(0, 0, MB["z0"]), V(0, 0, 1)), (V(0, 0, MB["z1"]), V(0, 0, -1))]
        nacelle, door = ak.carve(nacelle, pl)
        if sx > 0:
            m.door_main = door
    nacelle = ak.drop_hidden(nacelle, blockers)
    m.skin("fuselage", nacelle, "nac", field, density=1.0)
    m.skin("fuselage", ak.drop_hidden(lo["fus"], blockers), "fus", field, density=1.0)
    m.skin("fuselage", ak.drop_hidden(lo["aft"], blockers), "aft", field)

    # Shelves beside the nozzle; their ends are the split speed brakes.
    shelf_rest, _ = ak.carve(lo["shelf"], [(V(0, 0, AB_Z), V(0, 0, -1))])
    q = m.skin("fuselage", ak.drop_hidden(shelf_rest, blockers), "aft", field)
    m.copy(q, "fuselage", MIRROR)
    build_airbrakes(m, lo["shelf"], field)

    # Wings: flaperon, leading-edge flap, fixed box.
    blade = Blade(lo["wing"], 1, 0)
    rest, flap, flap_x, wing_x, o, ax = cut_surface(blade, (1.40, -1.548), (3.61, -1.861), -1, 0.001, "innards")
    blade2 = Blade(rest, 1, 0)
    rest, lef, lef_x, wing_x2, o2, ax2 = cut_surface(blade2, (1.45, 1.05), (4.50, -1.30), 1, 0.001, "innards")
    rest = ak.drop_hidden(rest, blockers)
    two = [(0, 1, 0), (0, -1, 0)]
    for sx, side in ((1, "L"), (-1, "R")):
        f = (lambda p: p) if sx > 0 else mir
        flip = np.eye(4) if sx > 0 else MIRROR
        for name, org, axis in (("flaperon", o, ax), ("lef", o2, ax2)):
            a = axis * V(1, sx, sx) if sx < 0 else axis  # +X towards port on both sides
            m.node(f"{name}_{side}", "root", frame_x(org * V(sx, 1, 1), a))
        m.skin("fuselage", f(rest), "wing", field, two, density=1.0)
        m.skin(f"flaperon_{side}", f(flap), "wing", field, two, edges=True)
        m.skin(f"lef_{side}", f(lef), "wing", field, two, edges=True)
        if sx > 0:
            shared = [(m.part(f"flaperon_{side}", flap_x, 0.4, MID), "flaperon_R"),
                      (m.part("fuselage", wing_x, 0.4), "fuselage"),
                      (m.part(f"lef_{side}", lef_x, 0.4, MID), "lef_R"),
                      (m.part("fuselage", wing_x2, 0.4), "fuselage")]
        else:
            for piece, node in shared:
                m.copy(piece, node, flip)

    # Fin and rudder.
    blade = Blade(lo["fin"], 0, 1)
    rest, rud, rud_x, fin_x, o, ax = cut_surface(blade, (1.10, -4.675), (2.72, -5.871), -1, 0.001, "innards")
    sides = [(1, 0, 0), (-1, 0, 0)]
    m.node("rudder", "root", frame_x(o, ax, (1, 0, 0)))
    m.skin("rudder", rud, "fin", field, sides, edges=True)
    m.part("rudder", rud_x, 0.4, MID)
    m.part("fuselage", fin_x, 0.4)
    m.skin("fuselage", ak.drop_hidden(rest, blockers), "fin", field, sides)
    m.skin("fuselage", ak.drop_hidden(lo["base"], blockers), "fin", field, sides + [(0, 1, 0), (0, 0, -1)])
    m.skin("fuselage", lo["cap"], "fin", field, sides + [(0, 1, 0)], lod=(0.25, 0.14, 0.02))
    for sx in (1, -1):
        s = src.pick("fin", (sx * 0.135, 0.82, -4.115), 84)
        m.skin("fuselage", s.p, "fin", None, sides, lod=MID)

    # All-moving stabilators on a trunnion.
    _, skin = ak.carve(lo["stab"], [(V(1.058, 0, 0), V(1, 0, 0))])
    blade = Blade(lo["stab"], 1, 0)
    piv = V(1.058, sum(blade.section(1.06, -4.92)) / 2, -4.92)
    m.node("stabilator_L", "root", frame_x(piv, (1, 0, 0)))
    m.skin("stabilator_L", skin, "stab", field, two)
    zs = [-3.62, -3.7, -3.9, -4.3, -4.8, -5.3, -5.7, -5.95]
    secs = [(z, blade.section(1.06, z)) for z in zs]
    ring = [V(1.0585, s[0], z) for z, s in secs if s] + [V(1.0585, s[1], z) for z, s in secs[::-1] if s]
    m.part("stabilator_L", merge(fan(ring, "innards", (-1, 0, 0)), tb([piv - V(0.12, 0, 0), piv + V(0.02, 0, 0)], 0.055, 12, "steel")), 0.6, MID)
    for z, x in ((-6.0, 2.30), (-6.0, 2.55)):
        sec = blade.section(x, z + 0.02)
        y = sum(sec) / 2
        m.part("stabilator_L", wick(V(x, y, z + 0.01)), 0.4)
    m.mirror_nodes(["stabilator_L"])
    m.field = field
    log("airframe cut")
    return lo


# Right half of the cockpit opening seen from above (x, z), rear to front. The
# whole outline is convex and lies just outside the source's stepped hole.
OPENING = [(0.0, 3.300), (0.300, 3.300), (0.365, 3.322), (0.402, 3.380), (0.414, 3.500), (0.414, 4.640), (0.398, 4.860),
           (0.372, 5.060), (0.340, 5.200), (0.300, 5.280), (0.200, 5.306), (0.0, 5.312)]


def opening_outline():
    """Closed outline, starting and ending at the rear centre."""
    return [V(x, 0, z) for x, z in OPENING] + [V(-x, 0, z) for x, z in OPENING[-2::-1]]


def opening_planes():
    o = opening_outline()
    out = []
    for a, b in zip(o[:-1], o[1:]):
        n = unit(np.cross(b - a, V(0, 1, 0)))
        out.append((a, n if n @ (V(0, 0, 4.3) - a) > 0 else -n))
    return out


def build_sill(m):
    """Raised coaming around the opening with a dark ledge inside it."""
    o = []
    for a, b in zip(opening_outline()[:-1], opening_outline()[1:]):
        k = max(1, int(np.linalg.norm(b - a) / 0.20))
        o += [a + (b - a) * i / k for i in range(k)]
    count = len(o)
    side = []
    for i in range(count):
        t = unit(o[(i + 1) % count] - o[i - 1])
        n = np.cross(t, V(0, 1, 0))
        side.append(n if n @ (o[i] - V(0, 0, 4.3)) > 0 else -n)

    def skin_at(q):
        return m.uncut_tree.ray_cast(Vector((q[0], 3, q[2])), Vector((0, -1, 0)))[0][1]

    def ring(out, up):
        row = [q + n * out + V(0, skin_at(q + n * max(out, 0.012)) + up, 0) for q, n in zip(o, side)]
        return row + [row[0]]

    top = V(0, 3, 4.3) * 1000
    m.part("fuselage", sheet([ring(0.030, -0.003), ring(0.024, 0.006), ring(0.004, 0.007), ring(-0.004, 0.0), ring(-0.004, -0.050)], "frame", 50).facing(top), 0.8, (0.3, 0, 0))
    m.part("fuselage", sheet([ring(-0.004, -0.040), ring(-0.060, -0.060)], "well").facing(top), 0.3, MID)


def cut_front(shelf):
    return ak.carve(shelf, [(V(0, 0, AB_Z), V(0, 0, -1))])[0]


def wick(p):
    """Static wick: a small base on the trailing edge and a thin rod."""
    return tb([p + V(0, 0, 0.015), p - V(0, 0, 0.012), p - V(0, 0.001, 0.016), p - V(0, 0.003, 0.10)], [0.0030, 0.0030, 0.0016, 0.0010], 4, "rubber")


AB_Z = -5.02


def build_airbrakes(m, shelf, field):
    mid = -0.28
    tree = ak.bvh_of(shelf)

    def ring(z):
        out = []
        c = V(0.92, mid, z)
        for a in np.linspace(0, 2 * math.pi, 20, endpoint=False):
            d = V(math.cos(a), math.sin(a), 0)
            hit = tree.ray_cast(Vector(c + d * 1.0), Vector(-d))[0]
            out.append(np.array(hit) if hit else c)
        return out

    m.part("fuselage", fan([q + V(0, 0, 0.004) for q in ring(AB_Z)], "bay", (0, 0, -1)), 0.5)
    for s, tag in ((1, "upper"), (-1, "lower")):
        name = f"airbrake_{tag}_L"
        _, skin = ak.carve(shelf, [(V(0, 0, AB_Z - 0.006), V(0, 0, -1)), (V(0, mid, 0), V(0, s, 0))])
        y = [q[1] for q in ring(AB_Z - 0.01)]
        hinge = V(0.92, (max(y) - 0.02) if s > 0 else (min(y) + 0.02), AB_Z)
        # Local +X so that a positive angle opens either petal.
        m.node(name, "root", frame_x(hinge, (s, 0, 0)))
        m.skin(name, skin, "aft", field, [(0, s, 0), (1, 0, 0), (-1, 0, 0)], edges=True)
        zs = np.linspace(AB_Z - 0.01, -5.86, 6)
        rows = []
        for z in zs:
            xs = [q[0] for q in ring(z)]
            rows.append([V(x, mid + 0.004 * s, z) for x in np.linspace(min(xs) + 0.004, max(xs) - 0.004, 4)])
        inner = sheet(rows, "brake_in").facing(V(0.92, mid - s, -5.4) * 1000)
        front = [q for q in ring(AB_Z - 0.008) if (q[1] - mid) * s >= -1e-3]
        front.sort(key=lambda q: q[0])
        front += [V(front[-1][0], mid, AB_Z - 0.008), V(front[0][0], mid, AB_Z - 0.008)]
        ribs = [bx((x, mid + 0.012 * s, -5.36), (0.012, 0.03, 0.56), "bay") for x in (0.86, 0.98)]
        rod = tb([hinge + V(0, -0.05 * s, -0.02), V(0.92, mid + 0.03 * s, -5.42)], 0.013, 8, "chrome")
        m.part(name, merge(inner, fan(front, "bay", (0, 0, 1)), rod, *ribs), 0.8, MID)
    m.mirror_nodes(["airbrake_upper_L", "airbrake_lower_L"])


# --------------------------------------------------------------------------
# Landing gear
# --------------------------------------------------------------------------
NB = {"x0": -0.25, "x1": 0.25, "z0": 2.20, "z1": 3.62, "top": -0.655}
MB = {"x0": 0.14, "y1": -0.40, "z0": -1.08, "z1": 0.84}


def wheel(centre, radius, width, seg, side):
    """Tyre with circumferential grooves, two-piece rim and hub cap."""
    w, r = width / 2, radius
    m = frame_z(centre, (side, 0, 0), (0, 0, 1))
    rim = r * 0.60
    prof = [(rim, -w * 0.80), (r * 0.80, -w), (r * 0.93, -w * 0.90), (r * 0.985, -w * 0.66)]
    for g in (-0.30, 0.30):
        prof += [(r, w * g - w * 0.10), (r - 0.007, w * g - w * 0.07), (r - 0.007, w * g + w * 0.07), (r, w * g + w * 0.10)]
    prof += [(r * 0.985, w * 0.66), (r * 0.93, w * 0.90), (r * 0.80, w), (rim, w * 0.80)]
    tyre = lathe(prof, seg, "tyre", m)
    out = [(rim, w * 0.80), (rim * 0.95, w * 0.86), (rim * 0.86, w * 0.50), (rim * 0.40, w * 0.42), (rim * 0.34, w * 0.80), (rim * 0.12, w * 0.86), (0.0005, w * 0.86)]
    back = [(rim, -w * 0.80), (rim * 0.93, -w * 0.84), (rim * 0.86, -w * 0.45), (0.0005, -w * 0.42)]
    return merge(tyre, lathe(out, seg, "hub", m).facing((np.asarray(centre) + V(side, 0, 0) * 5) * 1000), lathe(back, seg, "hub", m).facing((np.asarray(centre) - V(side, 0, 0) * 5) * 1000))


def gear_links(m, prefix, leg, oleo, a, b, knee, width, mat="white"):
    """Torque links: two arms from lugs a (leg) and b (oleo) meeting at knee."""
    for name, parent, p in ((f"{prefix}_link_a", leg, a), (f"{prefix}_link_b", oleo, b)):
        d = knee - p
        m.node(name, parent, frame_z(p, d, V(1, 0, 0)))
        f = m.nodes[name].bind
        l = np.linalg.norm(d)
        arm = [tb([pt(f, (s * width, 0, 0)), pt(f, (s * width * 0.3, 0, l))], 0.010, 6, mat) for s in (1, -1)]
        pin = [tb([pt(f, (-width - 0.012, 0, 0)), pt(f, (width + 0.012, 0, 0))], 0.012, 8, "steel")]
        if name.endswith("a"):
            pin.append(tb([pt(f, (-0.03, 0, l)), pt(f, (0.03, 0, l))], 0.013, 8, "steel"))
        m.part(name, merge(*arm, *pin), 0.7)
    m.node(f"{prefix}_knee", leg, at(knee))


def build_nose_gear(m: Model):
    piv, axle = V(0, -0.72, 3.47), V(0, -1.695, 3.334)
    up = unit(piv - axle)
    leg = lambda s, x=0.0, back=0.0: piv - up * s + V(x, 0, 0) - unit(np.cross(V(1, 0, 0), up)) * -back  # noqa: E731
    stow = rot((1, 0, 0), 0, piv)
    # Swing aft until the axle lies just above the closed door.
    target = V(0, -0.075, -math.sqrt(np.linalg.norm(axle - piv) ** 2 - 0.075**2))
    stow = at(piv) @ shortest(axle - piv, target) @ at(-piv)
    f = frame_y(piv, up)
    m.node("gear_nose", "root", f, alt=stow @ f)
    white = "white"
    seg = 11
    parts = [
        tb([leg(-0.03), leg(0.05), leg(0.055), leg(0.46), leg(0.465), leg(0.52)], [0.060, 0.060, 0.050, 0.050, 0.058, 0.058], seg, white),
        tb([piv - V(0.19, 0, 0), piv + V(0.19, 0, 0)], 0.030, 10, "steel"),
        bx((0, 0, 0), (0.20, 0.10, 0.09), white, frame_y(leg(0.06), up), 0.012),
        bx((0, 0, 0), (0.085, 0.055, 0.14), white, frame_y(leg(0.36, 0, 0.0), up), 0.010),
        # Steering actuator and its collar.
        lathe([(0.0005, -0.07), (0.030, -0.07), (0.030, 0.07), (0.0005, 0.07)], 12, "steel", frame_z(leg(0.44, 0.085), up)),
        bx((0.045, 0, 0), (0.09, 0.05, 0.05), white, frame_y(leg(0.44), up), 0.006),
        # Landing and taxi lamps.
        *[lathe([(0.0005, -0.05), (0.034, -0.045), (0.052, 0.0), (0.056, 0.022), (0.050, 0.022)], 14, "white", frame_z(leg(0.30, sx * 0.085) + V(0, 0, 0.055), (0, -0.12, 1))) for sx in (1, -1)],
        *[lathe([(0.050, 0.020), (0.030, 0.030), (0.0005, 0.034)], 14, "lens", frame_z(leg(0.30, sx * 0.085) + V(0, 0, 0.055), (0, -0.12, 1))) for sx in (1, -1)],
        bx((0, 0, 0.03), (0.20, 0.03, 0.03), white, frame_y(leg(0.30), up), 0.004),
        # Hydraulic and electrical lines.
        *[tb(ck.smooth_path([leg(0.0, x, 0.03), leg(0.12, x * 1.15, 0.055), leg(0.30, x, 0.052), leg(0.47, x * 0.9, 0.062), leg(0.55, x * 0.6, 0.07)], 3), 0.006, 5, "rubber") for x in (0.030, -0.030)],
        *[lathe([(0.053, -0.008), (0.0565, -0.008), (0.0565, 0.008), (0.053, 0.008)], seg, "steel", frame_z(leg(s), up)) for s in (0.16, 0.26)],
    ]
    m.part("gear_nose", merge(*parts), 1.1, (0.2, 0.05, 0))
    # Sliding piston; everything below it steers.
    m.node("gear_nose_oleo", "gear_nose", frame_y(leg(0.5), up))
    m.part("gear_nose_oleo", merge(tb([leg(0.30), leg(0.72)], 0.034, seg, "chrome", (False, False))), 1.0, (0.2, 0, 0))
    m.node("gear_nose_steer", "gear_nose_oleo", frame_y(leg(0.70), up))
    crown = [
        tb([leg(0.655), leg(0.66), leg(0.715), leg(0.72)], [0.040, 0.046, 0.046, 0.040], seg, white),
        bx((0, 0, 0), (0.245, 0.045, 0.075), white, frame_y(leg(0.715), up), 0.012),
    ]
    for sx in (1, -1):
        crown += [
            sheet_arm(leg(0.705, sx * 0.108), leg(0.984, sx * 0.103), 0.030, 0.075, 0.050, white),
            lathe([(0.0005, 0.018), (0.030, 0.018), (0.034, 0.012), (0.034, -0.012)], 12, "steel", frame_z(axle + V(sx * 0.112, 0, 0), (sx, 0, 0), (0, 0, 1))),
        ]
    crown.append(tb([axle - V(0.10, 0, 0), axle + V(0.10, 0, 0)], 0.022, 10, "steel"))
    crown.append(bx((0, 0.02, -0.06), (0.05, 0.02, 0.07), "steel", frame_y(leg(0.70), up), 0))
    m.part("gear_nose_steer", merge(*crown), 1.1, (0.25, 0, 0))
    m.node("gear_nose_wheel", "gear_nose_steer", frame_x(axle, (1, 0, 0)))
    m.part("gear_nose_wheel", wheel(axle, 0.225, 0.14, 26, 1), 1.2, (0.22, 0.06, 0))
    back = -unit(np.cross(V(1, 0, 0), up))
    a, b = leg(0.49) + back * 0.055, leg(0.70) + back * 0.045
    mid = (a + b) / 2
    gear_links(m, "gear_nose", "gear_nose", "gear_nose_oleo", a, b, mid + back * 0.12, 0.030)
    # Folding drag brace, drawn as a telescoping V.
    anchor, apex = V(0, -0.72, 2.74), leg(0.36) + back * 0.06
    fz = frame_z(anchor, apex - anchor)
    m.node("gear_nose_brace", "root", fz)
    m.node("gear_nose_brace_aim", "gear_nose", at(apex))
    m.part("gear_nose_brace", merge(*[tb([anchor + V(sx * 0.17, 0, 0), apex + V(sx * 0.025, 0, 0)], [0.017, 0.022], 8, white) for sx in (1, -1)],
                                    tb([anchor - V(0.19, 0, 0), anchor + V(0.19, 0, 0)], 0.018, 8, "steel"),
                                    tb([(anchor * 0.45 + apex * 0.55) - V(0.075, 0, 0), (anchor * 0.45 + apex * 0.55) + V(0.075, 0, 0)], 0.012, 6, "steel")), 0.7, (0.2, 0, 0))

    build_nose_bay(m)
    # One-piece door hinged along the starboard edge.
    d = m.door_nose
    hy = skin_y(m, NB["x0"], 2.9)
    hinge = V(NB["x0"], hy, 2.9)
    bind = at(hinge)
    rest = rot((0, 0, 1), math.radians(-97), hinge) @ bind
    m.node("gear_door_nose", "root", bind, rest, bind)
    add_door(m, "gear_door_nose", d, [(0, -1, 0)], 0.022)
    arms = [ck_arm([hinge + V(0.02, 0.03, dz), hinge + V(0.05, 0.075, dz), hinge + V(0.12, 0.028, dz)]) for dz in (-0.5, 0.0, 0.5)]
    m.part("gear_door_nose", merge(*arms), 0.6)
    log("nose gear built")


def ck_arm(path):
    return tb(ck.smooth_path(path, 3), 0.011, 6, "white")


def sheet_arm(a, b, w0, d0, d1, mat):
    """Tapered fork arm from a to b: `w0` thick across, `d0`..`d1` deep."""
    f0, f1 = frame_y(a, a - b), frame_y(b, a - b)
    rings = []
    for f, d in ((f0, d0), (f1, d1)):
        q = [pt(f, (x, 0, z)) * 1000 for x, z in ck.round_rect(w0, d, 0.008, 1)]
        rings.append(q + [q[0]])
    return ck.loft(rings, mat)


def add_door(m, node, skin, axes, t, mat="nac"):
    m.skin(node, skin, mat, m.field_lazy, axes, edges=True, lod=(0.3, 0.1, 0.05), density=1.0)
    inner, rim = thicken(skin, t, mat)
    m.skin(node, inner, "door_in", None, [(-a[0], -a[1], -a[2]) for a in axes], density=0.8, lod=(0.3, 0, 0), deg=60)
    q = m.skin(node, rim, "door_in", None, SIX, density=0.4, lod=(0.3, 0, 0))
    return q


def skin_y(m, x, z):
    hit = m.nac_tree.ray_cast(Vector((x, -3, z)), Vector((0, 1, 0)))[0]
    return hit[1]


def build_nose_bay(m):
    x0, x1, z0, z1, top = (NB[k] for k in ("x0", "x1", "z0", "z1", "top"))
    zs = np.linspace(z0, z1, 9)
    xs = np.linspace(x0, x1, 5)
    inside = V(0, -0.8, 2.9) * 1000
    walls = []
    for x in (x0, x1):
        walls.append(sheet([[V(x, skin_y(m, x, z), z) for z in zs], [V(x, top, z) for z in zs]], "bay").facing(inside))
    for z in (z0, z1):
        walls.append(sheet([[V(x, skin_y(m, x, z), z) for x in xs], [V(x, top, z) for x in xs]], "bay").facing(inside))
    walls.append(sheet([[V(x0, top, z0), V(x1, top, z0)], [V(x0, top, z1), V(x1, top, z1)]], "bay").facing(inside))
    extra = []
    for z in np.linspace(z0 + 0.13, z1 - 0.12, 7):
        extra.append(bx((0, top - 0.011, z), (0.50, 0.022, 0.018), "bay"))
        for sx in (1, -1):
            y = skin_y(m, sx * 0.25, z)
            extra.append(bx((sx * 0.241, (y + top) / 2 + 0.01, z), (0.018, top - y - 0.03, 0.018), "bay"))
    for x, r, mt in ((-0.20, 0.010, "steel"), (-0.17, 0.007, "rubber"), (0.19, 0.012, "steel"), (0.10, 0.007, "rubber")):
        extra.append(tb([V(x, top - 0.030, z0 + 0.02), V(x, top - 0.030, z1 - 0.02)], r, 6, mt, (False, False)))
    extra.append(lathe([(0.0005, -0.11), (0.035, -0.10), (0.04, 0), (0.035, 0.10), (0.0005, 0.11)], 10, "bay", frame_z(V(0.17, top - 0.055, 2.42), (0, 0, 1))))
    extra.append(bx((-0.15, top - 0.03, 3.05), (0.10, 0.05, 0.16), "black", None, 0.006))
    m.part("fuselage", merge(*walls), 0.75)
    m.part("fuselage", merge(*extra), 0.6)


def main_contour(m, z, n=9):
    """Nacelle outline from the inboard edge of the main bay to its hinge."""
    tree = m.nac_tree
    c = V(0.30, -0.30, z)
    a0 = None
    pts = []
    y = skin_y(m, MB["x0"], z)
    a0 = math.atan2(y - c[1], MB["x0"] - c[0])
    hit = tree.ray_cast(Vector((3, MB["y1"], z)), Vector((-1, 0, 0)))[0]
    a1 = math.atan2(MB["y1"] - c[1], hit[0] - c[0])
    for a in np.linspace(a0, a1, n):
        d = V(math.cos(a), math.sin(a), 0)
        h = tree.ray_cast(Vector(c + d * 3), Vector(-d))[0]
        pts.append(np.array(h))
    return pts


def main_roof(m, z):
    x = main_contour(m, z, 3)[-1][0]
    return [V(x - 0.004, MB["y1"], z), V(x - 0.02, -0.25, z), V(0.55, -0.23, z), V(0.30, -0.42, z), V(MB["x0"], -0.50, z)]


def build_main_bay(m):
    z0, z1 = MB["z0"], MB["z1"]
    zs = np.linspace(z0, z1, 9)
    inside = V(0.5, -0.55, -0.1) * 1000
    roof = [main_roof(m, z) for z in zs]
    walls = [sheet(roof, "bay", 20).facing(inside)]
    walls.append(sheet([[V(MB["x0"], -0.50, z) for z in zs], [main_contour(m, z)[0] for z in zs]], "bay").facing(inside))
    for z, n in ((z0, 1), (z1, -1)):
        walls.append(fan(main_contour(m, z) + main_roof(m, z), "bay", (0, 0, n)))
    extra = []
    for z in np.linspace(z0 + 0.14, z1 - 0.14, 8):
        r = main_roof(m, z)
        c = V(0.45, -0.6, z)
        for a, b in zip(r[1:-1], r[2:]):
            mid = (a + b) / 2
            f = frame_x(mid + unit(c - mid) * 0.012, b - a, (0, 0, 1))
            extra.append(bx((0, 0, 0), (np.linalg.norm(b - a), 0.018, 0.024), "bay", f))
    for (x, y), rr, mt in (((0.70, -0.265), 0.012, "steel"), ((0.66, -0.262), 0.007, "rubber"), ((0.22, -0.485), 0.010, "steel"), ((0.175, -0.70), 0.008, "rubber"), ((0.170, -0.76), 0.012, "steel")):
        extra.append(tb([V(x, y, z0 + 0.02), V(x, y, z1 - 0.02)], rr, 6, mt, (False, False)))
    extra.append(lathe([(0.0005, -0.16), (0.045, -0.14), (0.05, 0), (0.045, 0.14), (0.0005, 0.16)], 10, "bay", frame_z(V(0.70, -0.32, -0.82), (0, 0, 1))))
    extra.append(bx((0.20, -0.62, -0.92), (0.10, 0.14, 0.20), "black", None, 0.008))
    a = m.part("fuselage", merge(*walls), 0.7)
    b = m.part("fuselage", merge(*extra), 0.5)
    m.copy(a, "fuselage", MIRROR)
    m.copy(b, "fuselage", MIRROR)


def build_main_gear(m: Model):
    piv, end = V(0.42, -0.62, -0.72), V(1.005, -1.50, -0.660)
    wc = V(1.18, -1.570, -0.651)
    up = unit(piv - end)
    total = np.linalg.norm(end - piv)
    fwd = unit(np.cross(np.cross(up, V(0, 0, 1)), up))
    out = np.cross(up, fwd) * (1 if np.cross(up, fwd)[0] > 0 else -1)
    leg = lambda s, f=0.0, o=0.0: piv - up * s + fwd * f + out * o  # noqa: E731

    # Stowed: leg along the bay, wheel flat above the lower corner.
    goal = V(0.485, -0.555, 0.0)
    goal[2] = piv[2] + math.sqrt(total**2 - (goal[0] - piv[0]) ** 2 - (goal[1] - piv[1]) ** 2)
    base = shortest(end - piv, goal - piv)
    best = None
    for psi in np.radians(np.arange(-150, 151, 5)):
        r = rot(goal - piv, psi) @ base
        q = ak.Matrix(r[:3, :3].tolist()).to_quaternion()
        axis, ang = np.array(q.axis), q.angle
        # Keep the wheel inboard of the tank and door and off the skin edge.
        worst, low = 0.0, 0.0
        for t in np.linspace(0, 1, 21):
            c = piv + rot(axis, ang * t)[:3, :3] @ (wc - piv)
            worst = max(worst, c[0])
            low = min(low, c[1])
        cost = worst + 0.25 * max(0.0, -low - 1.75) + 0.05 * abs(ang)
        if best is None or cost < best[0]:
            best = (cost, r, math.degrees(psi), worst, low, math.degrees(ang))
    log(f"main gear swing: psi {best[2]:.0f} deg, outermost {best[3]:.2f} m, lowest {best[4]:.2f} m, angle {best[5]:.0f} deg")
    swing = at(piv) @ best[1] @ at(-piv)
    f = frame_y(piv, up)
    m.node("gear_main_L", "root", f, alt=swing @ f)
    white, seg = "white", 11
    parts = [
        tb([leg(-0.05), leg(0.04), leg(0.05), leg(0.52), leg(0.53), leg(0.60)], [0.075, 0.075, 0.060, 0.060, 0.070, 0.070], seg, white),
        tb([piv - V(0, 0, 0.17), piv + V(0, 0, 0.17)], 0.040, 12, "steel"),
        bx((0, 0, 0), (0.13, 0.16, 0.24), white, frame_y(leg(0.05), up), 0.018),
        bx((0, 0, 0), (0.09, 0.08, 0.16), white, frame_y(leg(0.40), up), 0.012),
        *[lathe([(0.063, -0.010), (0.067, -0.010), (0.067, 0.010), (0.063, 0.010)], seg, "steel", frame_z(leg(s), up)) for s in (0.18, 0.30)],
        *[tb(ck.smooth_path([leg(0.02, 0.05, o), leg(0.20, 0.072, o), leg(0.42, 0.088, o), leg(0.60, 0.080, o)], 3), 0.007, 5, "rubber") for o in (0.022, -0.012)],
        tb([leg(0.12, -0.02, -0.085), leg(0.46, -0.02, -0.085)], 0.022, 10, "steel"),
    ]
    m.part("gear_main_L", merge(*parts), 1.0, (0.2, 0.05, 0))
    m.node("gear_main_L_oleo", "gear_main_L", frame_y(leg(0.6), up))
    m.part("gear_main_L_oleo", merge(tb([leg(0.34), leg(total - 0.02)], 0.044, seg, "chrome", (False, False)),
                                      tb([leg(total - 0.13), leg(total - 0.12), leg(total - 0.02)], [0.044, 0.056, 0.056], seg, white)), 1.0, (0.2, 0, 0))
    # Knuckle: carries axle, brake and wheel, and turns flat when stowed.
    kn = frame_x(end, (1, 0, 0))
    want = unit(V(-0.42, 0.90, 0.0))
    got = swing[:3, :3] @ V(1, 0, 0)
    flat = at(goal) @ shortest(got, want if got @ want > 0 else -want) @ at(-goal)
    m.node("gear_main_L_knuckle", "gear_main_L_oleo", kn, alt=flat @ swing @ kn)
    m.part("gear_main_L_knuckle", merge(
        bx((0, 0, 0), (0.11, 0.15, 0.13), white, frame_y(end, (0.25, 1, 0)), 0.018),
        tb([V(0.97, wc[1], wc[2]), V(1.27, wc[1], wc[2])], 0.036, 12, "steel"),
        lathe([(0.05, -0.05), (0.135, -0.05), (0.142, -0.03), (0.142, 0.03), (0.135, 0.045), (0.05, 0.045)], 20, "brake", frame_z(V(1.105, wc[1], wc[2]), (1, 0, 0), (0, 0, 1))),
        *[lathe([(0.0005, -0.03), (0.016, -0.03), (0.016, 0.0)], 8, "steel", frame_z(V(1.06, wc[1] + 0.095 * math.cos(a), wc[2] + 0.095 * math.sin(a)), (1, 0, 0), (0, 0, 1))) for a in np.linspace(0, 2 * math.pi, 5, endpoint=False)],
        tb(ck.smooth_path([leg(total - 0.10, 0.06), end + V(0.03, 0.02, 0.10), V(1.05, wc[1] + 0.05, wc[2] + 0.10)], 3), 0.008, 5, "rubber"),
    ), 1.0, (0.2, 0, 0))
    m.node("gear_main_L_wheel", "gear_main_L_knuckle", frame_x(wc, (1, 0, 0)))
    m.part("gear_main_L_wheel", wheel(wc, 0.35, 0.22, 30, 1), 1.0, (0.25, 0.08, 0.05))
    a, b = leg(0.565, -0.075), leg(total - 0.07, -0.062)
    gear_links(m, "gear_main_L", "gear_main_L", "gear_main_L_oleo", a, b, (a + b) / 2 - fwd * 0.13, 0.034)
    for tag, anchor, s, ff in (("brace", V(0.50, -0.50, 0.30), 0.44, 0.06), ("strut", V(0.30, -0.50, -0.20), 0.24, 0.05)):
        apex = leg(s, ff)
        m.node(f"gear_main_L_{tag}", "root", frame_z(anchor, apex - anchor))
        m.node(f"gear_main_L_{tag}_aim", "gear_main_L", at(apex))
        mid = anchor * 0.5 + apex * 0.5
        m.part(f"gear_main_L_{tag}", merge(tb([anchor, mid], 0.028 if tag == "brace" else 0.020, 10, white), tb([mid, apex], 0.018 if tag == "brace" else 0.013, 8, "chrome"),
                                            tb([anchor - V(0.05, 0, 0), anchor + V(0.05, 0, 0)], 0.022, 8, "steel")), 0.7, (0.2, 0, 0))
    build_main_bay(m)
    hx = main_contour(m, -0.1, 3)[-1][0]
    hinge = V(hx, MB["y1"], -0.12)
    bind = at(hinge)
    rest = rot((0, 0, 1), math.radians(72), hinge) @ bind
    m.node("gear_door_main_L", "root", bind, rest, bind)
    add_door(m, "gear_door_main_L", m.door_main, [(0.6, -0.8, 0)], 0.022)
    names = [n for n in m.nodes if n.startswith("gear_main_L") or n == "gear_door_main_L"]
    m.mirror_nodes(names)
    log("main gear built")


# --------------------------------------------------------------------------
# Intake, engine, nozzle, hook
# --------------------------------------------------------------------------
def build_duct(m, src):
    duct = src.pick("intake_trunk", (0, -0.545, 3.185))
    keep, back = ak.carve(duct.p, [(V(0, 0, 3.80), V(0, 0, -1))])
    n = 28
    tree = ak.bvh_of(duct.p)

    def ring_src(z):
        c = V(0, -0.555, z)
        out = []
        for a in np.linspace(0, 2 * math.pi, n + 1):
            d = V(math.cos(a), 0.45 * math.sin(a), 0)
            h = tree.ray_cast(Vector(c), Vector(unit(d)))[0]
            out.append(np.array(h))
        return out

    def ell(z, cy, hw, hh, p):
        return [V(x, cy + y, z) for x, y in ck.superellipse(hw, hh, n, p)]

    rings = [ring_src(3.80), ell(3.62, -0.455, 0.63, 0.185, 3.0), ell(3.2, -0.42, 0.58, 0.215, 2.8), ell(2.4, -0.36, 0.54, 0.27, 2.5),
             ell(1.4, -0.22, 0.47, 0.31, 2.2), ell(0.4, -0.08, 0.42, 0.34, 2.0), ell(-0.7, -0.10, 0.42, 0.40, 2.0), ell(-1.6, -0.18, 0.46, 0.46, 2.0)]
    part = ck.grid(np.array(rings) * 1000, "duct", smooth_deg=60).facing(V(0, -0.35, 2.0) * 1000)
    m.skin("fuselage", keep, "duct", ak.NormalField(duct), density=0.6)
    m.part("fuselage", part, 0.35, MID)
    c = V(0, -0.18, -1.55)
    m.part("fuselage", merge(lathe([(0.46, 0.0), (0.13, 0.03)], 24, "fan", at(c)), lathe([(0.13, 0.03), (0.10, 0.14), (0.0005, 0.24)], 16, "steel", at(c))), 0.5)


NOZ_C = V(0, -0.225, -5.47)


def build_nozzle(m, src):
    ring = src.pick("acc_1_0", (0, -0.22, -5.51), 192)
    c = NOZ_C
    m.part("fuselage", lathe([(0.512, 0.10), (0.512, 0.0), (0.500, -0.012), (0.470, -0.012), (0.465, 0.10)], 48, "steel", at(c)), 0.7, (0.4, 0.2, 0))
    del ring
    count = 12
    r0, r1, length = 0.497, 0.325, 0.56
    close = math.atan2(r0 - r1, length)
    opening = math.radians(15.5)

    def shell(half0, half1, inset, bulge, rows, cols, mat, face_out, z0=0.0, z1=1.0):
        out = []
        for i in range(rows + 1):
            t = z0 + (z1 - z0) * i / rows
            r = r0 + (r1 - r0) * t + bulge * math.sin(math.pi * t) - inset
            half = half0 + (half1 - half0) * t
            out.append([c + V(r * math.sin(a), r * math.cos(a), -length * t) for a in np.linspace(-half, half, cols + 1)])
        p = sheet(out, mat, 50)
        mid = c + V(0, 0.4, -length / 2)
        return p.facing((mid + V(0, 5 if face_out else -5, 0)) * 1000)

    d = math.radians
    first = None
    for k in range(count):
        turn = at(c) @ rot((0, 0, 1), 2 * math.pi * k / count) @ at(-c)
        hinge = c + V(0, r0 - 0.012, 0)
        base = frame_x(hinge, (1, 0, 0))
        name = f"nozzle_petal_{k}"
        bind = turn @ base
        m.node(name, "root", bind, alt=turn @ rot((1, 0, 0), opening, hinge) @ base)
        if first is None:
            petal = merge(
                shell(d(13.2), d(13.2), 0.0, 0.012, 4, 3, "petal", True),
                shell(d(13.2), d(13.2), 0.012, 0.012, 2, 2, "petal_in", False),
                # Raised spine and rim of the outer flap.
                *[bx((0, 0, 0), (0.012, 0.014, length * 0.86), "petal", frame_z(c + V(math.sin(a) * 0.417, math.cos(a) * 0.417 + 0.007, -length * 0.47), V(0, math.sin(close), math.cos(close)))) for a in (0.0,)],
            )
            tip = [[pt(at(c), (r * math.sin(a), r * math.cos(a), -length)) for a in np.linspace(-d(13.2), d(13.2), 4)] for r in (r1, r1 - 0.012)]
            petal.merge(sheet(tip, "petal_in").facing((c + V(0, 0.3, -5)) * 1000))
            first = [m.part(name, petal, 0.9, (0.5, 0.15, 0.10))]
            seals = [m.part(name, shell(d(17), d(26), 0.018 + 0.007 * j, 0.012, 3, 4, "petal_in", False), 0.6, (0.4, 0, 0)) for j in (0, 1)]
            outer = m.part(name, put(shell(d(4.5), d(7.5), 0.014, 0.012, 2, 1, "seal", True), rot_about(c, math.pi / count)), 0.6, (0.4, 0, 0))
            # The second seal belongs to the next petal; it was built here to share texels.
            m.pieces.remove(seals[1])
            spare = seals[1]
        else:
            m.copy(first[0], name, turn)
            if k % 2 == 0:
                m.copy(seals[0], name, turn)
            m.copy(outer, name, turn)
        if k % 2 == 1:
            if k == 1:
                spare.node = name
                spare.p, spare.n = spare.p @ turn[:3, :3].T + turn[:3, 3], spare.n @ turn[:3, :3].T
                m.pieces.append(spare)
            else:
                m.copy(spare, name, at(c) @ rot((0, 0, 1), 2 * math.pi * (k - 1) / count) @ at(-c))
    # Augmentor: liner, flameholder rings with spokes, turbine face.
    e = V(0, -0.225, 0)
    parts = [lathe([(0.476, -5.44), (0.455, -5.0), (0.445, -4.3), (0.43, -3.7)], 32, "liner", at(e)).facing((e + V(0, 0, -4.6)) * 1000)]
    parts[0] = inward(parts[0], e)
    for r in (0.17, 0.32):
        parts.append(lathe([(r - 0.018, -4.36), (r, -4.31), (r + 0.018, -4.36)], 28, "burner", at(e)))
    for a in np.linspace(0, 2 * math.pi, 8, endpoint=False):
        parts.append(tb([e + V(0.10 * math.cos(a), 0.10 * math.sin(a), -4.30), e + V(0.44 * math.cos(a), 0.44 * math.sin(a), -4.33)], 0.010, 4, "burner", (False, False)))
    parts.append(lathe([(0.44, -3.75), (0.14, -3.75), (0.12, -3.95), (0.05, -4.20), (0.0005, -4.26)], 28, "turbine", at(e)))
    m.part("fuselage", merge(*parts), 0.45)
    log("nozzle built")


def rot_about(c, a):
    return at(c) @ rot((0, 0, 1), a) @ at(-c)


def inward(part, axis_pt):
    c = (np.asarray(axis_pt)) * 1000
    s = 0.0
    for p in part.p:
        q = p.mean(0)
        s += np.cross(p[1] - p[0], p[2] - p[0]) @ (V(c[0], c[1], q[2]) - q)
    return part.flip() if s < 0 else part


def build_hook(m):
    h = V(0, -0.80, -4.36)
    tip = V(0, -0.835, -5.52)
    f = frame_x(h, (1, 0, 0))
    # Positive rotation about +X lifts the tail end, so lowering is negative.
    m.node("tailhook", "root", f, alt=rot((1, 0, 0), math.radians(-36), h) @ f)
    m.part("tailhook", merge(
        tb([h, h * 0.3 + tip * 0.7, tip], [0.030, 0.022, 0.020], 8, "hook"),
        tb([h - V(0.07, 0, 0), h + V(0.07, 0, 0)], 0.022, 8, "steel"),
        bx((0, 0, 0), (0.075, 0.05, 0.10), "steel", frame_z(tip - V(0, 0.005, 0.02), (0, 0.15, -1)), 0.010),
        tb(ck.smooth_path([tip + V(0, -0.01, 0.0), tip + V(0, -0.055, -0.06), tip + V(0, -0.075, -0.005), tip + V(0, -0.06, 0.04)], 3), 0.015, 6, "steel"),
    ), 0.8, (0.3, 0, 0))
    m.part("fuselage", merge(bx((0, -0.775, -4.32), (0.17, 0.06, 0.20), "aftpaint", None, 0.015)), 0.5)


# --------------------------------------------------------------------------
# Canopy, cockpit, pilot
# --------------------------------------------------------------------------
CANOPY_CUT = 3.275


def build_canopy(m, src):
    glass = src.pick("canopy", (0, 0.82, 3.945))
    n = ak.face_normals(glass.p)
    c = glass.p.mean(1)
    # The source shell is closed underneath; only the dome is glass.
    dome = glass.p[(n[:, 1] > -0.05) | (c[:, 1] > 0.70)]
    v, f = ak.weld(dome)
    lab = ak.components(f, len(v))
    dome = dome[lab == np.bincount(lab).argmax()]
    dome = ak.decimate(dome, 950)
    fixed, moving = ak.carve(dome, [(V(0, 0, CANOPY_CUT), V(0, 0, 1))])
    hinge = V(0, 0.62, CANOPY_CUT - 0.03)
    fr = frame_x(hinge, (1, 0, 0))
    m.node("canopy", "root", fr, alt=rot((1, 0, 0), math.radians(-33), hinge) @ fr)
    field = ak.NormalField(glass)
    for node, p in (("canopy", moving), ("fuselage", fixed)):
        q = m.skin(node, p, "glass", field, [(0, 1, 0)], density=0.15, lod=(0.3, 0.08, 0.02))
        q.glass = True
    for sx in (1, -1):
        rail = src.pick("acc_1_0", (sx * 0.29, 0.67, 4.02), 352)
        back, front = ak.carve(ak.decimate(rail.p, 260), [(V(0, 0, CANOPY_CUT), V(0, 0, 1))])
        m.skin("canopy", front, "frame", None, SIX, density=0.6, lod=MID)
        m.skin("fuselage", back, "frame", None, SIX, density=0.6, lod=MID)
    hoop = src.pick("acc_1_0", (0, 0.89, 3.275), 208)
    m.skin("canopy", hoop.p, "frame", None, SIX, density=0.6, lod=(0.5, 0.2, 0))
    # Mirror pair and inner handle on the hoop.
    m.part("canopy", merge(*[bx((sx * 0.20, 1.06, 3.36), (0.09, 0.05, 0.012), "black", None, 0.003) for sx in (1, -1)]), 0.5)


CK_ORIGIN = V(0, -0.07, 3.88)


def build_cockpit(m, path):
    glb = ak.Glb(path)
    soups = ak.read_soups(glb)
    drop = {"canopy", "indicators", "hud_combiner"}
    rows, colour = [], []
    imgs = [np.asarray(Image.open(io.BytesIO(glb.image_bytes(i))).convert("RGB"), np.float32) / 255 for i in range(len(glb.json["images"]))]
    for name, s in soups.items():
        if name in drop:
            continue
        for mt in np.unique(s.mat):
            q = s.take(s.mat == mt)
            info = glb.json["materials"][mt]["pbrMetallicRoughness"]
            tex = info.get("baseColorTexture")
            if tex is None:
                q = Soup(q.p, q.n, np.full_like(q.uv, -1.0), q.mat)
            rows.append(Soup(q.p + CK_ORIGIN, q.n, q.uv, np.full(len(q.p), -1 if tex is None else glb.json["textures"][tex["index"]]["source"])))
    hi = Soup.join(rows)
    m.ck_hi, m.ck_img, m.ck_tree = hi, imgs, ak.bvh_of(hi.p)
    keep = []
    for s in ak.split_pieces(hi):
        q = s.p.reshape(-1, 3)
        size = np.ptp(q, axis=0)
        c = (q.min(0) + q.max(0)) / 2
        # Knobs, screws and switches survive as colour in the bake.
        if np.sort(size)[1] < 0.028 or size.max() < 0.05 or c[1] < -0.02 and c[2] > 5.0:
            continue
        keep.append(ak.decimate(s.p, max(10, int(len(s.p) * 0.42))))
    p = np.concatenate(keep)
    # Nothing may stick out through the fuselage sides.
    out = np.zeros(len(p), bool)
    sill_z, sill_x = [b for _, b in OPENING[1:-1]], [a for a, _ in OPENING[1:-1]]
    for i, q in enumerate(p.mean(1)):
        h = m.fus_tree.ray_cast(Vector((0, q[1], q[2])), Vector((1 if q[0] >= 0 else -1, 0, 0)))[0]
        out[i] = h is not None and abs(q[0]) > abs(h[0]) + 0.004
        # Nor over the sill.
        z = q[2]
        if OPENING[1][1] < z < OPENING[-2][1] or OPENING[-2][1] < z < OPENING[1][1]:
            half = np.interp(z, sill_z, sill_x)
            top = m.uncut_tree.ray_cast(Vector((half + 0.02, 3, z)), Vector((0, -1, 0)))[0]
            out[i] |= bool(((np.abs(p[i][:, 0]) > half - 0.01) & (p[i][:, 1] > top[1] - 0.06)).any())
    p = p[~out]
    p = ak.drop_hidden(p, ak.bvh_of(np.concatenate([p, m.lo["fus"]])), 40)
    log(f"exterior cockpit: {len(p)} triangles from {len(hi.p)}")
    p = ak.decimate(p, 4600)
    m.skin("fuselage", p, "cockpit", None, SIX, density=0.95, lod=(0.10, 0.02, 0), deg=30)
    # Dark well under the tub so nothing shows through the opening.
    zs = [3.305, 3.36, 3.5, 3.9, 4.3, 4.64, 4.86, 5.06, 5.20, 5.28, 5.30]
    half = np.interp(zs, [b for _, b in OPENING[1:-1]], [a for a, _ in OPENING[1:-1]]) - 0.006

    def section(i):
        # The walls stop under the ledge, well inside the fuselage skin.
        y = m.uncut_tree.ray_cast(Vector((half[i] + 0.02, 3, zs[i])), Vector((0, -1, 0)))[0][1] - 0.035
        return [V(a * half[i], b, zs[i]) for a, b in ((-1.0, y), (-0.96, 0.30), (0.0, 0.16), (0.96, 0.30), (1.0, y))]

    m.part("fuselage", sheet(np.array([section(i) for i in range(len(zs))]).swapaxes(0, 1), "well").facing(V(0, 3, 4.4) * 1000), 0.2, MID)
    m.part("fuselage", merge(*[fan(section(i), "well", (0, 0, d)) for i, d in ((0, 1), (-1, -1))]), 0.2, MID)
    build_sill(m)
    hud = soups["hud_combiner"]
    q = m.skin("fuselage", hud.p + CK_ORIGIN, "glass", None, SIX, density=0.2, lod=FINE)
    q.glass = True


def build_pilot(m):
    o = CK_ORIGIN
    P = lambda x, y, z: o + V(x, y, z)  # noqa: E731

    def body(rows, mat, power=2.4, n=12):
        rings = []
        for x, y, z, rx, rz, tilt in rows:
            f = at(P(x, y, z)) @ rot((1, 0, 0), tilt)
            rings.append([pt(f, (a, 0, b)) * 1000 for a, b in ck.superellipse(rx, rz, n, power)])
        return ck.loft(rings, mat)

    t = 0.28  # seat-back recline
    parts = [
        # Torso with survival vest, then neck.
        body([(0, 0.30, 0.02, 0.165, 0.115, t), (0, 0.40, -0.005, 0.165, 0.125, t), (0, 0.52, -0.035, 0.180, 0.135, t), (0, 0.64, -0.065, 0.190, 0.125, t),
              (0, 0.70, -0.075, 0.165, 0.095, t), (0, 0.735, -0.075, 0.075, 0.065, t)], "vest"),
        body([(0, 0.72, -0.07, 0.060, 0.060, t), (0, 0.80, -0.055, 0.055, 0.058, 0.1)], "suit", 2.0, 8),
    ]
    for sx in (1, -1):
        hand = P(-0.265, 0.475, 0.43) if sx < 0 else P(0.275, 0.455, 0.40)
        arm = ck.smooth_path([P(sx * 0.140, 0.665, -0.075), P(sx * 0.205, 0.64, -0.065), P(sx * 0.255, 0.52, -0.02), P(sx * 0.285, 0.44, 0.12), hand - V(0, 0.0, 0.05)], 3)
        parts.append(tb(arm, np.interp(np.linspace(0, 1, len(arm)), [0, 0.25, 0.5, 1], [0.050, 0.066, 0.054, 0.038]), 8, "suit"))
        parts.append(tb([hand - V(0, 0, 0.07), hand - V(0, 0, 0.02), hand + V(0, 0.005, 0.035), hand + V(0, 0.0, 0.055)], [0.036, 0.045, 0.040, 0.020], 8, "glove"))
        leg = ck.smooth_path([P(sx * 0.09, 0.30, 0.06), P(sx * 0.14, 0.36, 0.28), P(sx * 0.15, 0.38, 0.47), P(sx * 0.12, 0.22, 0.70), P(sx * 0.10, 0.10, 0.88)], 2)
        parts.append(tb(leg, np.interp(np.linspace(0, 1, len(leg)), [0, 0.5, 1], [0.092, 0.075, 0.050]), 8, "suit"))
        # Harness straps over the vest.
        strap = [P(sx * 0.085, 0.725, -0.03), P(sx * 0.10, 0.64, 0.078), P(sx * 0.085, 0.50, 0.115), P(sx * 0.04, 0.38, 0.135)]
        rows = [[q + V(-0.022, 0, 0), q + V(0.022, 0, 0)] for q in ck.smooth_path(strap, 3)]
        parts.append(sheet(rows, "strap").facing(P(0, 0.6, 3) * 1000))
    parts.append(bx(P(0, 0.505, 0.115), (0.06, 0.05, 0.02), "steel", None, 0.004))
    # Helmet, visor, oxygen mask and hose.
    hc = P(0, 0.925, -0.005)
    ang = np.linspace(-1.12, math.pi / 2, 9)
    hel = lathe([(max(0.0005, math.cos(a) * 0.128), math.sin(a) * 0.145) for a in ang], 14, "helmet", frame_z(hc, (0, 1, -0.05)))
    parts.append(hel)
    vis = []
    for el in np.linspace(-0.22, 0.62, 5):
        vis.append([hc + V(math.sin(az) * math.cos(el) * 0.135, math.sin(el) * 0.150, math.cos(az) * math.cos(el) * 0.140) for az in np.linspace(-1.15, 1.15, 9)])
    parts.append(sheet(vis, "visor", 60).facing((hc + V(0, 0, 3)) * 1000))
    parts.append(lathe([(0.056, -0.02), (0.052, 0.045), (0.036, 0.085), (0.0005, 0.095)], 12, "mask", frame_z(hc + V(0, -0.075, 0.075), (0, -0.35, 1))))
    parts.append(tb(ck.smooth_path([hc + V(0, -0.105, 0.155), hc + V(0.03, -0.20, 0.17), hc + V(0.10, -0.32, 0.13), hc + V(0.16, -0.42, 0.06)], 3), 0.017, 7, "hose"))
    m.part("fuselage", merge(*parts), 1.1, (0.18, 0.03, 0))
    log("pilot built")


# --------------------------------------------------------------------------
# Stores and small fittings
# --------------------------------------------------------------------------
def fin_plate(root_a, root_b, tip_a, tip_b, thick, mat):
    """Flat fin with bevelled edges: `a` corners lead, `b` corners trail."""
    r0, r1, t0, t1 = (np.asarray(q, float) for q in (root_a, root_b, tip_a, tip_b))
    n = unit(np.cross(r1 - r0, t0 - r0)) * thick / 2
    part = ck.Part(20)
    mids = []
    for a, b in ((r0, r1), (t0, t1)):
        mids.append((a + (b - a) * 0.18, a + (b - a) * 0.82))
    for s in (1, -1):
        rows = [[r0, mids[0][0] + n * s, mids[0][1] + n * s, r1], [t0, mids[1][0] + n * s * 0.6, mids[1][1] + n * s * 0.6, t1]]
        part.merge(sheet(rows, mat, 10).facing(((r0 + t1) / 2 + n * s * 1000) * 1000))
    part.merge(fan([t0, mids[1][0] + n * 0.6, t1, mids[1][0] - n * 0.6], mat, unit((t0 + t1) - (r0 + r1))))
    return part


def build_missile(m):
    """AIM-9M on the wingtip launcher."""
    x, y, tail = 4.815, -0.110, -2.63
    ln, r = 2.87, 0.0635
    c = V(x, y, tail)
    f = at(c)
    m.node("missile_tip_L", "root", f)
    parts = [
        lathe([(0.030, 0.0), (0.055, 0.0), (r, 0.03), (r, ln - 0.34), (0.058, ln - 0.20), (0.043, ln - 0.055)], 14, "msl", f),
        lathe([(0.043, ln - 0.055), (0.030, ln - 0.018), (0.0005, ln)], 14, "seeker", f),
        lathe([(0.030, 0.0), (0.022, 0.05), (0.0005, 0.05)], 10, "black", f).facing((c - V(0, 0, 5)) * 1000),
    ]
    for k in range(4):
        d = rot((0, 0, 1), math.pi / 4 + k * math.pi / 2)[:3, :3] @ V(1, 0, 0)
        g = lambda rad, z: c + d * rad + V(0, 0, z)  # noqa: E731
        parts.append(fin_plate(g(r * 0.9, ln - 0.36), g(r * 0.9, ln - 0.66), g(0.275, ln - 0.58), g(0.255, ln - 0.67), 0.010, "msl"))
        parts.append(fin_plate(g(r * 0.9, 0.62), g(r * 0.9, 0.02), g(0.315, 0.32), g(0.315, 0.02), 0.012, "msl"))
        parts.append(bx((0, 0, 0), (0.05, 0.022, 0.06), "steel", frame_x(g(0.285, 0.035), d, (0, 0, 1)), 0.0))
    m.part("missile_tip_L", merge(*parts), 0.9, (0.25, 0.20, 0.03))
    m.mirror_nodes(["missile_tip_L"])
    # Launcher rail on the tip, replacing the source's spike.
    rail = []
    for z, w, h in ((0.12, 0.020, 0.030), (0.02, 0.060, 0.075), (-0.10, 0.082, 0.105), (-2.42, 0.082, 0.105), (-2.56, 0.060, 0.080)):
        q = [V(4.612 + a, -0.110 + b, z) * 1000 for a, b in ck.round_rect(w, h, 0.012, 1)]
        rail.append(q + [q[0]])
    rail = [ck.loft(rail, "rail")]
    for z in (-0.55, -1.25, -2.05):
        rail.append(bx((4.700, -0.110, z), (0.11, 0.035, 0.16), "steel", None, 0.006))
    q = m.part("fuselage", merge(*rail), 0.8, (0.4, 0.15, 0.06))
    m.copy(q, "fuselage", MIRROR)


def round_body(s, seg, mat, stations, front=True):
    """The source's faceted body of revolution, rebuilt round. Stations come
    from a smooth curve through the source's own rings."""
    q = s.p.reshape(-1, 3)
    z = np.unique(np.round(q[:, 2], 2))
    rings = []
    for c in z:
        g = q[np.abs(q[:, 2] - c) < 0.02]
        # Rings lean, so take each side's extreme over a short stretch.
        rings.append((g[:, 2].mean(), (g[:, 0].min() + g[:, 0].max()) / 2, np.ptp(g[:, 0]) / 2))
    rings = np.array(rings)
    keep = np.concatenate([[True], np.diff(rings[:, 0]) > 0.05])
    rings = rings[keep]
    zs = np.unique(np.concatenate([rings[:, 0], np.linspace(rings[0, 0], rings[-1, 0], stations)]))
    zs = zs[np.concatenate([[True], np.diff(zs) > 0.03])]
    r = monotone(rings[:, 0], rings[:, 2], zs)
    lo, hi = [], []
    for c in rings[:, 0]:
        g = q[np.abs(q[:, 2] - c) < 0.10]
        lo.append(g[:, 1].min())
        hi.append(g[:, 1].max())
    # The axis is tilted; fit it through the ring centres.
    y = np.polyval(np.polyfit(rings[:, 0], (np.array(lo) + np.array(hi)) / 2, 1), zs)
    x = rings[:, 1].mean()
    rows = [[V(x + max(b, 5e-4) * math.sin(a), c + max(b, 5e-4) * math.cos(a), d) for a in np.linspace(0, 2 * math.pi, seg + 1)] for d, b, c in zip(zs, r, y)]
    part = sheet(rows, mat, 50)
    axis = np.array([x, y.mean(), 0.0])
    return inward(part, axis).flip()


def monotone(x, y, at_x):
    """Cubic interpolation that never overshoots its points."""
    h, d = np.diff(x), np.diff(y) / np.diff(x)
    g = np.zeros_like(y)
    for i in range(1, len(y) - 1):
        if d[i - 1] * d[i] > 0:
            w1, w2 = 2 * h[i] + h[i - 1], h[i] + 2 * h[i - 1]
            g[i] = (w1 + w2) / (w1 / d[i - 1] + w2 / d[i])
    g[0], g[-1] = d[0], d[-1]
    i = np.clip(np.searchsorted(x, at_x) - 1, 0, len(h) - 1)
    t = (at_x - x[i]) / h[i]
    return ((1 + 2 * t) * (1 - t) ** 2 * y[i] + t * (1 - t) ** 2 * h[i] * g[i] + t * t * (3 - 2 * t) * y[i + 1] + t * t * (t - 1) * h[i] * g[i + 1])


def build_stores(m, src):
    tank = src.pick("hook_fairing", (1.88, -0.83, 0.395), 648)
    q = m.part("fuselage", round_body(tank, 24, "tank", 13), 0.85, (0.35, 0.12, 0.05))
    m.copy(q, "fuselage", MIRROR)
    fins = [fin_plate((x0, -0.85 + 0.3 * s * 0.4, -1.45), (x0, -0.85 + 0.3 * s * 0.4, -1.86), (1.88 + (x0 - 1.88) * 2.6, -0.83 + 0.30 * s, -1.70), (1.88 + (x0 - 1.88) * 2.6, -0.83 + 0.30 * s, -1.92), 0.012, "tankfin")
            for x0, s in ((1.80, -1), (1.96, -1))]
    pyl = []
    for y, za, zb, w in ((-0.09, 1.15, -1.45, 0.085), (-0.34, 1.05, -1.42, 0.085), (-0.50, 0.72, -1.25, 0.070)):
        ring = [V(1.88 + a, y, z) * 1000 for a, z in ((0, za), (w * 0.5, za - 0.35), (w * 0.5, zb + 0.35), (0.004, zb), (-0.004, zb), (-w * 0.5, zb + 0.35), (-w * 0.5, za - 0.35))]
        pyl.append(ring + [ring[0]])
    q = m.part("fuselage", merge(ck.loft(pyl, "tankfin", (False, True), 25), *fins), 0.6, (0.4, 0.15, 0))
    m.copy(q, "fuselage", MIRROR)
    # Outer wing pylon with its empty launcher.
    pyl = []
    for y, za, zb, w in ((-0.125, -0.66, -1.72, 0.075), (-0.31, -0.72, -1.80, 0.070)):
        ring = [V(3.25 + a, y, z) * 1000 for a, z in ((0, za), (w * 0.5, za - 0.25), (w * 0.5, zb + 0.25), (0.004, zb), (-0.004, zb), (-w * 0.5, zb + 0.25), (-w * 0.5, za - 0.25))]
        pyl.append(ring + [ring[0]])
    lau = []
    for z, w, h in ((0.22, 0.030, 0.035), (0.12, 0.070, 0.090), (-2.25, 0.070, 0.090), (-2.34, 0.045, 0.060)):
        ring = [V(3.25 + a, -0.36 + b, z) * 1000 for a, b in ck.round_rect(w, h, 0.012, 1)]
        lau.append(ring + [ring[0]])
    q = m.part("fuselage", merge(ck.loft(pyl, "tankfin", (False, False), 25), ck.loft(lau, "rail")), 0.6, (0.4, 0.15, 0))
    m.copy(q, "fuselage", MIRROR)
    # Sensor pods on the intake cheeks.
    for sx, z, cy, tris, body in ((-1, 2.6145, -0.986, 176, 51), (1, 2.415, -0.991, 176, 52)):
        pod = src.pick("acc_1_0", (sx * 0.62, cy, z), tris)
        m.part("fuselage", round_body(pod, 16, "pod", 5, front=False), 0.9, (0.4, 0.1, 0))
    for c in ((-0.62, -0.965, 3.27), (0.62, -0.96, 3.47)):
        s = src.pick("acc_1_0", c, 72)
        m.skin("fuselage", s.p, "podglass", None, SIX, density=0.7, lod=MID, deg=60)
    for c in ((-0.58, -0.859, 2.62), (0.58, -0.865, 2.42)):
        s = src.pick("acc_1_0", c, 108)
        m.skin("fuselage", s.p, "tankfin", None, SIX, density=0.5, lod=MID)


TAIL_Z, TAIL_LEN = -5.449, 0.13


def build_details(m, src):
    skins = lambda mesh, c, t, mat, lod=MID: m.skin("fuselage", src.pick(mesh, c, t).p, mat, None, SIX, density=0.8, lod=lod, deg=50)  # noqa: E731
    skins("acc_1_0", (0, -0.103, 8.28), 140, "probe", (0.4, 0.15, 0.03))
    for sx in (1, -1):
        skins("acc_1_0", (sx * 0.25, 0.517, 5.945), 108, "antenna", FINE)
        skins("acc_1_0", (sx * 0.10, 0.563, 5.945), 108, "antenna", FINE)
        # Conical angle-of-attack probes on the radome's shoulders.
        h = m.fus_tree.ray_cast(Vector((sx * 3, 0.10, 6.55)), Vector((-sx, 0, 0)))[0]
        b = np.array(h)
        m.part("fuselage", merge(lathe([(0.030, -0.01), (0.026, 0.010), (0.014, 0.022)], 10, "steel", frame_z(b, (sx, 0, 0), (0, 0, 1))),
                                 tb([b + V(sx * 0.015, 0, 0), b + V(sx * 0.045, 0.0, 0.01), b + V(sx * 0.055, 0.0, 0.13)], [0.013, 0.012, 0.002], 8, "steel")), 0.8)
        # Ventral fins, canted outward.
        m.part("fuselage", fin_plate((sx * 0.50, -0.66, -1.76), (sx * 0.50, -0.66, -3.30), (sx * 0.735, -1.40, -2.32), (sx * 0.735, -1.40, -3.27), 0.045, "ventral"), 0.8, (1.0, 0.5, 0.17))
        # Static wicks on the fixed outer trailing edge.
        for x in (3.85, 4.12, 4.40):
            m.part("fuselage", wick(V(sx * x, -0.138, -2.318)), 0.4)
        # Position lights: red to port, green to starboard.
        lens = "red" if sx > 0 else "green"
        for c, d in ((V(sx * 0.752, -0.505, 3.31), V(sx, 0, 0)), (V(sx * 4.612, -0.052, -0.28), V(0, 1, 0))):
            f = frame_z(c, d, (0, 0, 1)) @ np.diag([1.0, 2.0, 1.0, 1.0])
            m.part("fuselage", lathe([(0.030, -0.006), (0.028, 0.008), (0.016, 0.020), (0.0005, 0.024)], 12, lens, f), 0.8)
    for y, z in ((3.02, -6.52), (2.98, -6.45)):
        m.part("fuselage", wick(V(0, y, z)), 0.4)
    # Anti-collision light on the spine and white tail light.
    y = m.fus_tree.ray_cast(Vector((0, 5, 0.83)), Vector((0, -1, 0)))[0][1]
    m.beacon = V(0, y + 0.045, 0.83)
    m.part("fuselage", merge(lathe([(0.060, -0.010), (0.058, 0.008), (0.044, 0.010)], 16, "steel", frame_z(V(0, y, 0.83), (0, 1, 0))),
                             lathe([(0.043, 0.008), (0.040, 0.034), (0.026, 0.052), (0.0005, 0.058)], 16, "red", frame_z(V(0, y, 0.83), (0, 1, 0)))), 0.8)
    # Rounded fairing over the flat end of the fin base, with the tail light.
    dome = []
    for t in (0.0, 0.25, 0.5, 0.72, 0.9):
        k = math.sqrt(1 - t * t)
        ring = [V(a, 0.698 + 0.02 * t + b, TAIL_Z - TAIL_LEN * t) for a, b in ck.superellipse(0.130 * k, 0.303 * k, 20, 2.0)]
        dome.append(ring + [ring[0]])
    m.part("fuselage", sheet(dome, "aftpaint", 60).facing(V(0, 0.7, -9) * 1000), 0.9, (0.5, 0.2, 0))
    m.part("fuselage", fan(dome[-1][:-1], "aftpaint", (0, 0, -1)), 0.9, MID)
    m.part("fuselage", lathe([(0.030, -0.01), (0.026, 0.012), (0.0005, 0.024)], 12, "white_lamp", frame_z(V(0, 0.716, TAIL_Z - TAIL_LEN * 0.9), (0, 0, -1))), 0.8)
    skins("hook_fairing", (0, 0.805, -0.129), 704, "antenna")
    m.pieces[-1] = redo_blade(m, m.pieces.pop(), 0.022)
    skins("hook_fairing", (0, -0.988, 1.796), 572, "antenna")
    m.pieces[-1] = redo_blade(m, m.pieces.pop(), 0.018)
    # Gun: fairing from the source, barrel cluster and open port.
    fair = src.pick("aft_body", (0.80, 0.287, 2.292), 720)
    m.skin("fuselage", ak.decimate(fair.p, 220), "fus", None, [(1, 0, 0), (-1, 0, 0)], density=0.9, lod=(0.3, 0, 0))
    g = V(0.795, 0.288, 2.965)
    parts = [lathe([(0.055, -0.14), (0.055, 0.012), (0.047, 0.016), (0.044, -0.10), (0.0005, -0.10)], 16, "gun", at(g))]
    for a in np.linspace(0, 2 * math.pi, 6, endpoint=False):
        parts.append(tb([g + V(0.025 * math.cos(a), 0.025 * math.sin(a), -0.10), g + V(0.025 * math.cos(a), 0.025 * math.sin(a), -0.01)], 0.010, 6, "steel"))
    m.part("fuselage", merge(*parts), 1.0)
    log("details built")


def redo_blade(m, piece, thick):
    """Swaps a source blade antenna for a bevelled plate of the same outline."""
    q = piece.p.reshape(-1, 3)
    lo, hi = q.min(0), q.max(0)
    up = lo[1] > 0
    y0, y1 = (lo[1], hi[1]) if up else (hi[1], lo[1])
    m.part("fuselage", fin_plate((0, y0, hi[2]), (0, y0, lo[2]), (0, y1, lo[2] + 0.14), (0, y1, lo[2] + 0.02), thick, "antenna"), 0.8)
    return m.pieces.pop()


def add_empties(m):
    e = {
        "cg": (0, 0, 0), "eye_point_cockpit": tuple(CK_ORIGIN + V(0, 0.92, 0.04)),
        "nozzle_center_0": (0, -0.225, -5.95), "afterburner_plume": (0, -0.225, -5.95),
        "contrail_L": (4.82, -0.11, -2.55), "contrail_R": (-4.82, -0.11, -2.55),
        "gun_muzzle_0": (0.795, 0.288, 3.05),
        "wheel_contact_nose": (0, -1.92, 3.334), "wheel_contact_main_L": (1.18, -1.92, -0.651), "wheel_contact_main_R": (-1.18, -1.92, -0.651),
        "countermeasure_dispenser": (0.45, -0.55, -4.6), "landing_light": (0, -1.05, 3.55),
        "nav_light_L": (4.612, -0.05, -0.28), "nav_light_R": (-4.612, -0.05, -0.28), "nav_light_tail": (0, 0.716, TAIL_Z - TAIL_LEN * 0.9 - 0.02), "beacon": tuple(m.beacon),
        "damage_smoke_engine": (0, 0.1, -4.8), "damage_smoke_wing_L": (2.1, 0.02, -0.8), "damage_smoke_wing_R": (-2.1, 0.02, -0.8),
        "hardpoint_1": (4.815, -0.11, -1.3), "hardpoint_2": (3.25, -0.36, -1.1), "hardpoint_3": (1.88, -0.50, -0.3), "hardpoint_4": (0.62, -0.88, 2.4),
        "hardpoint_5": (0, -0.95, -0.2), "hardpoint_6": (-0.62, -0.88, 2.6), "hardpoint_7": (-1.88, -0.50, -0.3), "hardpoint_8": (-3.25, -0.36, -1.1), "hardpoint_9": (-4.815, -0.11, -1.3),
        "rig_hinged": (0, 0, 0),
    }
    for k, v in e.items():
        m.node(k, "root", at(np.array(v, float)))


# --------------------------------------------------------------------------
# Main
# --------------------------------------------------------------------------
def atlas_layout(m, size):
    """Packs all unique pieces; returns the soup the texture is painted on."""
    uniq = [p for p in m.pieces if p.source is None and not p.glass and p.flat is None]
    uv, isl, k = [], [], 0
    for p in uniq:
        uv.append(p.uv * p.density)
        _, i = np.unique(p.isl, return_inverse=True)
        isl.append(i + k)
        k += i.max() + 1
    uv, isl = np.concatenate(uv), np.concatenate(isl)
    isl_of = isl
    got = ak.pack(uv, isl, 3.0 / size)

    def e(u):
        a, b = u[:, 1] - u[:, 0], u[:, 2] - u[:, 0]
        return np.abs(a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0]).sum() / 2

    scale = math.sqrt(e(got) / e(uv))
    area = {}
    for q in uniq:
        a, b = q.uv[:, 1] - q.uv[:, 0], q.uv[:, 2] - q.uv[:, 0]
        t = np.abs(a[:, 0] * b[:, 1] - a[:, 1] * b[:, 0]) / 2 * q.density**2
        for mt in np.unique(q.mat):
            area[mt] = area.get(mt, 0) + t[q.mat == mt].sum()
    log("atlas area m2: " + ", ".join(f"{a} {b:.1f}" for a, b in sorted(area.items(), key=lambda i: -i[1])[:16]))
    log(f"atlas: {k} islands, fill {e(got):.2f}, {scale * size:.0f} texels/m")
    i = 0
    for p in uniq:
        p_uv = got[i : i + len(p.p)]
        i += len(p.p)
        p.uv, p.isl = p_uv, isl_of[i - len(p.p) : i]
    for p in m.pieces:
        if p.source is not None:
            u = p.source.uv
            p.uv = u[:, ::-1] if np.linalg.det(p.matrix[:3, :3]) < 0 else u
            p.isl = p.source.isl
        elif p.flat is not None:
            # One plain colour for each material, from the middle of its swatch.
            p.uv = np.array([p.flat[k].uv.reshape(-1, 2).mean(0) for k in p.mat])[:, None].repeat(3, 1)
            p.isl = np.zeros(len(p.p), int)
        elif p.glass:
            p.uv, p.isl = np.zeros((len(p.p), 3, 2)), np.zeros(len(p.p), int)
    return uniq, scale


def world_rest(m, node):
    return m.nodes[node].rest


def rest_points(m, piece):
    n = m.nodes[piece.node]
    if n.rest is n.bind:
        return piece.p
    t = n.rest @ np.linalg.inv(n.bind)
    return piece.p @ t[:3, :3].T + t[:3, 3]


FAR_TRIS = {"potato": 23000, 1: 8000, 2: 2000}


def far_pieces(m, level):
    """Simplified copies of the pieces for LOD `level` (1 to 3), or for a
    tier's LOD0 ("high", "potato")."""
    if level == 3:
        return whole_shells(m)
    if level == "potato":
        # The pods' small windows turn ragged when thinned.
        glass = [p for p in m.pieces if p.mat[0] == "podglass"]
        source, shells = [p for p in m.pieces if p.mat[0] != "podglass"], glass
    else:
        source, shells = mid_shells(m) if level == 2 else (m.pieces, [])
    want = [len(p.p) * (1.0 if isinstance(level, str) else p.lod[level - 1]) for p in source]
    if level == "high":
        # Only gear, tyres, bays and the pilot have triangles to spare.
        full, spare = sum(want), [p.mat[0] in ("white", "tyre", "bay", "vest") for p in m.pieces]
        cut = 1 - (full - 39600) / sum(w for w, s in zip(want, spare) if s)
        return [thinned(p, len(p.p) * min(cut, 1)) if s else p for p, s in zip(m.pieces, spare)]
    # Small parts need a few triangles to exist at all, so fit the rest.
    k = 1.0
    for _ in range(20):
        n = [0 if w <= 0 else min(len(p.p), max(FAR_MIN[level], w * k)) for w, p in zip(want, source)]
        k *= (FAR_TRIS[level] * 0.97 - sum(len(q.p) for q in shells)) / sum(n)
    out = shells
    for p, t in zip(source, n):
        # Below two triangles a part is smaller than a pixel.
        if t < 1.5:
            continue
        out.append(thinned(p, t))
    return out


def thinned(p, count):
    """`p` simplified to about `count` triangles."""
    q = Piece()
    for key in Piece.__slots__:
        setattr(q, key, getattr(p, key))
    if count > 0:
        q.p, q.n, q.uv = ak.simplify(p.p, p.n, p.uv, p.isl, int(round(count)))
    return q


FAR_MIN = {"potato": 12, 1: 4, 2: 3}


def shell_piece(pieces, mats, shape, n):
    """One rigid piece of `n` triangles shaped like `shape`, textured from the
    nearest opaque piece of the given materials."""
    src = [p for p in pieces if not p.glass and not p.close and p.mat[0] in mats and not p.node.startswith("missile")]
    q = Piece()
    q.node, q.glass, q.lod = "fuselage", False, SKIN_LOD
    q.p, q.n, q.uv = ak.simplify(*[np.concatenate([getattr(p, k) for p in src]) for k in ("p", "n", "uv", "isl")], n, shape=shape)
    return q


def hull(p):
    """Convex hull of a triangle soup."""
    bm = bmesh.new()
    for q in np.unique(np.round(p.reshape(-1, 3), 4), axis=0):
        bm.verts.new(q)
    got = bmesh.ops.convex_hull(bm, input=bm.verts)
    bmesh.ops.delete(bm, geom=list({g for g in got["geom_interior"] + got["geom_unused"] if isinstance(g, bmesh.types.BMVert)}), context="VERTS")
    bmesh.ops.triangulate(bm, faces=bm.faces)
    out = np.array([[v.co[:] for v in f.verts] for f in bm.faces])
    bm.free()
    return out


def nozzle_cone(seg):
    ring = lambda r, z: [NOZ_C + V(r * math.sin(a), r * math.cos(a), z) for a in np.linspace(0, 2 * math.pi, seg + 1)]  # noqa: E731
    cone = sheet([ring(0.50, 0.05), ring(0.325, -0.56)], "petal")
    return np.array(inward(cone, NOZ_C).flip().p) / 1000


def mid_shells(m):
    """LOD2: the pieces that survive few triangles, and whole shells for the
    fin and the nozzle, whose rudder and petals are too small to see move."""
    def whole(p):
        return p.mat[0] in ("fin", "petal", "petal_in", "seal") or p.mat[0] == "innards" and p.p[..., 1].mean() > 0.9
    lo = m.lo
    keep = [p for p in m.pieces if not whole(p)]
    parts = [("fin", lo["fin"], 70), ("fin", lo["cap"], 30), ("fin", lo["base"], 60), ("petal", nozzle_cone(16), 32)]
    return keep, [shell_piece(m.pieces, (mat,), shape, n) for mat, shape, n in parts]


def whole_shells(m):
    """LOD3: the airframe's uncut shells, since panels cut out for hinges and
    doors fall apart at a few triangles each. Nothing but the missiles moves."""
    lo = m.lo
    mir = lambda p: p[:, ::-1] * V(-1, 1, 1)  # noqa: E731
    parts = [(m.far_fus, 90), (lo["nac"], 46), (lo["aft"], 34), (lo["fin"], 24), (lo["cap"], 10), (lo["base"], 18), (nozzle_cone(6), 12)]
    for k, n in (("wing", 40), ("stab", 10), ("shelf", 8)):
        parts += [(lo[k], n), (mir(lo[k]), n)]
    parts += [(p.p, 18) for p in m.pieces if p.mat[0] == "tank"]
    out = [shell_piece(m.pieces, SHELL_MATS, p, n) for p, n in parts]
    # Glass is not drawn this far away, so the canopy is a dark solid.
    canopy = np.concatenate([p.p for p in m.pieces if p.glass and p.lod[2] > 0])
    out.append(shell_piece(m.pieces, ("black",), hull(canopy), 24))
    # Fills the crack that opens along the rudder at so few triangles, in one
    # plain grey.
    core = shell_piece(m.pieces, ("fin",), hull(np.concatenate([lo["fin"], lo["cap"]])) * V(0.1, 1, 1), 12)
    grey = next(p for p in m.pieces if p.mat[0] == "ventral")
    core.uv = np.broadcast_to(grey.uv[len(grey.uv) // 2].mean(0), core.uv.shape).copy()
    out.append(core)
    for p in m.pieces:
        if p.node.startswith("missile"):
            # The body alone; its fins are smaller than a pixel.
            r = np.hypot(*np.moveaxis(p.p[..., :2] - np.median(p.p.reshape(-1, 3), 0)[:2], -1, 0)).max(1)
            q = thinned(p, 0)
            q.p, q.n, q.uv = ak.simplify(p.p, p.n, p.uv, p.isl, 14, shape=hull(p.p[r < 0.09]))
            out.append(q)
    return out


SHELL_MATS = ("fus", "aft", "nac", "wing", "fin", "stab", "tank", "petal", "shelf")


def export(m, path, images, pieces=None, script="f16c_external.py"):
    from collections import OrderedDict

    pieces = pieces or m.pieces

    w = ak.GlbWriter(f"sortie tools/blender/{script}")
    tex = {k: w.image(k, v) for k, v in images.items()}
    # Two-sided, so a hairline crack shows the far skin and not the sky.
    body = {"name": "mat_airframe", "doubleSided": True, "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.6}}
    if "albedo" in tex:
        body["pbrMetallicRoughness"]["baseColorTexture"] = {"index": tex["albedo"]}
    if "orm" in tex:
        body["pbrMetallicRoughness"].update({"metallicRoughnessTexture": {"index": tex["orm"]}, "metallicFactor": 1.0, "roughnessFactor": 1.0})
        body["occlusionTexture"] = {"index": tex["orm"]}
        body["normalTexture"] = {"index": tex["normal"]}
    glass = {"name": "mat_canopy_glass", "alphaMode": "BLEND", "doubleSided": True,
             "pbrMetallicRoughness": {"baseColorFactor": [0.055, 0.042, 0.020, 0.22], "metallicFactor": 0.0, "roughnessFactor": 0.05}}
    w.j["materials"] = [body, glass]
    index, total = {}, np.zeros(4)
    for name, nd in m.nodes.items():
        groups = OrderedDict()
        for p in pieces:
            if p.node == name:
                groups.setdefault((p.glass, tuple(f > 0 for f in p.lod)), []).append(p)
        mesh = None
        if groups:
            inv = np.linalg.inv(nd.bind)
            prims, targets = [], []
            for (gl, _), ps in groups.items():
                pos = np.concatenate([p.p for p in ps]) @ inv[:3, :3].T + inv[:3, 3]
                nrm = np.concatenate([p.n for p in ps]) @ inv[:3, :3].T
                prims.append((1 if gl else 0, pos, nrm, np.concatenate([p.uv for p in ps])))
                n = [len(pos)] * 4
                targets.append([int(math.ceil(x)) for x in n])
                total += targets[-1]
            mesh = w.mesh(name, prims, {"lod_tris": targets})
        parent = np.eye(4) if nd.parent is None else m.nodes[nd.parent].rest
        index[name] = w.node(name, np.linalg.inv(parent) @ nd.rest, mesh)
        if nd.alt is not None:
            # Stowed children are given relative to their stowed parent.
            par = m.nodes.get(nd.parent)
            pm = parent if par is None or par.alt is None and not stowed_parent(m, nd.parent) else stowed_world(m, nd.parent)
            index[name + "_alt"] = w.node(name + "_alt", np.linalg.inv(pm) @ nd.alt)
            m.alts[name + "_alt"] = nd.parent
    parents = {n: nd.parent for n, nd in m.nodes.items()} | m.alts
    for n, p in parents.items():
        if p is not None:
            w.j["nodes"][index[p]].setdefault("children", []).append(index[n])
    w.j["scenes"][0]["nodes"] = [index["root"]]
    w.save(path)
    log(f"{path}: {int(total[0])} triangles, {len(m.nodes)} nodes, {os.path.getsize(path) / 1e6:.1f} MB")


def stowed_parent(m, name):
    while name is not None:
        if m.nodes[name].alt is not None:
            return True
        name = m.nodes[name].parent
    return False


def stowed_world(m, name):
    nd = m.nodes[name]
    if nd.alt is not None:
        return nd.alt
    if nd.parent is None:
        return nd.rest
    p = m.nodes[nd.parent]
    return stowed_world(m, nd.parent) @ np.linalg.inv(p.rest) @ nd.rest


def png(a) -> bytes:
    b = io.BytesIO()
    Image.fromarray(a).save(b, "PNG")
    return b.getvalue()


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else sys.argv[1:]
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--input", required=True)
    ap.add_argument("--cockpit", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--preview", action="store_true", help="half-size textures, few occlusion samples")
    args = ap.parse_args(argv)
    os.makedirs(args.out_dir, exist_ok=True)
    bpy.ops.wm.read_factory_settings(use_empty=True)

    src = Source(args.input)
    m = Model()
    m.alts = {}
    m.lo = build_airframe(m, src)
    m.field_lazy = m.field
    build_nose_gear(m)
    build_main_gear(m)
    build_duct(m, src)
    build_nozzle(m, src)
    build_hook(m)
    build_canopy(m, src)
    build_cockpit(m, args.cockpit)
    build_pilot(m)
    build_missile(m)
    build_stores(m, src)
    build_details(m, src)
    add_empties(m)
    counts = {}
    for p in m.pieces:
        counts[p.mat[0]] = counts.get(p.mat[0], 0) + len(p.p)
    log(f"{sum(counts.values())} triangles: " + ", ".join(f"{k} {v}" for k, v in sorted(counts.items(), key=lambda i: -i[1])))

    import f16c_paint

    size = 1024 if args.preview else 2048
    uniq, scale = atlas_layout(m, size)
    others = [rest_points(m, p) for p in m.pieces if p.source is not None]
    maps = f16c_paint.paint(m, src, uniq, scale, size, others, args.preview, log, FONT)
    export(m, os.path.join(args.out_dir, "f16c_high_master.glb"), {k: png(maps[k]) for k in ("albedo", "orm", "normal")}, far_pieces(m, "high"))
    export(m, os.path.join(args.out_dir, "f16c_potato_master.glb"), {"albedo": png(maps["potato"])}, far_pieces(m, "potato"))
    for level in (1, 2, 3):
        far = far_pieces(m, level)
        log(f"LOD{level}: {sum(len(p.p) for p in far)} triangles")
        # Geometry only: `bake` takes materials and textures from LOD0.
        for tier in ("high", "potato"):
            export(m, os.path.join(args.out_dir, f"f16c_{tier}_master_lod{level}.glb"), {}, far)


if __name__ == "__main__":
    main()
