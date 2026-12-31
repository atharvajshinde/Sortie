"""Small parts of the F-22A and F-35A that only the High model shows up close.

Called by `stealth_jets_external.py`. Everything here is laid onto the skin by
casting rays at it, so it follows the airframe wherever that changes. Places
and sizes come from looking at public photographs; they are estimates, not a
survey. Positions are in the source's frame, whose ground is y = 0, unless a
name ends in `_cg`.
"""

from __future__ import annotations

import math

import numpy as np
from mathutils import Vector

import airframe_kit as ak
import f16c_external as fx
from f16c_external import MIRROR, SIX, V, bx, frame_y, frame_z, lathe, merge, sheet, tb, unit

DOWN, UP = V(0, -1, 0), V(0, 1, 0)
NONE = (0.0, 0.0, 0.0)
SWATCH_Z = -1.0


# --------------------------------------------------------------------------
# Plates that follow the skin
# --------------------------------------------------------------------------
class Face:
    """Maps two coordinates to a point on a surface and its outward normal.
    `top` and `belly` take (x, z), `side` takes (z, y)."""

    def __init__(self, tree, out, start=4.0, sx=1):
        self.tree, self.out, self.start, self.sx = tree, np.asarray(out, float), start, sx

    def __call__(self, a, b):
        o = V(self.sx * self.start, b, a) if self.out[0] else V(a, self.start * self.out[1], b)
        h, n, _, _ = self.tree.ray_cast(Vector(o), Vector(-self.out))
        if h is None:
            raise LookupError(f"no skin at ({a:.2f}, {b:.2f})")
        n = np.array(n)
        return np.array(h), n if n @ self.out > 0 else -n


def top(j):
    return Face(j.body_tree, UP)


def belly(j):
    return Face(j.body_tree, DOWN)


def side(j, sx, start=2.0):
    return Face(j.body_tree, (sx, 0, 0), start, sx)


def cells(rows):
    """Triangles between rows of points in the two face coordinates."""
    out = []
    for r, s in zip(rows[:-1], rows[1:]):
        for i in range(len(r) - 1):
            out += [(r[i], r[i + 1], s[i + 1]), (r[i], s[i + 1], s[i])]
    return out


def oblong(a0, a1, b0, b1, na=1, nb=1, teeth=0.0):
    """A rectangle whose two ends at b0 and b1 are saw-toothed by `teeth`."""
    a = np.linspace(a0, a1, na + 1)
    b = np.linspace(b0, b1, nb + 1)
    out = cells([[(x, y) for x in a] for y in b])
    if teeth:
        s = math.copysign(teeth, b1 - b0)
        for p, q in zip(a[:-1], a[1:]):
            out += [((p, b0), (q, b0), ((p + q) / 2, b0 - s)), ((p, b1), (q, b1), ((p + q) / 2, b1 + s))]
    return out


def hexagon(a, b, w, h, cut=0.45):
    """Six-sided shape `w` by `h` about (a, b), narrower at both ends of b."""
    k = w / 2 * (1 - cut)
    return cells([[(a - k, b - h / 2), (a + k, b - h / 2)], [(a - w / 2, b), (a + w / 2, b)], [(a - k, b + h / 2), (a + k, b + h / 2)]])


def laid(face, flat, lift):
    """Lays flat triangles on the surface, `lift` metres above it."""
    memo = {}

    def put(q):
        key = (round(float(q[0]), 5), round(float(q[1]), 5))
        if key not in memo:
            p, n = face(*q)
            memo[key] = p + n * lift
        return memo[key]

    p = np.array([[put(q) for q in t] for t in flat])
    n = np.cross(p[:, 1] - p[:, 0], p[:, 2] - p[:, 0])
    keep = np.linalg.norm(n, axis=1) > 1e-9
    p, n = p[keep], n[keep]
    back = n @ face.out < 0
    p[back] = p[back][:, ::-1]
    return p


def plate(j, face, flat, lift=0.004, mat="fus", node="fuselage", rim="seam", sink=0.002):
    """A thin raised plate with a dark seam round it. Returns its two pieces."""
    m = j.m
    p = laid(face, flat, lift)
    field = m.field if mat in ("fus", "nac", "wing") else None
    a = m.skin(node, p, mat, field, [face.out], lod=NONE, edges=True, deg=20)
    if field is None:
        plain(j, a)
    e, wall, up = fx.boundary(p), [], []
    n = ak.face_normals(p)
    # A shallow slope instead of a step, lit like the skin: seen from afar, an
    # upright rim is a row of dark dots.
    for i, k in zip(*np.nonzero(e)):
        q, r = p[i, k], p[i, (k + 1) % 3]
        d = unit(np.cross(r - q, n[i])) * 0.010 - face.out * (lift + sink)
        wall += [(r, q, q + d), (r, q + d, r + d)]
        up += [n[i], n[i]]
    b = plain(j, m.skin(node, np.array(wall), rim, None, SIX, lod=NONE))
    b.n = np.repeat(np.array(up)[:, None], 3, 1)
    return [a, b]


def plain(j, *pieces):
    """Gives small parts one colour for each material instead of a place of
    their own in the texture, which the skin needs more."""
    m = j.m
    book = j.__dict__.setdefault("swatches", {})
    for q in pieces:
        for k in np.unique(q.mat):
            if k not in book:
                # Out of sight inside the body; `stealth_jets_paint` knows the place.
                x, r = 0.14 * (len(book) - 7), 0.06
                c = [V(x + a * r, 0, SWATCH_Z + b * r) for a, b in ((-1, -1), (-1, 1), (1, 1), (1, -1))]
                book[k] = m.skin("fuselage", np.array([[c[0], c[1], c[2]], [c[0], c[2], c[3]]]), k, None, [UP], lod=NONE)
        q.flat = book
        # Copies look for the swatch's place in the texture, so it goes first.
    ours = set(map(id, book.values()))
    m.pieces.sort(key=lambda p: id(p) not in ours)
    return pieces[0]


def small(j, node, *parts):
    return plain(j, j.m.part(node, merge(*parts), 1.0, NONE))


def twin(j, pieces, node="fuselage"):
    """The same parts on the other side, sharing their texture."""
    for q in pieces:
        if q is not None:
            j.m.copy(q, node, MIRROR)


# --------------------------------------------------------------------------
# Fittings
# --------------------------------------------------------------------------
def window(j, face, a, b, w, h, mirror=True, cut=0.45):
    """Dark sensor window in a six-sided frame."""
    got = plate(j, face, hexagon(a, b, w + 0.05, h + 0.05, cut), 0.004, "frame")
    got += plate(j, face, hexagon(a, b, w, h, cut), 0.007, "podglass", rim="frame")
    if mirror:
        twin(j, got)


def vent(j, face, a0, a1, b0, b1, slats, mirror=True, across=True):
    """Dark opening with a frame and slats over it."""
    m = j.m
    got = plate(j, face, oblong(a0, a1, b0, b1, 2, 2), 0.002, "well")
    parts = []
    line = lambda p, q, r, mat: tb([(lambda s: s[0] + s[1] * 0.004)(face(*(np.array(p) + (np.array(q) - p) * t))) for t in (0, 0.5, 1)], r, 4, mat)  # noqa: E731
    for p, q in (((a0, b0), (a1, b0)), ((a1, b0), (a1, b1)), ((a1, b1), (a0, b1)), ((a0, b1), (a0, b0))):
        parts.append(line(p, q, 0.011, "slat"))
    for t in np.linspace(0, 1, slats + 2)[1:-1]:
        p, q = ((a0, b0 + (b1 - b0) * t), (a1, b0 + (b1 - b0) * t)) if across else ((a0 + (a1 - a0) * t, b0), (a0 + (a1 - a0) * t, b1))
        parts.append(line(p, q, 0.007, "slat"))
    got.append(small(j, "fuselage", *parts))
    if mirror:
        twin(j, got)


def strip(j, face, p, q, width, mirror=True):
    """Formation light: a pale strip from p to q in a thin frame."""
    p, q = np.array(p, float), np.array(q, float)
    d = unit(q - p)
    s = np.array([-d[1], d[0]])
    rows = lambda w, e: cells([[p - d * e - s * w, p - d * e + s * w], [(p + q) / 2 - s * w, (p + q) / 2 + s * w], [q + d * e - s * w, q + d * e + s * w]])  # noqa: E731
    got = plate(j, face, rows(width / 2 + 0.010, 0.010), 0.003, "frame")
    got += plate(j, face, rows(width / 2, 0.0), 0.006, "strip")
    if mirror:
        twin(j, got)


def probe(j, face, a, b, length=0.11):
    """L-shaped air data probe on a round base, pointing forward."""
    p, n = face(a, b)
    fwd = V(0, 0, 1)
    parts = [lathe([(0.034, -0.008), (0.032, 0.004), (0.018, 0.008)], 12, "steel", frame_z(p, n, (0, 0, 1))),
             tb([p, p + n * 0.040 + fwd * 0.012, p + n * 0.055 + fwd * 0.040, p + n * 0.055 + fwd * (0.04 + length)], [0.011, 0.010, 0.009, 0.003], 7, "steel")]
    twin(j, [small(j, "fuselage", *parts)])


def around(a0, a1, b0, b1, pitch):
    """Points along the border of a rectangle, a pitch apart."""
    out = []
    for p, q in (((a0, b0), (a1, b0)), ((a1, b0), (a1, b1)), ((a1, b1), (a0, b1)), ((a0, b1), (a0, b0))):
        n = max(1, int(round(math.hypot(q[0] - p[0], q[1] - p[1]) / pitch)))
        out += [(p[0] + (q[0] - p[0]) * i / n, p[1] + (q[1] - p[1]) * i / n) for i in range(n)]
    return out


def hatch(j, face, a0, a1, b0, b1, na=2, nb=2, teeth=0.0, bolts=0.0, mat="fus", lift=0.003):
    """Raised access panel with a row of bolts just inside its edge, twice in
    each `bolts` metres; the paint adds the row on the skin round it."""
    plate(j, face, oblong(a0, a1, b0, b1, na, nb, teeth), lift, mat)
    if bolts:
        view = "side" if face.out[0] else "top" if face.out[1] > 0 else "bottom"
        j.__dict__.setdefault("bolted", []).append((view, mat, a0, a1, b0, b1))
        heads = []
        for a, b in around(a0, a1, b0, b1, bolts / 2):
            # Just inside the edge.
            a, b = (a0 + a1) / 2 + (a - (a0 + a1) / 2) * (1 - 0.036 / abs(a1 - a0)), (b0 + b1) / 2 + (b - (b0 + b1) / 2) * (1 - 0.036 / abs(b1 - b0))
            p, n = face(a, b)
            heads.append(lathe([(0.0055, 0.0), (0.0002, 0.0022)], 6, "bolt", frame_z(p + n * (lift - 0.0002), n, (0, 0, 1) if abs(n[2]) < 0.9 else (1, 0, 0))))
        small(j, "fuselage", *heads)


def fairing(j, face, x, z0, z1, width, height, node="fuselage", mat="wing", cut0=False, cut1=False):
    """Long blister along z on the wing. `cut0` and `cut1` leave it full at
    that end, where it meets its other half."""
    rows = []
    for t in np.linspace(0, 1, 9):
        s = t if not (cut0 or cut1) else (0.5 + t / 2 if cut0 else t / 2)
        k = math.sin(math.pi * min(max(s, 0.0), 1.0)) ** 0.6
        row = []
        for a in np.linspace(-1, 1, 9):
            p, n = face(x + a * width / 2 * (0.25 + 0.75 * k), z0 + (z1 - z0) * t)
            row.append(p + face.out * (height * k * math.cos(a * math.pi / 2) ** 0.7 - 0.006 if abs(a) < 1 else -0.006))
        rows.append(row)
    far = np.mean([r[4] for r in rows], axis=0) + face.out * 5
    p = np.array(sheet(rows, mat, 60).facing(far * 1000).p) / 1000
    q = j.m.skin(node, p, mat, None, [face.out], density=1.0, lod=NONE, deg=70)
    return [q]


# --------------------------------------------------------------------------
# Doors and bays
# --------------------------------------------------------------------------
def door_detail(j, node, b, x0, x1, hinge, teeth, depth=0.10):
    """Saw teeth on both ends of a belly door that is closed in the bind pose,
    and ribs, hinges and latches on its inner side. `x0` < `x1` are the door's
    edges and `hinge` the one it turns on."""
    m, f = j.m, belly(j)
    m.close = True
    for z, s in ((b["z0"], -1), (b["z1"], 1)):
        a = np.linspace(x0 + 0.004, x1 - 0.004, teeth + 1)
        flat = cells([[(x, z - s * 0.03) for x in a], [(x, z) for x in a]])
        flat += [((p, z), (q, z), ((p + q) / 2, z + s * depth)) for p, q in zip(a[:-1], a[1:])]
        plate(j, f, flat, 0.003, "nac", node)

    def inner(x, z, up=0.040):
        p, n = f(x, z)
        return p - n * up

    parts = []
    lo, hi = x0 + 0.03, x1 - 0.03
    n = max(4, int(round((b["z1"] - b["z0"]) / 0.24)))
    zs = np.linspace(b["z0"] + 0.05, b["z1"] - 0.05, n)
    for z in zs:
        parts.append(tb([inner(x, z) for x in np.linspace(lo, hi, 4)], 0.013, 4, "bay", (False, False)))
    for x in (lo, hi):
        parts.append(tb([inner(x, z) for z in zs[:: max(1, n // 6)]] + [inner(x, zs[-1])], 0.013, 4, "bay", (False, False)))
    free = lo if hinge == x1 else hi
    arm = 1 if hinge == x1 else -1
    for z in np.linspace(b["z0"] + 0.18, b["z1"] - 0.18, 4 if n < 10 else 7):
        # Goose-neck hinge.
        h = inner(hinge - arm * 0.02, z, 0.03)
        parts.append(tb([inner(hinge - arm * 0.12, z), h + V(0, 0.035, 0), h + V(arm * 0.015, 0.055, 0)], [0.016, 0.014, 0.012], 6, "white"))
        parts.append(tb([h + V(arm * 0.012, 0.055, -0.03), h + V(arm * 0.012, 0.055, 0.03)], 0.010, 8, "steel"))
        q = inner(free, z + 0.06, 0.045)
        parts.append(bx(q, (0.035, 0.030, 0.050), "steel", None, 0.004))
    # The rod that drives the door, along its middle rib.
    z = zs[n // 2]
    a, c = inner(hinge - arm * 0.05, z, 0.11), inner((lo + hi) / 2, z, 0.045)
    parts += [tb([a, (a + c) / 2], 0.019, 8, "white"), tb([(a + c) / 2, c], 0.011, 6, "chrome")]
    small(j, node, *parts)
    m.close = False


def bay_detail(j, b, roof, launchers=(), deep=True, sides=2):
    """Frames, pipes, cables and boxes in a lined bay."""
    m = j.m
    m.close = True
    x0, x1, z0, z1 = b["x0"], b["x1"], b["z0"], b["z1"]
    w, length = x1 - x0, z1 - z0
    parts = []
    ribs = np.linspace(z0 + 0.13, z1 - 0.13, max(4, int(length / 0.30)))
    for x, s in ((x0, 1), (x1, -1)):
        for z in ribs:
            low = j.belly_y(x, z) + 0.05
            parts.append(bx((x + s * 0.013, (low + roof) / 2, z), (0.026, max(roof - low, 0.02), 0.020), "bay"))
        # Two shelves along the wall that the frames tie into.
        low = max(j.belly_y(x, z) for z in ribs)
        for k in (0.30, 0.72) if deep else (0.5,):
            y = low + (roof - low) * k
            parts.append(bx((x + s * 0.010, y, (z0 + z1) / 2), (0.020, 0.018, length - 0.04), "bay"))
        # Pipes and cable runs, clamped at every other frame.
        for i, (k, r, mat) in enumerate(((0.42, 0.009, "steel"), (0.50, 0.007, "hydraulic"), (0.58, 0.012, "rubber"), (0.84, 0.007, "steel"))):
            if not deep and i > 1:
                break
            y = low + (roof - low) * k
            path = [V(x + s * 0.036, y, z0 + 0.02)]
            for n, z in enumerate(ribs[:-1]):
                path.append(V(x + s * (0.036 + 0.006 * ((n + i) % 2)), y + 0.004 * ((n * 7 + i) % 3 - 1), z))
            path.append(V(x + s * 0.036, y, z1 - 0.02))
            parts.append(tb(path, r, 8, mat, (False, False)))
            if deep:
                parts += [bx((x + s * 0.038, y, z), (0.030, r * 2 + 0.012, 0.014), "steel") for z in ribs[::2]]
        if deep:
            for z, size, mat in ((z0 + length * 0.17, (0.07, 0.10, 0.20), "black"), (z0 + length * 0.57, (0.06, 0.12, 0.14), "white"), (z0 + length * 0.80, (0.07, 0.08, 0.24), "steel")):
                y = low + (roof - low) * 0.20
                c = V(x + s * size[0] / 2, y, z)
                parts.append(bx(c, size, mat, None, 0.008))
                parts.append(tb([c + V(s * 0.01, size[1] / 2, size[2] * 0.3), c + V(s * 0.02, size[1] / 2 + 0.05, size[2] * 0.3), c + V(0, size[1] / 2 + 0.09, size[2] * 0.6)], 0.008, 5, "rubber", (False, False)))
    # Along the roof.
    for k, r, mat in ((0.33, 0.011, "steel"), (0.40, 0.007, "hydraulic"), (0.62, 0.014, "rubber"), (0.70, 0.007, "steel")):
        parts.append(tb([V(x0 + w * k, roof - 0.034, z0 + 0.02), V(x0 + w * k + 0.01, roof - 0.034, (z0 + z1) / 2), V(x0 + w * k, roof - 0.034, z1 - 0.02)], r, 5, mat, (False, False)))
    for p in launchers:
        parts += launcher(p, roof, deep)
    q = small(j, "fuselage", *parts)
    if sides > 1:
        twin(j, [q])
    m.close = False


def launcher(p, roof, deep):
    """Ejector rail over a missile, held to the bay's roof by two frames. `p`
    is the hardpoint, where the missile's back touches the rail."""
    z0, z1 = p[2] - 1.15, p[2] + 1.05
    if not deep:
        z0, z1 = p[2] - 1.0, p[2] + 0.75
    y = p[1]
    parts = [bx((p[0], y + 0.035, (z0 + z1) / 2), (0.075, 0.055, z1 - z0), "white", None, 0.010),
             bx((p[0], y + 0.004, (z0 + z1) / 2), (0.045, 0.012, z1 - z0 - 0.10), "steel")]
    if not deep:
        return parts
    for z in (z0 + 0.45, z1 - 0.45):
        for s in (-1, 1):
            parts.append(tb([V(p[0] + s * 0.03, y + 0.05, z - 0.14), V(p[0] + s * 0.05, roof - 0.01, z)], 0.013, 7, "white"))
            parts.append(tb([V(p[0] + s * 0.03, y + 0.05, z + 0.14), V(p[0] + s * 0.05, roof - 0.01, z)], 0.013, 7, "white"))
        parts.append(tb([V(p[0], y + 0.06, z - 0.02), V(p[0], roof - 0.01, z)], 0.022, 7, "chrome"))
        parts.append(bx((p[0], y + 0.075, z), (0.10, 0.04, 0.12), "steel", None, 0.006))
    parts.append(tb([V(p[0] + 0.02, y + 0.07, z0 + 0.1), V(p[0] + 0.05, y + 0.13, z0 + 0.02), V(p[0] + 0.03, roof - 0.02, z0 - 0.05)], 0.010, 5, "rubber", (False, False)))
    return parts


# --------------------------------------------------------------------------
# Landing gear
# --------------------------------------------------------------------------
def ring(c, r, wire, normal, mat, seg=10):
    """A ring of wire about `normal`."""
    f = frame_z(c, normal, (1, 0, 0) if abs(normal[0]) < 0.9 else (0, 1, 0))
    return tb([(f @ V(r * math.cos(a), r * math.sin(a), 0, 1))[:3] for a in np.linspace(0, 2 * math.pi, seg + 1)], wire, 4, mat, (False, False))


def leg_detail(j, name, spec, nose):
    """Brake and steering lines, clamps, a tie-down ring and a data plate."""
    m = j.m
    m.close = True
    piv, end = j.at(spec["pivot"]), j.at(spec["end"])
    up = unit(piv - end)
    fwd = unit(np.cross(V(1, 0, 0), up))
    fwd = fwd if fwd[2] > 0 else -fwd
    out = V(1, 0, 0)
    total = np.linalg.norm(piv - end)
    r, barrel = 0.052 if nose else 0.070, total * 0.60
    on = lambda s, o=0.0, a=0.0: piv - up * s + fwd * o + out * a  # noqa: E731
    parts = []
    for a, wire, mat in ((-0.45, 0.006, "steel"), (0.35, 0.006, "hydraulic"), (0.75, 0.008, "rubber")):
        parts.append(tb([on(0.02, -r * 1.15, r * a), on(barrel * 0.45, -r * 1.22, r * a), on(barrel - 0.05, -r * 1.25, r * a)], wire, 5, mat, (False, False)))
    for s in np.linspace(0.12, barrel - 0.10, 4):
        parts.append(lathe([(r * 1.03, -0.008), (r * 1.13, -0.008), (r * 1.13, 0.008), (r * 1.03, 0.008)], 12, "steel", frame_z(on(s), up)))
        parts.append(bx(on(s, -r * 1.2, 0), (r * 2.0, 0.018, 0.022), "steel", None, 0.003))
    parts.append(bx((0, 0, 0), (0.05, 0.08, 0.004), "steel", frame_y(on(barrel * 0.30, r * 1.02), up)))
    parts.append(ring(on(barrel - 0.03, r * 1.55), 0.032, 0.007, out, "steel"))
    parts.append(tb([on(barrel - 0.03, r), on(barrel - 0.03, r * 1.2)], 0.013, 6, "white"))
    # Uplock roller.
    parts.append(tb([on(barrel * 0.80, 0, r), on(barrel * 0.80, 0, r + 0.045)], 0.012, 7, "steel"))
    parts.append(tb([on(barrel * 0.80, 0, r + 0.02), on(barrel * 0.80, 0, r + 0.045)], 0.020, 9, "chrome"))
    small(j, name, *parts)
    # A loose line down to the brake or the steering motor, over the piston.
    low = []
    for a, mat in ((0.5, "rubber"), (-0.5, "hydraulic")):
        low.append(tb([on(barrel + 0.02, -r * 1.0, r * a), on(barrel + (total - barrel) * 0.35, -r * 1.9, r * a * 1.5), on(barrel + (total - barrel) * 0.75, -r * 1.7, r * a * 1.3), on(total - 0.05, -r * 0.9, r * a)], 0.008, 6, mat, (False, False)))
    small(j, f"{name}_oleo", *low)
    m.close = False


# --------------------------------------------------------------------------
# F-22A
# --------------------------------------------------------------------------
def tiles(j, face, node, x0, x1, z0, z1, nx, nz, mat, lift, gap=0.012):
    """Rows of heat tiles on a nozzle flap; those over its edge are left out."""
    p, rims = [], []
    xs, zs = np.linspace(x0, x1, nx + 1), np.linspace(z0, z1, nz + 1)
    for a, b in zip(xs[:-1], xs[1:]):
        for c, d in zip(zs[:-1], zs[1:]):
            try:
                t = laid(face, oblong(a + gap / 2, b - gap / 2, c + gap / 2, d - gap / 2), lift)
            except LookupError:
                continue
            # A tile that spans a fold or an edge would stand off the flap.
            if np.ptp(t[..., 1]) > 0.5 * abs(d - c):
                continue
            for i, k in zip(*np.nonzero(fx.boundary(t))):
                q, r, e = t[i, k], t[i, (k + 1) % 3], face.out * lift
                rims += [(r, q, q - e), (r, q - e, r - e)]
            p.append(t)
    plain(j, j.m.skin(node, np.array(rims), "seam", None, SIX, lod=NONE))
    return j.m.skin(node, np.concatenate(p), mat, None, [face.out], density=0.8, lod=NONE, deg=20)


def nozzle_flap(j, node, p, outer_up):
    """Ribs and tiles on both faces of one of the F-22's flaps, and the row of
    knuckles it hangs on. `p` is the flap in the CG frame."""
    m = j.m
    m.close = True
    tree = ak.bvh_of(p)
    q = p.reshape(-1, 3)
    x0, x1, z0, z1 = q[:, 0].min(), q[:, 0].max(), q[:, 2].min(), q[:, 2].max()
    mid = q[:, 1].mean()
    out = UP if outer_up else DOWN
    tiles(j, Face(tree, out), node, x0 + 0.02, x1 - 0.02, z1 - 0.06, z0 + 0.06, 4, 5, "flapmetal", 0.005)

    class Inside(Face):
        def __call__(self, a, b):
            h, n, _, _ = self.tree.ray_cast(Vector(V(a, j.at((0, 1.85, 0))[1], b)), Vector(-self.out))
            if h is None:
                raise LookupError
            n = np.array(n)
            return np.array(h), n if n @ self.out > 0 else -n

    tiles(j, Inside(tree, -out), node, x0 + 0.03, x1 - 0.03, z1 - 0.08, z0 + 0.06, 5, 6, "flaptile", 0.004)
    parts = []
    for a, b in zip(np.linspace(x0, x1, 10)[:-1], np.linspace(x0, x1, 10)[1:]):
        parts.append(tb([V(a + 0.008, mid + out[1] * 0.02, z1 - 0.015), V(b - 0.008, mid + out[1] * 0.02, z1 - 0.015)], 0.020, 7, "steel"))
    small(j, node, *parts)
    m.close = False


def fittings_f22a(j):
    m = j.m
    m.close = True
    t, b = top(j), belly(j)
    Z = lambda z: z - j.cg[2]  # noqa: E731
    Y = lambda y: y - j.cg[1]  # noqa: E731
    port = side(j, 1)
    # Missile warning windows: cheeks, shoulders behind the canopy, belly.
    window(j, port, Z(6.62), Y(1.72), 0.20, 0.15)
    window(j, t, 0.60, Z(2.92), 0.17, 0.20)
    window(j, b, 0.28, Z(3.34), 0.13, 0.17)
    # Air data probes.
    probe(j, port, Z(7.72), Y(1.96))
    probe(j, port, Z(7.30), Y(1.62), 0.09)
    # Bleed and bypass vents over the intakes.
    vent(j, t, 0.92, 1.42, Z(3.02), Z(2.62), 7)
    vent(j, t, 0.92, 1.42, Z(1.42), Z(0.92), 9)
    # Auxiliary power unit: exhaust on the port shoulder, intake beside it.
    vent(j, t, 0.60, 0.80, Z(-3.30), Z(-3.62), 5, mirror=False)
    # Gun door in the starboard wing root.
    hatch(j, t, -1.52, -1.30, Z(0.55), Z(1.45), 1, 3, 0.07)
    # Refuelling doors on the spine, with their hinge line between.
    hatch(j, t, 0.006, 0.20, Z(0.62), Z(-0.30), 1, 3, 0.06)
    hatch(j, t, -0.20, -0.006, Z(0.62), Z(-0.30), 1, 3, 0.06)
    for sx in (1, -1):
        # Access panels, toothed where they face forward.
        hatch(j, t, sx * 0.34, sx * 0.72, Z(-1.10), Z(-1.75), 2, 2, 0.05, 0.075)
        hatch(j, t, sx * 0.30, sx * 0.78, Z(-2.30), Z(-2.95), 2, 2, 0.05, 0.075)
        hatch(j, t, sx * 0.25, sx * 1.05, Z(-4.45), Z(-5.60), 4, 2, 0.05)
        hatch(j, t, sx * 0.28, sx * 0.55, Z(1.95), Z(1.45), 2, 2, 0.04, 0.075)
        hatch(j, b, sx * 0.18, sx * 0.78, Z(-1.95), Z(-3.05), 3, 2, 0.05, 0.09)
        hatch(j, b, sx * 0.18, sx * 0.72, Z(-3.40), Z(-4.05), 3, 2, 0.05, 0.09)
        hatch(j, b, sx * 0.10, sx * 0.34, Z(6.45), Z(5.75), 2, 2, 0.04, 0.07)
        s = side(j, sx)
        hatch(j, s, Z(6.30), Z(5.70), Y(1.68), Y(1.90), 2, 2, 0.0, 0.07)
        hatch(j, s, Z(5.35), Z(4.95), Y(1.92), Y(2.12), 2, 1, 0.0, 0.07)
        # Wing tanks and flap drives.
        hatch(j, t, sx * 2.35, sx * 2.75, Z(-1.90), Z(-2.35), 2, 1, 0.0, 0.08, "wing")
        hatch(j, t, sx * 3.55, sx * 3.90, Z(-2.75), Z(-3.10), 2, 1, 0.0, 0.08, "wing")
        hatch(j, b, sx * 2.55, sx * 2.95, Z(-2.25), Z(-2.70), 2, 1, 0.0, 0.08, "wing")
        hatch(j, b, sx * 3.75, sx * 4.10, Z(-2.85), Z(-3.20), 2, 1, 0.0, 0.08, "wing")
    # Cooling outlets behind the nose wheel.
    vent(j, b, 0.10, 0.32, Z(3.05), Z(2.78), 5)
    strip(j, port, (Z(6.30), Y(2.02)), (Z(5.70), Y(2.02)), 0.055)
    m.close = False


# --------------------------------------------------------------------------
# F-35A
# --------------------------------------------------------------------------
def round_tiles(j, c, lip):
    """Two rows of overlapping petals on the F135's nozzle and tiles in it."""
    m = j.m
    m.close = True
    pitch = 2 * math.pi / 15

    def shell(rows, half, lift, sign, tip=0.0, mat="petal"):
        """One curved tile per petal; `rows` is (radius, z, width share)."""
        out, wall = [], []
        for i in range(15):
            a = (i + 0.5) * pitch
            grid = []
            for r, z, k in rows:
                grid.append([V(c[0] + (r + sign * lift) * math.cos(a + s * half * k), c[1] + (r + sign * lift) * math.sin(a + s * half * k), z - (tip * (1 - abs(s)) if z == rows[-1][1] else 0)) for s in (-1, 0, 1)])
            t = np.array([[grid[u][v], grid[u][v + 1], grid[u + 1][v + 1]] for u in range(len(grid) - 1) for v in (0, 1)]
                         + [[grid[u][v], grid[u + 1][v + 1], grid[u + 1][v]] for u in range(len(grid) - 1) for v in (0, 1)])
            mid = V(math.cos(a), math.sin(a), 0) * sign
            n = np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0])
            bad = n @ mid < 0
            t[bad] = t[bad][:, ::-1]
            for p, k in zip(*np.nonzero(fx.boundary(t))):
                q, w = t[p, k], t[p, (k + 1) % 3]
                e = mid * (lift + 0.004)
                wall += [(w, q, q - e), (w, q - e, w - e)]
            out.append(t)
        plain(j, m.skin("fuselage", np.array(wall), "seam", None, SIX, lod=NONE))
        m.skin("fuselage", np.concatenate(out), mat, None, SIX, density=0.8, lod=NONE, deg=25)

    h = pitch / 2
    shell([(0.505, lip + 0.50, 0.74), (0.484, lip + 0.26, 0.74), (0.466, lip + 0.055, 0.60)], h, 0.009, 1, 0.045)
    shell([(0.516, lip + 1.02, 0.90), (0.517, lip + 0.80, 0.90), (0.506, lip + 0.54, 0.80)], h, 0.013, 1, 0.050)
    for r0, z0, r1, z1 in ((0.450, 0.07, 0.462, 0.26), (0.463, 0.275, 0.476, 0.48), (0.479, 0.50, 0.475, 0.78), (0.474, 0.80, 0.470, 1.08)):
        shell([(r1, lip + z1, 0.90), (r0, lip + z0, 0.90)], h, 0.004, -1)
    m.close = False


def sight_frame(j, p):
    """Bars along the folds of the faceted sight window under the nose."""
    m = j.m
    m.close = True
    v, f = ak.weld(p)
    n = ak.face_normals(p)
    seen = {}
    for i, t in enumerate(f.tolist()):
        for k in range(3):
            e = tuple(sorted((t[k], t[(k + 1) % 3])))
            seen.setdefault(e, []).append(i)
    bars = [e for e, own in seen.items() if len(own) == 2 and n[own[0]] @ n[own[1]] < 0.94 and np.linalg.norm(v[e[0]] - v[e[1]]) > 0.02]
    if bars:
        small(j, "fuselage", *[tb([v[a], v[b]], 0.0055, 4, "frame", (False, False)) for a, b in bars])
    fx.log(f"sight window: {len(p)} triangles, {len(bars)} bars")
    m.close = False


def fittings_f35a(j):
    m = j.m
    m.close = True
    t, b = top(j), belly(j)
    Z = lambda z: z - j.cg[2]  # noqa: E731
    Y = lambda y: y - j.cg[1]  # noqa: E731
    port = side(j, 1)
    # The six cameras: ahead of the canopy, both cheeks, behind the canopy
    # and two in the belly.
    window(j, t, 0.0, Z(6.30), 0.16, 0.20, mirror=False)
    window(j, port, Z(6.38), Y(1.76), 0.20, 0.13)
    window(j, t, 0.0, Z(2.30), 0.18, 0.22, mirror=False)
    window(j, b, 0.0, Z(3.30), 0.17, 0.20, mirror=False)
    window(j, b, 0.0, Z(2.70), 0.17, 0.20, mirror=False)
    probe(j, port, Z(6.62), Y(1.95), 0.10)
    probe(j, port, Z(6.12), Y(1.55), 0.08)
    # Refuelling door behind the canopy.
    hatch(j, t, -0.17, 0.17, Z(1.75), Z(0.95), 2, 3, 0.07)
    # Power unit's exhaust and the coolers' outlets.
    vent(j, t, 0.50, 0.84, Z(-0.75), Z(-1.15), 7, mirror=False)
    vent(j, t, -0.84, -0.50, Z(-0.75), Z(-1.05), 5, mirror=False)
    vent(j, t, 1.02, 1.28, Z(-0.95), Z(-1.35), 6)
    vent(j, b, 0.16, 0.42, Z(2.42), Z(2.12), 5)
    for sx in (1, -1):
        hatch(j, t, sx * 0.22, sx * 0.62, Z(0.55), Z(-0.25), 2, 2, 0.05, 0.08)
        hatch(j, t, sx * 0.10, sx * 0.62, Z(-1.60), Z(-2.40), 3, 2, 0.05, 0.08)
        hatch(j, t, sx * 0.10, sx * 0.66, Z(-2.75), Z(-3.60), 3, 2, 0.05, 0.08)
        hatch(j, b, sx * 0.14, sx * 0.80, Z(-2.90), Z(-3.60), 3, 2, 0.06, 0.09)
        hatch(j, b, sx * 0.34, sx * 0.78, Z(-3.90), Z(-4.55), 2, 2, 0.05, 0.09)
        s = side(j, sx)
        hatch(j, s, Z(5.95), Z(5.45), Y(1.66), Y(1.86), 2, 1, 0.0, 0.07)
        hatch(j, s, Z(4.52), Z(4.14), Y(1.74), Y(1.92), 2, 1, 0.0, 0.07)
        hatch(j, t, sx * 2.45, sx * 2.80, Z(-1.75), Z(-2.15), 2, 1, 0.0, 0.08, "wing")
        hatch(j, t, sx * 3.30, sx * 3.65, Z(-2.25), Z(-2.60), 2, 1, 0.0, 0.08, "wing")
        hatch(j, b, sx * 2.75, sx * 3.10, Z(-1.80), Z(-2.20), 2, 1, 0.0, 0.08, "wing")
    # Fairing over the arresting hook.
    hatch(j, b, 0.004, 0.13, Z(-3.75), Z(-5.05), 1, 4, 0.07)
    hatch(j, b, -0.13, -0.004, Z(-3.75), Z(-5.05), 1, 4, 0.07)
    # Drives of the flaperons: one half on the wing, the other on the flap.
    for x, hinge in ((2.62, -3.66), (3.78, -3.50)):
        twin(j, fairing(j, b, x, Z(hinge + 0.95), Z(hinge + 0.01), 0.17, 0.085, cut1=True))
        got = fairing(j, b, x, Z(hinge - 0.02), Z(hinge - 0.42), 0.17, 0.085, "flaperon_L", cut0=True)
        twin(j, got, "flaperon_R")
    strip(j, port, (Z(5.78), Y(1.94)), (Z(5.32), Y(1.94)), 0.045)
    m.close = False


def canopy_latches(j, p):
    """Hooks and a seal along the lower edge of the canopy glass. `p` is the
    glass in the CG frame."""
    m = j.m
    m.close = True
    q = p.reshape(-1, 3)
    z0, z1 = q[:, 2].min(), q[:, 2].max()
    parts, rim = [], []
    for z in np.linspace(z0 + 0.25, z1 - 0.55, 15):
        near = q[(np.abs(q[:, 2] - z) < 0.12) & (q[:, 0] > 0)]
        low = near[near[:, 1] < near[:, 1].min() + 0.03]
        rim.append(V(low[:, 0].max(), low[:, 1].mean(), z))
    parts.append(tb([r + V(0.004, 0.004, 0) for r in rim], 0.009, 5, "rubber", (False, False)))
    for r in rim[1:-1:3]:
        parts.append(bx(r + V(-0.035, 0.0, 0), (0.030, 0.050, 0.060), "steel", None, 0.006))
        parts.append(tb([r + V(-0.035, -0.02, -0.02), r + V(-0.035, -0.05, 0.0), r + V(-0.035, -0.04, 0.03)], 0.008, 5, "steel"))
    m.copy(small(j, "canopy", *parts), "canopy", MIRROR)
    m.close = False
