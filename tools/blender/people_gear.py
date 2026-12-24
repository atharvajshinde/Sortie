"""Clothes, boots and equipment of `people.py`, all original. Everything is placed with canonical positions, so
the same few numbers fit every body. A `Part` is one surface with its material and its triangle budget."""

from __future__ import annotations

import math
from dataclasses import dataclass

import bpy
import numpy as np
from mathutils.bvhtree import BVHTree

import people_body as pb
import people_kit as pk
from people_body import along, arm_part, collar, forearm, upper_arm
from people_kit import JOINT, Mesh, V, block, lathe, smooth, spline, tube, unit

DM = 0.1


@dataclass
class Part:
    name: str
    mesh: Mesh
    mat: str
    count: tuple  # Triangles at LOD0, LOD1, LOD2; 0 leaves the part out.
    density: float = 1.0  # Texels per metre against the clothes.
    share: str = ""  # Parts with one name here have one piece of the atlas.
    keep: np.ndarray | None = None  # Where triangles matter most.
    low: Mesh | None = None  # Shape for LOD2. Thinning would shred what is thin or made of pieces.

    def coarse(self, low: Mesh) -> "Part":
        self.low = low
        self.count = (*self.count[:2], len(low.t))
        return self


# --------------------------------------------------------------------------
# Rules for places: metres inside the border, negative outside
# --------------------------------------------------------------------------
def rect(a, b, ha, hb, r=0.08):
    """Rounded rectangle of half sizes `ha`, `hb` (decimetres)."""
    x, y = np.abs(a) - (ha - r), np.abs(b) - (hb - r)
    return -DM * (np.hypot(np.maximum(x, 0), np.maximum(y, 0)) + np.minimum(np.maximum(x, y), 0) - r)


def front(c, w):
    """Large in front of the chest and belly, very negative behind and on the arms."""
    return np.where((c[:, 2] > 0.35) & (arm_part(w) < 0.5), 1.0, -1.0)


def chest_pocket(c, w, side):
    return np.minimum(rect(c[:, 0] - side * 0.80, c[:, 1] - 3.62, 0.50, 0.56), front(c, w))


def chest_flap(c, w, side):
    return np.minimum(rect(c[:, 0] - side * 0.80, c[:, 1] - 4.08, 0.54, 0.20, 0.05), front(c, w))


def cargo(c, w, side):
    leg = w[:, JOINT["Thigh" + ("L" if side > 0 else "R")]] + w[:, JOINT["Shin" + ("L" if side > 0 else "R")]]
    x = np.interp(c[:, 1], [-3.7, -0.3], [1.62, 1.35])
    out = np.where((side * c[:, 0] > x) & (leg > 0.5), 1.0, -1.0)
    return np.minimum(rect(c[:, 2] - 0.28, c[:, 1] + 2.35, 0.52, 0.72), out)


def cargo_flap(c, w, side):
    return np.minimum(rect(c[:, 2] - 0.28, c[:, 1] + 1.72, 0.57, 0.20, 0.05), cargo(c * V(1, 0, 1) + V(0, -2.35, 0), w, side))


def ring(c, w, at, half):
    """Band round the body at height `at`."""
    return np.where(arm_part(w) < 0.3, DM * (half - np.abs(c[:, 1] - at)), -1.0)


def vest_shape(c, w):
    neck = -DM * (collar(c) + 0.22 + 0.62 * smooth(0.2, 1.0, c[:, 2]) * smooth(0.9, 0.0, np.abs(c[:, 0])))
    return np.minimum.reduce([neck, 0.16 * (0.36 - arm_part(w)), DM * (c[:, 1] - 0.35)])


def left_out(c, w, outfit):
    """Above zero under the pockets, flaps, cuffs and the belt that LOD2 has only as paint. Metres to their border."""
    own = [f(c, w, s) for f in (cargo, cargo_flap, *(() if outfit in ("vest", "guard") else (chest_pocket, chest_flap))) for s in (1, -1)]
    if outfit == "coverall":
        own.append(ring(c, w, 1.05, 0.20))
    return own


def plate(c, w, sign):
    return np.minimum(rect(c[:, 0], c[:, 1] - 3.90, 1.32, 1.28, 0.34), np.where((c[:, 2] - 0.3) * sign > 0, 1.0, -1.0) * (arm_part(w) < 0.4) - 1e-3)


def straps(c, w):
    return np.where((c[:, 1] > 4.6) & (arm_part(w) < 0.55), DM * (0.26 - np.abs(np.abs(c[:, 0]) - 0.92)), -1.0)


def hairline(c, woman=False):
    """Above zero where hair grows."""
    z = [-1.0, -0.35, 0.0, 0.10, 0.30, 0.42, 0.50, 0.66, 0.74, 1.0, 1.4]
    y = [6.75, 6.85, 7.20, 7.50, 7.62, 7.55, 7.12, 7.12, 7.72, 8.00, 8.02]
    if woman:
        y = [6.85, 6.95, 7.25, 7.50, 7.62, 7.55, 7.35, 7.40, 7.80, 8.02, 8.04]
    return DM * (c[:, 1] - np.interp(c[:, 2], z, y))


# --------------------------------------------------------------------------
# Bare parts from the base mesh
# --------------------------------------------------------------------------
class Skin:
    """Faces of the base mesh sorted into head, eyes and hands."""

    def __init__(self, base: pk.Base):
        self.base = base
        t, u = pk.triangles(base.faces["body"])
        uv = base.uv[u]
        mid = uv.mean(1)
        mouth = (mid[:, 0] > 0.75) & (mid[:, 1] < 0.145)
        ears = (mid[:, 0] < 0.16) & (mid[:, 1] > 0.54) & (mid[:, 1] < 0.64)
        c = base.v
        tall = c[t, 1].min(1) > 5.35
        head = tall & ~mouth & (base.w[t][:, :, [JOINT["Head"], JOINT["Neck"], JOINT["Chest"]]].sum(2) > 0.6).all(1)
        self.head = (t[head], uv[head])
        hand = (forearm(c, base.w)[t] > 0.80).all(1) & (c[t, 0] > 0).all(1)
        self.hand = (t[hand], uv[hand])
        bare = (forearm(c, base.w)[t] > 0.02).all(1) & (c[t, 0] > 0).all(1)
        self.arm = (t[bare], uv[bare])
        self.eye = [pk.triangles(base.faces[f"helper-{s}-eye"]) for s in "lr"]
        no_ears = head & ~ears & (c[t, 1].min(1) > 5.6)
        self.skull = BVHTree.FromPolygons(c.tolist(), t[no_ears].tolist())
        self.solid = BVHTree.FromPolygons(c.tolist(), t[head].tolist())

    def cut(self, body: pb.Body, faces, v=None) -> Mesh:
        t, uv = faces
        m = Mesh(body.v if v is None else v, t, self.base.v, self.base.w, uv)
        return pk.metric(m.tidy())

    def reach(self, theta, y, x0=0.0, z0=0.25, solid=False):
        """Distance from the head's axis to its surface at height `y`, `theta` from the front to the left."""
        d = V(math.sin(theta), 0, math.cos(theta))
        hit = (self.solid if solid else self.skull).ray_cast((V(x0, y, z0) + 4 * d).tolist(), (-d).tolist())
        return 4 - hit[3] if hit[0] is not None else 0.0

    def dome(self, d, mid=(0, 7.60, 0.22)):
        d = unit(d)
        hit = self.skull.ray_cast((V(*mid) + 5 * d).tolist(), (-d).tolist())
        return 5 - hit[3] if hit[0] is not None else 0.9


class Head:
    """Fits headgear made for the base head on a person's head."""

    def __init__(self, body: pb.Body):
        c, v = body.base.v[:13380], body.straight[:13380]
        top = (c[:, 1] > 7.45) & (c[:, 2] < 1.45)
        a = np.array([np.polyfit(c[top, k], v[top, k], 1) for k in range(3)])
        self.k, self.o = a[:, 0] * V(1.015, 1.0, 1.015), a[:, 1]
        self.o[1] += 0.001

    def __call__(self, m: Mesh) -> Mesh:
        o = m.copy()
        o.c = m.p.copy()
        o.p = m.p * self.k + self.o
        return o.rigid("Head")


def sweep(path, across, w, h) -> Mesh:
    """Flat band along `path`: `w` wide along `across`, `h` thick."""
    path = np.asarray(path, float)
    t = unit(np.gradient(path, axis=0))
    a = np.broadcast_to(np.asarray(across, float), path.shape)
    a = unit(a - t * (a * t).sum(1, keepdims=True))
    n = np.cross(t, a)
    rows = [[q - x * w / 2 - y * h / 2, q + x * w / 2 - y * h / 2, q + x * w / 2 + y * h / 2, q - x * w / 2 + y * h / 2] for q, x, y in zip(path, a, n)]
    rows = [[path[0]] * 4, *rows, [path[-1]] * 4]
    return pk.grid(rows, close=True)


# --------------------------------------------------------------------------
# Headgear, in canonical decimetres
# --------------------------------------------------------------------------
def cap_rim(a):
    """Lower edge of the cap, `a` from the front: above the brows and just over the ears."""
    return 7.86 - 0.20 * (0.5 - 0.5 * math.cos(a))


def cap(s: Skin):
    """Field cap: a soft crown with a flat top and a stiff peak."""
    n = 40
    th = np.arange(n) * 2 * math.pi / n
    rim = cap_rim
    rows = []
    # Height over the rim, room over the head, and how far the soft sides fall in.
    for up, out, k in ((-0.02, 0.02, 1.0), (0.0, 0.075, 1.0), (0.19, 0.085, 1.0), (0.22, 0.072, 1.0), (0.40, 0.08, 0.985), (0.55, 0.07, 0.95), (0.64, 0.05, 0.88)):
        r = np.array([max(s.reach(a, rim(a) + 0.04), 0.70) for a in th])
        r = V(*[np.mean([r[(i + j) % n] for j in (-1, 0, 1)]) for i in range(n)]) * k + out
        # Cloth, not card: the sides wave a little.
        r += 0.016 * smooth(0.22, 0.5, up) * np.sin(5 * th + 1.0) * np.cos(2 * th)
        rows.append([(math.sin(a) * q, rim(a) * (1 - 0.6 * smooth(0.2, 0.6, up)) + 0.6 * smooth(0.2, 0.6, up) * 7.80 + up, 0.25 + math.cos(a) * q) for a, q in zip(th, r)])
    top = np.array(rows[-1])
    mid = V(0, 8.60, 0.22)
    for f, y in ((0.85, 0.75), (0.6, 0.96), (0.3, 1.0), (0.0, 0.985)):
        q = mid + (top - mid) * V(f, 0, f)
        q[:, 1] = top[:, 1] + (mid[1] - top[:, 1]) * y
        rows.append(q)
    crown = pk.grid(rows, close=True)
    # Peak: a thin shell, curved down at the sides.
    a = np.linspace(-1.02, 1.02, 15)
    r = np.array([s.reach(q, 7.90) + 0.06 for q in a])
    under, over = [], []
    for f in (0.0, 0.5, 1.0):
        long = 0.66 * np.sqrt(np.maximum(1 - (a / 1.04) ** 2, 0))
        x, z = np.sin(a) * r, 0.25 + np.cos(a) * r
        y = np.array([rim(q) for q in a]) + 0.02 - 0.17 * f * (long / 0.66) - 0.14 * np.abs(a) ** 2 * f
        p = np.stack([x * (1 + 0.05 * f), y, z + f * long], 1)
        over.append(p + V(0, 0.018, 0))
        under.append(p - V(0, 0.018, 0))
    peak = pk.grid([*over, *under[::-1], over[0]])
    return crown, peak


def shell(s: Skin, out, rim, n=44, m=9, lip=0.10) -> Mesh:
    """Helmet: the skull blown up by `out` above the line `rim(theta)`, with a rolled edge."""
    th = np.arange(n) * 2 * math.pi / n
    mid = V(0, 7.60, 0.22)
    r = np.zeros((m, n))
    dirs = np.zeros((m, n, 3))
    for j, a in enumerate(th):
        low = math.atan2(rim(a) - mid[1], 1.0)
        for i in range(m):
            e = low + (math.pi / 2 - low) * i / (m - 0.999)
            dirs[i, j] = V(math.sin(a) * math.cos(e), math.sin(e), math.cos(a) * math.cos(e))
            r[i, j] = s.dome(dirs[i, j])
    for _ in range(4):
        r = 0.4 * r + 0.15 * (np.roll(r, 1, 1) + np.roll(r, -1, 1) + np.r_[r[:1], r[:-1]] + np.r_[r[1:], r[-1:]])
    p = mid + dirs * (r + out)[..., None]
    inner = [mid + dirs[k] * (r[k] + out - lip)[:, None] for k in (0, 2)]
    edge = mid + dirs[0] * (r[0] + out - 0.02)[:, None] - V(0, 0.035, 0)
    return pk.grid([inner[1], inner[0], edge, *p, [p[-1].mean(0) + V(0, 0.004, 0)] * n], close=True)


def cups(s: Skin, side, deep=0.30, r=0.36) -> Mesh:
    ear = V(side * (s.reach(math.pi / 2, 7.25) + 0.05), 7.25, 0.20)
    m = lathe([(0.0, -0.02), (r * 0.94, -0.02), (r * 0.98, 0.09), (r * 0.86, 0.10), (r, 0.13), (r * 0.98, deep * 0.72), (r * 0.80, deep * 0.94), (r * 0.45, deep), (0.0, deep)], 20)
    p = m.p * V(1, 1, 1.18)  # Taller than wide.
    q = np.stack([p[:, 1] * side, p[:, 2], p[:, 0]], 1)
    return pk.outward(Mesh(q @ pk.turn((1, 0, 0), 8).T + ear, m.t))


def headband(s: Skin, out, z=0.16, w=0.20, h=0.055) -> Mesh:
    path = []
    side = s.reach(math.pi / 2, 7.25) + 0.26
    for a in np.linspace(-90, 90, 23):
        d = V(math.sin(math.radians(a)), math.cos(math.radians(a)), 0)
        r = s.dome(d, (0, 7.60, z)) + out
        q = V(0, 7.60, z) + d * r
        q[0] = np.clip(q[0], -side, side)
        path.append(q)
    path = [V(-side, 7.32, z + 0.03), *path, V(side, 7.32, z + 0.03)]
    path = pk.relax(np.array(path), np.array([(i, i + 1, i + 1) for i in range(len(path) - 1)]), 3, amount=0.4)
    return sweep(path, (0, 0, 1), w, h)


def boom(s: Skin, low=False) -> Mesh:
    ear = s.reach(math.pi / 2, 7.25)
    path = spline([(ear + 0.26, 7.10, 0.42), (ear + 0.20, 6.86, 0.85), (ear - 0.12, 6.70, 1.36), (0.34, 6.60, 1.66), (0.15, 6.58, 1.74)], 5)
    if low:
        return tube(path[[0, 10, -1]], (0.035, 0.035, 0.09), 3, caps=False)
    mic = lathe([(0, -0.13), (0.075, -0.11), (0.095, 0), (0.075, 0.11), (0, 0.13)], 10)
    mic = Mesh(mic.p @ pk.turn((0, 0, 1), 90).T + V(0.10, 6.58, 1.75), mic.t)
    return pk.join([tube(path, 0.026, 6), mic])


def goggles(s: Skin, low=False):
    """Clear eye protection pushed up on the shell, with its strap."""
    if low:
        # Further out, as the coarse shell is.
        near = lambda q, y, out: V(math.sin(q), 0, math.cos(q)) * (s.reach(q, 8.03) + out) + V(0, y, 0.25)  # noqa: E731
        return few([[near(q, y, out) for q in np.linspace(-0.68, 0.68, 5)] for y, out in ((8.02, 0.22), (8.06, 0.42), (8.36, 0.34), (8.40, 0.10))], close=False)
    a = np.linspace(-0.68, 0.68, 13)
    rows = []
    for y, out in ((8.03, 0.21), (8.06, 0.33), (8.32, 0.31), (8.35, 0.17)):
        rows.append([V(math.sin(q), 0, math.cos(q)) * (s.reach(q, min(y, 8.05)) + out - 0.5 * max(y - 8.1, 0)) + V(0, y, 0.25) for q in a])
    return pk.grid([*rows, rows[0]])


# --------------------------------------------------------------------------
# Shapes for LOD2
# --------------------------------------------------------------------------
def few(rows, close=True) -> Mesh:
    return pk.grid(rows, close=close)


def low_cap(s: Skin, n=9):
    """Crown and peak of `cap`, a little larger so that no hair or skin comes through the flat sides."""
    th = np.arange(n) * 2 * math.pi / n
    r = np.array([max(s.reach(a, cap_rim(a) + 0.04), 0.70) for a in th]) / math.cos(math.pi / n) + 0.13
    rim = [(math.sin(a) * q, cap_rim(a) - 0.02, 0.25 + math.cos(a) * q) for a, q in zip(th, r)]
    top = [(math.sin(a) * q, 8.46, 0.25 + math.cos(a) * q) for a, q in zip(th, r * 0.95)]
    a = np.linspace(-0.95, 0.95, 5)
    q = np.array([s.reach(k, 7.90) + 0.06 for k in a])
    long = 0.62 * np.sqrt(np.maximum(1 - (a / 1.04) ** 2, 0))
    near = [(math.sin(k) * x, cap_rim(k) + 0.02, 0.25 + math.cos(k) * x) for k, x in zip(a, q)]
    far = [(math.sin(k) * x, cap_rim(k) - 0.15 - 0.14 * k * k, 0.25 + math.cos(k) * x + f) for k, x, f in zip(a, q, long)]
    peak = few([near, far], close=False)
    if peak.normals()[:, 1].mean() < 0:
        peak.t = peak.t[:, ::-1]
    return few([rim, top, [(0, 8.60, 0.22)] * n]), peak


def low_shell(s: Skin, out, rim, n=8) -> Mesh:
    mid, rows = V(0, 7.60, 0.22), []
    for f in (0.0, 0.5):
        row = []
        for a in np.arange(n) * 2 * math.pi / n:
            low = math.atan2(rim(a) - mid[1], 1.0)
            e = low + (math.pi / 2 - low) * f
            d = V(math.sin(a) * math.cos(e), math.sin(e), math.cos(a) * math.cos(e))
            row.append(mid + d * (s.dome(d) / math.cos(math.pi / n) + out))
        rows.append(row)
    return few([*rows, [(0, 7.60 + s.dome((0, 1, 0)) + out, 0.22)] * n])


def low_cup(s: Skin, side) -> Mesh:
    x = s.reach(math.pi / 2, 7.25)
    ring = [[(side * (x + o), 7.25 + 0.42 * k * math.cos(a), 0.20 + 0.36 * k * math.sin(a)) for a in np.arange(6) * math.pi / 3] for o, k in ((0.02, 1.0), (0.30, 0.9))]
    return few([*ring, [(side * (x + 0.36), 7.25, 0.20)] * 6])


def low_eye(ball: Mesh) -> Mesh:
    """The visible part of an eye as a flat hexagon just in front of the lids, which are too coarse to frame it."""
    x = 0.31 * np.sign(ball.c[:, 0].mean())
    ring = [(x + 0.135 * math.cos(a), 7.285 + 0.058 * math.sin(a)) for a in np.arange(6) * math.pi / 3]
    p = []
    for q in [(x, 7.285), *ring]:
        d = np.linalg.norm(ball.c[:, :2] - V(*q), axis=1)
        i = np.argsort(np.where(ball.c[:, 2] > 1.2, d, 9.0))[:3]
        k = 1 / (d[i] + 1e-3)
        p.append((ball.p[i] * k[:, None]).sum(0) / k.sum() + V(0, 0, 0.0055))
    return Mesh(p, [(0, 1 + i, 1 + (i + 1) % 6) for i in range(6)])


def low_box(size) -> Mesh:
    """Box without its back."""
    x, y, z = (0.5 * k for k in size)
    a = [(-x, -y), (x, -y), (x, y), (-x, y)]
    return Mesh([(*q, -z) for q in a] + [(*q, z) for q in a], [t for i in range(4) for t in ((i, (i + 1) % 4, 4 + (i + 1) % 4), (i, 4 + (i + 1) % 4, 4 + i))] + [(4, 5, 6), (4, 6, 7)])


def low_rifle() -> Mesh:
    def beam(a, b, w, h):
        """Four sides from `a` to `b` on the line of the barrel, or down from it."""
        a, b = V(*a), V(*b)
        side = V(1, 0, 0)
        up = unit(np.cross(side, b - a))
        return few([[q + side * x * w / 2 + up * y * h / 2 for x, y in ((-1, -1), (1, -1), (1, 1), (-1, 1))] for q in (a, b)])

    return pk.join([beam((0, 0.004, -0.10), (0, 0.004, 0.30), 0.040, 0.062), beam((0, 0.010, 0.30), (0, 0.010, 0.47), 0.022, 0.022),
                    beam((0, -0.010, -0.30), (0, 0.0, -0.10), 0.038, 0.075), beam((0, -0.02, 0.045), (0, -0.17, 0.09), 0.024, 0.056), beam((0, 0.03, 0.02), (0, 0.09, 0.02), 0.036, 0.062)])


# --------------------------------------------------------------------------
# Boots
# --------------------------------------------------------------------------
class Boot:
    """Left boot, made once from the base foot; every person wears it in their size."""

    def __init__(self, base: pk.Base):
        t, _ = pk.triangles(base.faces["body"])
        c = base.v
        foot = (c[t, 1] < -6.55).all(1) & (c[t, 0] > 0).all(1)
        m = Mesh(c * DM, t[foot]).tidy()
        # Cap the leg so that the remesher sees a solid.
        ob = pk.to_blender("foot", m, uv=False)
        pk.edit(ob)
        bpy.ops.mesh.select_all(action="DESELECT")
        bpy.ops.mesh.select_non_manifold()
        bpy.ops.mesh.edge_face_add()
        bpy.ops.object.mode_set(mode="OBJECT")
        a = ob.modifiers.new("solid", "REMESH")
        a.mode, a.voxel_size = "VOXEL", 0.0045
        e = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
        e.calc_loop_triangles()
        p = np.array([v.co[:] for v in e.vertices])
        t = np.array([q.vertices[:] for q in e.loop_triangles])
        pk.drop(ob)
        # Leather over a sock: thicker, and smooth over the toes.
        p = pk.relax(p, t, 30)
        p = p + pk.normals(p, t) * 0.0095
        p = pk.relax(p, t, 6)
        ground = c[:13380, 1].min() * DM
        y = p[:, 1] - ground
        # A round toe box, straight sides to the sole and a stiff heel.
        p[:, 1] = ground + np.where(y < 0.012, 0.012 + (y - 0.012) * 0.2, y)
        m, _ = pk.clip(Mesh(p, t), (ground + 0.262) - p[:, 1])
        self.ankle = base.bone(c, "foot.L") * DM
        toe = 0.5 * (base.bone(c, "toe1-1.L") + base.bone(c, "toe5-1.L")) * DM
        self.ground = ground
        self.dir = unit((toe - self.ankle) * V(1, 0, 1))
        self.length = np.ptp(m.p[m.p[:, 1] < ground + 0.05] @ self.dir)
        yaw = math.degrees(math.atan2(self.dir[0], self.dir[2]))
        turn = pk.turn((0, 1, 0), -yaw)
        # Own frame: ankle over the origin, toe along +Z, ground at zero.
        m.p = (m.p - V(self.ankle[0], ground, self.ankle[2])) @ turn.T
        self.upper = m
        self.upper.c = m.p / DM
        self.sole = self.make_sole()
        self.laces = self.make_laces()

    def make_sole(self) -> Mesh:
        low = self.upper.p[self.upper.p[:, 1] < 0.022][:, [0, 2]]
        a = np.arange(30) * 2 * math.pi / 30
        z0, z1 = low[:, 1].min(), low[:, 1].max()
        line = []
        for q in a:
            # Widest point of the foot in each direction, kept convex.
            d = V(math.sin(q), math.cos(q))
            mid = V(low[:, 0].mean(), 0.5 * (z0 + z1))
            line.append((low - mid) @ d)
        reach = np.array([v.max() for v in line])
        mid = V(low[:, 0].mean(), 0.5 * (z0 + z1))
        # The outline as the envelope of its tangents.
        der = np.gradient(np.r_[reach[-2:], reach, reach[:2]])[2:-2] / (a[1] - a[0])
        o = np.stack([mid[0] + np.sin(a) * reach + np.cos(a) * der, mid[1] + np.cos(a) * reach - np.sin(a) * der], 1)
        rows = []
        for y, k in ((0.016, -0.006), (0.016, 0.0030), (0.011, 0.0042), (0.000, 0.0036), (-SOLE_DROP, 0.0010), (-SOLE_DROP, -0.012)):
            v = unit(o - mid) * k + o
            wave = np.zeros(len(a))
            if y < 0.001:
                wave = 0.007 * np.exp(-(((o[:, 1] - (z0 + 0.36 * (z1 - z0))) / 0.022) ** 2))  # The arch before the heel.
            rows.append(np.stack([v[:, 0], y + wave, v[:, 1]], 1))
        m = pk.grid([[[mid[0], 0.012, mid[1]]] * 30, *rows, [[mid[0], -SOLE_DROP, mid[1]]] * 30], close=True)
        m.c = m.p / DM
        return m

    def make_laces(self) -> Mesh:
        tree = BVHTree.FromPolygons(self.upper.p.tolist(), self.upper.t.tolist())
        parts = []
        for k in range(8):
            f = k / 7
            y, tilt = 0.085 + 0.155 * f, 1.0 - 0.75 * f
            row = []
            for x in np.linspace(-0.019, 0.019, 5):
                src = V(x, y + 0.10 * tilt, 0.20)
                hit = tree.ray_cast(src.tolist(), unit(V(0, -0.75 * tilt, -1)).tolist())
                if hit[0] is not None:
                    row.append(np.array(hit[0]) + np.array(hit[1]) * 0.002)
            if len(row) == 5:
                parts.append(tube(row, 0.0021, 4))
        m = pk.join(parts)
        m.c = m.p / DM
        return m

    def fitted(self, m: Mesh, body: pb.Body, side) -> Mesh:
        """This part on the foot of `body`."""
        b, v = body.base, body.straight
        ankle = b.bone(v, "foot.L")
        toe = 0.5 * (b.bone(v, "toe1-1.L") + b.bone(v, "toe5-1.L"))
        d = unit((toe - ankle) * V(1, 0, 1))
        foot = v[(b.v[:, 1] < -7.5) & (b.v[:, 0] > 0)][:, :]
        k = np.ptp(foot @ d) / np.ptp((b.v[(b.v[:, 1] < -7.5) & (b.v[:, 0] > 0)] * DM) @ self.dir)
        wide = 0.5 * (k + body.scale / DM)
        o = m.copy()
        r = pk.turn((0, 1, 0), math.degrees(math.atan2(d[0], d[2])))
        # The shaft leans with the shin.
        up = smooth(0.10, 0.26, m.p[:, 1])[:, None]
        shin = unit(b.bone(v, "lowerleg01.L") - ankle)
        o.p = (m.p * V(wide, k, k)) @ r.T
        o.p += up * V(shin[0] / shin[1], 0, shin[2] / shin[1]) * (o.p[:, 1:2] - 0.10 * k)
        o.p += V(ankle[0], pb.SOLE_M, ankle[2])
        name = "L"
        if side < 0:
            o = o.moved(np.diag([-1.0, 1.0, 1.0]))
            name = "R"
        o.w = np.zeros((len(o.p), len(pk.JOINTS)))
        s = smooth(0.075, 0.135, m.p[:, 1] - 0.10 * np.clip(m.p[:, 2], -0.1, 0.1))
        o.w[:, JOINT["Shin" + name]], o.w[:, JOINT["Foot" + name]] = s, 1 - s
        return o


SOLE_DROP = pb.SOLE_M  # The boot's own ground is the bare foot's.


# --------------------------------------------------------------------------
# Rifle: an invented short carbine, no maker's marks. Metres, muzzle along +Z, up +Y.
# --------------------------------------------------------------------------
def rifle() -> Mesh:
    p = [
        block((0.036, 0.058, 0.200), 0.005, (0, 0.0, 0.0)),  # receiver
        block((0.030, 0.012, 0.330), 0.002, (0, 0.035, 0.08)),  # rail
        block((0.044, 0.046, 0.200), 0.010, (0, 0.006, 0.200)),  # hand guard
        lathe([(0, 0), (0.0085, 0), (0.0085, 0.13), (0.012, 0.132), (0.012, 0.18), (0.005, 0.181), (0, 0.178)], 10).moved(pk.turn((1, 0, 0), 90), (0, 0.010, 0.295)),
        lathe([(0, 0), (0.015, 0), (0.015, 0.12), (0, 0.12)], 10).moved(pk.turn((1, 0, 0), -90), (0, 0.004, -0.095)),
        block((0.036, 0.052, 0.120), 0.010, (0, -0.006, -0.225)),  # stock
        block((0.040, 0.112, 0.022), 0.006, (0, -0.022, -0.292)),  # butt
        block((0.030, 0.095, 0.036), 0.009).moved(pk.turn((1, 0, 0), 20), (0, -0.068, -0.070)),  # grip
        block((0.036, 0.040, 0.062), 0.009, (0, 0.066, 0.015)),  # sight
        lathe([(0, 0), (0.014, 0.0), (0.014, 0.012), (0, 0.012)], 10).moved(pk.turn((1, 0, 0), 90), (0, 0.068, 0.044)),
    ]
    mag = [(V(0, -0.028 - 0.030 * k, 0.040 + 0.0035 * k * k), None) for k in range(6)]
    p.append(sweep([q for q, _ in mag], (0, 0, 1), 0.056, 0.024))
    guard = spline([(0, -0.028, -0.045), (0, -0.056, -0.038), (0, -0.056, 0.004), (0, -0.028, 0.014)], 4)
    p.append(tube(guard, 0.0032, 5))
    m = pk.join(p)
    m.c = m.p / DM
    return m


# --------------------------------------------------------------------------
# Dressing
# --------------------------------------------------------------------------
def two_sides(c):
    """Above zero on the front half of the clothes. The border runs along the side seams, over the shoulders and
    along the arms, where a tailor puts it."""
    side = np.abs(c[:, 0:1]) * V(1, 0, 0) + c * V(0, 1, 1)
    trunk = c[:, 2] - np.interp(c[:, 1], [-7.6, -3.7, 0, 3, 5.4], [-0.05, 0.16, 0.25, 0.25, 0.12])
    d = unit(pb.WRIST - pb.ELBOW)
    n = unit(V(0, 0, 1) - d * d[2])
    upper = side[:, 2] - 0.14
    fore = (side - pb.ELBOW) @ n
    t = smooth(-0.35, 0.35, (side - pb.ELBOW) @ d)
    arm = upper * (1 - t) + fore * t
    k = smooth(1.75, 2.15, side[:, 0] + 0.35 * (c[:, 1] - 4.6)) * (c[:, 1] > 1.4)
    return trunk * (1 - k) + arm * k


def halves(m: Mesh) -> Mesh:
    """Front and back piece, each flattened on its own."""
    s = two_sides(m.c)
    out = []
    for k in (s, -s):
        a, _ = pk.clip(m, k)
        a = largest(pk.weld(a))
        out.append(pk.unwrap(a, np.zeros((0, 2), int)))
    return pk.weld(pk.join(out))


def largest(m: Mesh, least=60) -> Mesh:
    """Without crumbs of a few triangles."""
    root = np.arange(len(m.p))
    while True:
        low = root[m.t].min(1)
        new = root.copy()
        for k in range(3):
            np.minimum.at(new, m.t[:, k], low)
        new = new[new]
        if (new == root).all():
            break
        root = new
    n = np.bincount(root[m.t[:, 0]], minlength=len(root))
    m.t = m.t[n[root[m.t[:, 0]]] >= min(least, n.max())]
    return m.tidy()


def flat(m: Mesh) -> Mesh:
    return pk.unwrap(m, angle=66.0)


def neck_collar(body: pb.Body, s: Skin, stand=False) -> Mesh:
    """Shirt collar: up round the neck, folded down, open in front."""
    a = np.radians(np.linspace(-168, 168, 37))
    r = np.array([s.reach(math.pi - q, 5.95, z0=0.15) for q in a])
    r = np.convolve(np.r_[r[:2], r, r[-2:]], np.ones(5) / 5, "valid")
    gap = 0.16 * smooth(math.radians(130), math.radians(168), np.abs(a))
    rows = []
    shape = ((5.50, 0.16), (5.80, 0.13), (6.02, 0.12), (6.06, 0.17), (5.86, 0.30), (5.60, 0.44), (5.585, 0.41)) if not stand else ((5.50, 0.20), (5.85, 0.15), (6.12, 0.13), (6.15, 0.17), (5.85, 0.20), (5.48, 0.26))
    for y, out in shape:
        drop = 0.34 * smooth(1.2, 3.0, np.abs(a))
        pts = [(math.sin(q) * (k + out + g), y - f + 0.03, 0.15 - math.cos(q) * (k + out * 0.9 + g)) for q, k, f, g in zip(a, r, drop, gap)]
        rows.append([body.at(p) for p in pts])
    m = pk.grid(rows)
    m.c = np.zeros_like(m.p)
    w = np.zeros((len(m.p), len(pk.JOINTS)))
    w[:, JOINT["Chest"]] = 1.0
    m.w = w
    m.c = m.p / body.scale
    return m


BUDGET = (12000, 2500, 500)


def within_budget(parts: list[Part]) -> list[Part]:
    """Thins all parts of a person evenly if they are over a level's budget."""
    for lv, most in enumerate(BUDGET):
        fixed = [lv == 2 and p.low is not None for p in parts]
        given = sum(p.count[lv] for p, f in zip(parts, fixed) if f)
        n = sum(min(len(p.mesh.t), p.count[lv]) for p, f in zip(parts, fixed) if not f)
        for p, f in zip(parts, fixed):
            if n + given > most and not f:
                p.count = tuple(int(min(len(p.mesh.t), q) * (most - 8 - given) / n) if i == lv else q for i, q in enumerate(p.count))
    return parts


def dress(base: pk.Base, look: pb.Look, body: pb.Body, cloth: Mesh) -> list[Part]:
    """All parts of one person, full detail, not yet in the atlas."""
    skin, head = Skin(base), Head(body)
    parts: list[Part] = []

    def add(*a, **k) -> Part:
        parts.append(Part(*a, **k))
        return parts[-1]

    outfit = look.outfit
    c, w = cloth.c, cloth.w
    hat = {"vest": "cap", "utility": "cap", "guard": "helmet", "rolled": "cranial"}.get(outfit, "cap" if look.woman else "")

    pressed = np.full(len(c), -1.0)
    if outfit == "vest":
        pressed = vest_shape(c, w)
    if outfit == "guard":
        pressed = np.maximum.reduce([plate(c, w, 1), plate(c, w, -1), straps(c, w), ring(c, w, 3.30, 0.62)])

    def sewn(field, *a, **k):
        """A layer on the clothes. The cloth under it gives way, or it would show through where both are coarse."""
        nonlocal pressed
        pressed = np.maximum(pressed, field)
        return pk.patch(cloth, field, *a, **k)

    # Clothes, without what the vest or the armour hides.
    hide = np.full(len(c), -1.0)
    if outfit == "vest":
        hide = vest_shape(c, w) - 0.030
    if outfit == "guard":
        hide = np.maximum(plate(c, w, 1), plate(c, w, -1)) - 0.030
    edge = np.minimum.reduce([-DM * (collar(c) - 0.10), -DM * 3 * (forearm(c, w) - (0.93 if outfit != "rolled" else 0.12)), DM * (c[:, 1] + (6.95 if outfit != "coverall" else 7.42)), -hide])
    suit = "coverall" if outfit == "coverall" else "camo"

    # Pockets and flaps lie on the cloth and follow its folds.
    if outfit in ("coverall", "utility", "rolled", "vest"):
        for s in (1, -1):
            if outfit != "vest":
                add("pocket", flat(sewn(chest_pocket(c, w, s), 0.0045, 0.004, soft=8)), suit, (110, 24, 0))
                add("flap", flat(sewn(chest_flap(c, w, s), 0.0095, 0.003, soft=8)), suit, (80, 14, 0))
    for s in (1, -1):
        add("cargo", flat(sewn(cargo(c, w, s), 0.012, 0.007, soft=8)), suit, (130, 30, 0))
        add("cargo flap", flat(sewn(cargo_flap(c, w, s), 0.018, 0.004, soft=8)), suit, (80, 14, 0))
    if outfit != "rolled":
        for s, n in ((1, "L"), (-1, "R")):
            cuff = np.where(w[:, JOINT["Forearm" + n]] + w[:, JOINT["Hand" + n]] > 0.5, DM * 2.9 * (0.055 - np.abs(forearm(c, w) - 0.885)), -1.0)
            add("cuff", flat(pk.patch(cloth, cuff, 0.006, 0.003, soft=3)), suit, (90, 24, 0))
    else:
        for s, n in ((1, "L"), (-1, "R")):
            roll = np.where(w[:, JOINT["Forearm" + n]] + w[:, JOINT["UpperArm" + n]] > 0.6, DM * 2.4 * (0.105 - np.abs(along(c, pb.ELBOW, pb.WRIST) - 0.03)), -1.0)
            add("roll", flat(sewn(roll, 0.012, 0.012, soft=4)), suit, (150, 40, 10))
    if outfit != "coverall":
        # Hem of the jacket over the trousers.
        hem = ring(c, w, *((0.24, 0.24) if outfit == "vest" else (0.62, 0.62)))
        fade = lambda q: 0.011 * smooth(1.24, 0.7, q[:, 1])  # noqa: E731
        add("hem", halves(sewn(hem, fade, 0.003, soft=4)), suit, (320, 80, 26))
    else:
        add("belt", halves(sewn(ring(c, w, 1.05, 0.20), 0.005, 0.003, soft=6)), "suitbelt", (200, 50, 0))
    add("collar", flat(neck_collar(body, skin)), suit, (300, 80, 14))

    under = cloth.copy()
    under.p = under.p - cloth.normals() * (0.007 * smooth(0.002, 0.010, pressed))[:, None]
    under, _ = pk.clip(under, edge)
    suit_mesh = halves(pk.weld(under))
    q = np.abs(suit_mesh.c) * V(1, 0, 0) + suit_mesh.c * V(0, 1, 1)
    near = np.min([np.linalg.norm(q - j, axis=1) / k for j, k in ((pb.ELBOW, 0.8), (pb.KNEE, 0.9), (pb.SHOULDER, 1.0), (pb.HIP, 1.3))], axis=0)
    parts.insert(0, Part("cloth", suit_mesh, suit, (3500, 860, 184), keep=0.45 + 0.4 * smooth(1.3, 0.7, near)))

    # Boots.
    boot = Boot(base)
    for s in (1, -1):
        for name, m, count in (("upper", boot.upper, (420, 92, 20)), ("sole", boot.sole, (150, 40, 10)), ("laces", boot.laces, (128, 0, 0))):
            f = boot.fitted(m, body, s)
            f.c = m.c
            u = flat(m)
            f.uv = u.uv if s > 0 else u.uv[:, ::-1]
            if s < 0:
                assert (f.t[:, ::-1] == m.t).all()
            add("boot " + name, f, {"upper": "boot", "sole": "sole", "laces": "lace"}[name], count, 0.95, "boot " + name)

    # Hands: bare, or gloves over the cuff.
    gloves = outfit != "coverall" or look.woman
    v = body.v
    if outfit == "rolled":
        m = skin.cut(body, skin.arm)
        m, _ = pk.clip(m, DM * (0.90 - forearm(m.c, m.w)))
        for s in (1, -1):
            add("arm", mirror(m, s), "arm", (260, 60, 12), 0.9, "arm " + look.name)
    m = skin.cut(body, skin.hand, v)
    if gloves:
        m, _ = pk.clip(m, DM * 3 * (forearm(m.c, m.w) - (0.86 if outfit == "rolled" else 0.93)))
        k = smooth(1.0, 0.86, forearm(m.c, m.w))
        m.p = pk.relax(m.p, m.t, 2) + m.normals() * (0.0016 + 0.006 * k)[:, None]
    keep = smooth(1.0, 1.3, forearm(m.c, m.w))
    for s in (1, -1):
        add("hand", mirror(m, s), "glove" if gloves else "hand", (860, 150, 24), 1.5, ("hand short glove" if outfit == "rolled" else "hand glove") if gloves else "hand " + look.name, keep)

    # Head.
    m = lips_shut(skin.cut(body, skin.head))
    under = np.array([cap_rim(q) for q in np.arctan2(m.c[:, 0], m.c[:, 2] - 0.25)]) + 0.10
    hidden = {"cap": DM * (m.c[:, 1] - under), "helmet": DM * (m.c[:, 1] - 8.05), "cranial": DM * (m.c[:, 1] - 8.05), "": np.full(len(m.p), -1.0)}[hat]
    # The neck ends inside the collar.
    m, _ = pk.clip(m, np.minimum.reduce([-hidden, DM * (m.c[:, 1] - 5.45), DM * (collar(m.c) + 0.14 - 0.22 * smooth(0.9, 0.2, m.c[:, 2]))]))
    face = smooth(0.7, 1.2, m.c[:, 2]) * smooth(6.1, 6.5, m.c[:, 1])
    add("head", m, "skin", (2900, 600, 104), 3.0, keep=0.15 + 0.85 * face)
    # The mouth of the base mesh is open to the inside. This closes it a few millimetres behind the lips.
    x = np.linspace(-0.27, 0.27, 9)
    rows = [[body.at((q, y, 1.515 - 1.9 * q * q - back)) for q in x] for y, back in ((6.53, 0.09), (6.615, 0.035), (6.70, 0.09))]
    add("mouth", flat(Mesh(pk.grid(rows).p, pk.grid(rows).t).rigid("Head")), "mouth", (32, 16, 0), 1.0, "mouth")
    for t, u in skin.eye:
        e = Mesh(body.v, t, base.v, base.w, base.uv[u]).tidy()
        e, _ = pk.clip(e, DM * (e.c[:, 2] - 1.19))
        add("eye", pk.metric(e.rigid("Head")), "eye", (84, 24, 0), 5.0).coarse(low_eye(e).rigid("Head"))
    hair, _ = pk.clip(m, np.minimum(hairline(m.c, look.woman) + 0.001, DM * 9))
    hm = hair.copy()
    hm.uv = None
    thick = 0.007 if look.woman else 0.0045
    hm = pk.patch(hm, hairline(hm.c, look.woman) + 0.0005, thick, 0.006, soft=1)
    if len(hm.t) > 20:
        add("hair", flat(hm), "hair", (420, 110, 26), 1.2)
    if look.woman:
        b = lathe([(0, -0.26), (0.20, -0.22), (0.33, -0.08), (0.34, 0.06), (0.22, 0.20), (0, 0.25)], 14)
        # Half sunk into the hair at the back of the head.
        b.p = b.p @ pk.turn((1, 0, 0), 74).T + V(0, 7.14, 0.25 - skin.reach(math.pi, 7.14) - 0.13)
        add("bun", flat(head(b)), "hair", (120, 36, 10), 1.2)

    if hat == "cap":
        crown, peak = cap(skin)
        lows = low_cap(skin)
        olive = "" if suit == "camo" else " olive"
        for n, q, count, low in (("crown", crown, (560, 130, 0), lows[0]), ("peak", peak, (112, 56, 0), lows[1])):
            add("cap " + n, head(flat(q)), "cap" + olive, count, 1.1, f"cap {n}{olive}").coarse(head(low))
    if hat == "helmet":
        rim = lambda a: 7.98 - 0.42 * smooth(0.7, 1.15, abs(wrap(a))) + 0.10 * smooth(1.15, 1.5, abs(wrap(a))) * smooth(2.2, 1.8, abs(wrap(a))) - 0.34 * smooth(1.9, 2.6, abs(wrap(a)))  # noqa: E731
        add("helmet", head(flat(shell(skin, 0.24, rim))), "helmet", (900, 200, 0), 1.0).coarse(head(low_shell(skin, 0.24, rim)))
        y0 = skin.reach(0.0, 8.05) + 0.25 + 0.24
        add("mount", head(flat(pk.join([block((0.34, 0.36, 0.10), 0.03, (0, 8.30, y0 - 0.06)), block((0.20, 0.16, 0.16), 0.03, (0, 8.24, y0))]))), "black", (60, 24, 0))
        full = skin.cut(body, skin.head)
        q = full.c
        d = unit(V(0, 7.70 - 5.98, 0.40 - 1.12))
        off = (q - V(0, 7.70, 0.40)) @ V(0, d[2], -d[1])
        band = np.where((q[:, 1] > 5.9) & (q[:, 1] < 7.75) & (q[:, 2] > 0.1), DM * (0.085 - np.abs(off)), -1.0)
        full.uv = None
        add("chin strap", flat(largest(pk.patch(full, band, 0.0028, 0.0015, soft=2), 8)), "strap", (220, 50, 10))
    if hat == "cranial":
        rim = lambda a: 8.00 - 0.50 * smooth(0.75, 1.2, abs(wrap(a))) - 0.32 * smooth(1.9, 2.6, abs(wrap(a)))  # noqa: E731
        add("cranial", head(flat(shell(skin, 0.17, rim, lip=0.08))), "cranial", (760, 180, 0), 1.0).coarse(head(low_shell(skin, 0.17, rim)))
        add("goggles", head(flat(goggles(skin))), "lens", (100, 40, 0)).coarse(head(goggles(skin, True)))
    if outfit in ("vest", "rolled") or look.name == "CrewChief":
        mat = {"vest": "defender", "rolled": "defender dark"}.get(outfit, "headset")
        for s in (1, -1):
            m = flat(cups(skin, s))
            add("cup", head(m), mat, (260, 64, 0), 1.0, f"{mat} {s}").coarse(head(low_cup(skin, s)))
        if outfit != "rolled":
            add("headband", head(flat(headband(skin, 0.17 if hat else 0.09))), mat, (200, 60, 14))
    if look.name == "CrewChief":
        add("boom", head(flat(boom(skin))), "black", (260, 60, 0)).coarse(head(boom(skin, True)))
        add("cable", flat(cable(body, head)), "black", (560, 130, 0)).coarse(cable(body, head, True))

    kit(body, look, cloth, add)
    if outfit == "vest":
        vest = pk.patch(cloth, vest_shape(c, w), 0.013, 0.006, soft=14)
        add("vest", halves(vest), "vest", (1100, 260, 62), 1.4)
        for s, n in ((1, "L"), (-1, "R")):
            add("wand", flat(wand(body, s)), "wand", (190, 60, 0), 0.8).coarse(wand(body, s, True))
    if outfit == "guard":
        armour(body, cloth, add)
    return within_budget(parts)


def lips_shut(m: Mesh) -> Mesh:
    """Joins the lips. In the base mesh they stand 3 mm apart, and every coarser level would tear them open."""
    e = np.sort(np.concatenate([m.t[:, [0, 1]], m.t[:, [1, 2]], m.t[:, [2, 0]]]), 1)
    e, n = np.unique(e, axis=0, return_counts=True)
    rim = np.unique(e[n == 1])
    rim = rim[(np.abs(m.c[rim, 0]) < 0.3) & (np.abs(m.c[rim, 1] - 6.62) < 0.08) & (m.c[rim, 2] > 1.3)]
    up, low = rim[m.c[rim, 1] > 6.614], rim[m.c[rim, 1] <= 6.614]
    partner = up[np.argmin(np.abs(m.c[low, 0][:, None] - m.c[up, 0][None]), axis=1)]
    x = np.argsort(m.p[up, 0])
    line = np.argsort(m.p[low, 0])
    mid = 0.5 * (m.p[up, 1] + np.interp(m.p[up, 0], m.p[low[line], 0], m.p[low[line], 1]))
    assert len(x) > 8 and len(low) > 5
    m.p[up, 1] = mid
    # The upper lip has more points. One left without a partner would leave a slit, so it joins its neighbour.
    used = np.unique(partner)
    joined = used[np.argmin(np.abs(m.c[up, 0][:, None] - m.c[used, 0][None]), axis=1)]
    m.p[up] = m.p[joined]
    m.p[low] = m.p[partner]
    # The picture closes too. Coarser levels span the lips and would show what lies between them.
    place = np.zeros((len(m.p), 2))
    place[m.t.ravel()] = m.uv.reshape(-1, 2)
    line = place.copy()
    for k in used:
        line[k] = 0.5 * (place[k] + place[low[partner == k]].mean(0))
    place[up], place[low] = line[joined], line[partner]
    m.uv = np.where(np.isin(m.t, rim)[..., None], place[m.t], m.uv)
    return pk.weld(m)


def wrap(a):
    return (a + math.pi) % (2 * math.pi) - math.pi


def mirror(m: Mesh, side) -> Mesh:
    if side > 0:
        return m.copy()
    o = m.moved(np.diag([-1.0, 1.0, 1.0]))
    w = m.w.copy()
    for i, n in enumerate(pk.JOINTS):
        if n[-1] in "LR":
            w[:, JOINT[n[:-1] + ("R" if n[-1] == "L" else "L")]] = m.w[:, i]
    o.w = w
    return o


def palm(body: pb.Body, side):
    """Middle of the closed hand, and the direction in which a held stick leaves it on the side of the thumb."""
    ring = [body.base.grip[k, "L"] for k in (2, 3, 4, 5)]
    mid, axis = np.mean(ring, 0), unit(ring[0] - ring[3])
    return (mid, axis) if side > 0 else (mid * V(-1, 1, 1), axis * V(-1, 1, 1))


def wand(body: pb.Body, side, low=False) -> Mesh:
    """Lit marshalling wand in the closed hand."""
    mid, axis = palm(body, side)
    m = lathe([(0, -0.085), (0.014, -0.083), (0.0155, -0.06), (0.0155, 0.055), (0.0205, 0.062), (0.0205, 0.082), (0.0175, 0.086), (0.0175, 0.30), (0.013, 0.318), (0, 0.322)], 14)
    if low:
        m = lathe([(0.017, -0.085), (0.017, 0.066), (0.020, 0.074), (0.018, 0.322)], 4)
    r = pk.unit(np.stack([np.cross(axis, V(0, 0, 1)), axis, np.cross(np.cross(axis, V(0, 0, 1)), axis)], 0)).T
    o = Mesh(m.p @ r.T + mid, m.t, m.p / DM)
    return pk.outward(o).rigid("Hand" + ("L" if side > 0 else "R"))


def cable(body: pb.Body, head: Head, low=False) -> Mesh:
    """From the left ear cup over the shoulder and down to a box on the belt."""
    a = V(0.98, 6.95, 0.10) * head.k + head.o
    pts = [a, a + V(0.022, -0.075, -0.012), body.at((0.95, 5.72, 0.45)) + V(0.004, 0.034, 0.03), body.at((0.98, 5.1, 0.95)) + V(0, 0.01, 0.036),
           body.at((0.92, 3.9, 1.45)) + V(0, 0, 0.040), body.at((1.05, 2.4, 1.25)) + V(0, 0, 0.040), body.at((1.42, 1.35, 0.95)) + V(0.01, 0, 0.038), body.at((1.62, 0.95, 0.55)) + V(0.032, 0, 0.018)]
    m = tube(np.array(pts)[[0, 1, 2, 4, 5, 7]], 0.0045, 3, caps=False) if low else tube(spline(pts, 8), 0.0034, 6)
    m.c = m.p / DM
    y = m.p[:, 1]
    top, low = a[1] - 0.02, body.at((0.95, 5.72, 0.45))[1] + 0.02
    h = smooth(low, top, y)
    k = body.joints
    s = smooth(k[JOINT["Spine"]][1], k[JOINT["Chest"]][1] + 0.05, y)
    m.w = np.zeros((len(y), len(pk.JOINTS)))
    m.w[:, JOINT["Head"]] = h
    m.w[:, JOINT["Chest"]] = (1 - h) * s
    m.w[:, JOINT["Hips"]] = (1 - h) * (1 - s)
    return m


def on_belt(body: pb.Body, cloth: Mesh, place, size, bevel=0.006, tilt=0.0) -> tuple[Mesh, np.ndarray, np.ndarray]:
    """Box on the outside of the belt at the canonical `place`; also its middle and frame."""
    i = np.argmin(np.linalg.norm(cloth.c - V(*place), axis=1))
    near = np.linalg.norm(cloth.c - V(*place), axis=1) < 0.35
    n = unit((cloth.normals()[near]).mean(0) * V(1, 0, 1))
    r = np.stack([np.cross(V(0, 1, 0), n), V(0, 1, 0), n], 1) @ pk.turn((0, 0, 1), tilt)
    mid = cloth.p[i] + n * (0.5 * size[2] + 0.004)
    m = block(size, bevel)
    m.c = m.p / DM
    m.p = m.p @ r.T + mid
    return m.rigid("Hips"), mid, r


def kit(body: pb.Body, look: pb.Look, cloth: Mesh, add) -> None:
    """What hangs on the belt."""
    outfit = look.outfit
    if look.name in ("Mechanic", "Technician"):
        m, mid, r = on_belt(body, cloth, (-1.72, 0.25, 0.30), (0.105, 0.150, 0.046), 0.010)
        flap = block((0.110, 0.055, 0.010), 0.004)
        flap.c = flap.p / DM
        flap.p = (flap.p + V(0, 0.032, 0.027)) @ r.T + mid
        add("tool pouch", flat(pk.join([m, flap.rigid("Hips")])), "leather", (88, 44, 0)).coarse(low_box((0.105, 0.150, 0.056)).moved(r, mid).rigid("Hips"))
        tools = []
        for x, l, rad in ((-0.034, 0.070, 0.0095), (-0.008, 0.055, 0.011), (0.020, 0.080, 0.008), (0.040, 0.048, 0.006)):
            t = lathe([(0, 0), (rad * 0.7, 0), (rad, 0.02), (rad, l - 0.012), (rad * 0.6, l), (0, l)], 9)
            t.c = t.p / DM + V(10 * x, 5, 0)
            t.p = (t.p + V(x, 0.066, -0.004)) @ r.T + mid
            tools.append(t.rigid("Hips"))
        add("tools", flat(pk.join(tools)), "handle", (240, 60, 0))
        lamp, mid, r = on_belt(body, cloth, (1.72, 0.45, 0.35), (0.045, 0.120, 0.034), 0.010)
        add("torch", flat(lamp), "black", (44, 20, 0))
    if look.name == "CrewChief":
        m, mid, r = on_belt(body, cloth, (1.70, 0.62, 0.35), (0.066, 0.110, 0.036), 0.007)
        knob = lathe([(0, 0), (0.008, 0), (0.008, 0.012), (0, 0.013)], 8)
        knob.c = knob.p / DM
        knob.p = (knob.p + V(-0.016, 0.054, 0)) @ r.T + mid
        add("box", flat(pk.join([m, knob.rigid("Hips")])), "black", (76, 28, 0)).coarse(low_box((0.066, 0.110, 0.036)).moved(r, mid).rigid("Hips"))
        rag, mid, r = on_belt(body, cloth, (-1.55, 0.15, -0.35), (0.085, 0.17, 0.016), 0.007, 6)
        add("rag", flat(rag), "rag", (44, 20, 0)).coarse(low_box((0.085, 0.17, 0.016)).moved(r, mid).rigid("Hips"))
    if outfit == "rolled":
        m, mid, r = on_belt(body, cloth, (-1.70, 0.25, 0.35), (0.080, 0.130, 0.040), 0.009)
        add("pouch", flat(m), "leather", (44, 20, 0)).coarse(low_box((0.080, 0.130, 0.040)).moved(r, mid).rigid("Hips"))


def armour(body: pb.Body, cloth: Mesh, add) -> None:
    """Plate carrier with pouches, and the slung rifle."""
    c, w = cloth.c, cloth.w
    add("side band", halves(pk.patch(cloth, ring(c, w, 3.30, 0.62), 0.016, 0.006, soft=16)), "carrier", (420, 90, 22))
    add("shoulder straps", flat(largest(pk.patch(cloth, straps(c, w), 0.016, 0.005, soft=10))), "carrier", (300, 70, 16))
    for s, n in ((1, "front plate"), (-1, "back plate")):
        m = pk.patch(cloth, plate(c, w, s), 0.040, 0.016, soft=60)
        add(n, flat(largest(m)), "carrier", (330, 80, 22))
    top = pk.patch(cloth, plate(c, w, 1), 0.040, 0.016, soft=60)
    mid = lambda x, y: top.p[np.argmin(np.linalg.norm(top.c[:, :2] - V(x, y), axis=1))]  # noqa: E731

    def pouch(name, x, y, size, count, mat="carrier"):
        a, b, d, e = mid(x, y), mid(x + 0.25, y), mid(x - 0.25, y), mid(x, y + 0.25)
        up = unit(e - a)
        n = unit(np.cross(b - d, up))
        n = n if n[2] > 0 else -n
        r = np.stack([np.cross(up, n), up, n], 1)
        m = block(size, 0.008)
        lid = block((size[0] + 0.004, size[1] * 0.42, 0.008), 0.003, (0, size[1] * 0.31, size[2] / 2 + 0.002))
        m = pk.join([m, lid]) if mat == "carrier" else m
        m.c = m.p / DM
        m.p = m.p @ r.T + a + n * (size[2] / 2 - 0.003)
        part = add(name, flat(m.rigid("Chest")), mat, count)
        if count[2]:
            part.coarse(low_box(size).moved(r, a + n * (size[2] / 2 - 0.003)).rigid("Chest"))

    for k, x in enumerate((-0.84, 0.0, 0.84)):
        pouch("magazines", x, 3.02, (0.078, 0.125, 0.034), (88, 40, 10))
    pouch("map pouch", 0.0, 4.35, (0.150, 0.085, 0.020), (88, 40, 0))
    pouch("radio", 1.02, 4.45, (0.052, 0.120, 0.036), (44, 20, 0), "black")

    # The rifle hangs across the chest, muzzle down to the left.
    g = rifle()
    aim = unit(V(0.80, -0.60, 0.04))
    side = unit(np.cross(V(0, 0, 1), aim))
    out = np.cross(aim, side)
    r = np.stack([-out, side if side[1] > 0 else -side, aim], 1)
    if np.linalg.det(r) < 0:
        r[:, 0] *= -1
    at = mid(-0.05, 2.75) + V(0.0, 0.0, 0.070)
    g.p = g.p @ r.T + at
    add("rifle", flat(g.rigid("Chest")), "rifle", (620, 200, 0), 1.0).coarse(low_rifle().moved(r, at).rigid("Chest"))
    butt, fore = r @ V(0, 0.0, -0.285) + at, r @ V(0, -0.012, 0.20) + at
    pts = [fore, body.at((1.62, 3.3, 1.05)) + V(0.012, 0, 0.040), body.at((1.30, 4.6, 0.95)) + V(0.004, 0.012, 0.034), body.at((0.95, 5.45, 0.30)) + V(0.004, 0.034, 0.008),
           body.at((0.60, 5.05, -0.42)) + V(0, 0.01, -0.040), body.at((-0.45, 4.1, -0.62)) + V(0, 0, -0.060), body.at((-1.40, 3.0, -0.25)) + V(-0.016, 0, -0.036), body.at((-1.60, 2.7, 0.45)) + V(-0.030, 0, 0.01),
           body.at((-1.35, 2.9, 1.1)) + V(-0.016, 0, 0.050), butt]
    path = spline(pts, 5)
    n = unit(path - (body.at((0, 3.9, 0.25)) * V(1, 0, 1) + path * V(0, 1, 0)))
    m = sweep(path, np.cross(unit(np.gradient(path, axis=0)), n), 0.030, 0.0025)
    m.c = m.p / DM
    add("sling", flat(m.rigid("Chest")), "strap", (320, 110, 30))
