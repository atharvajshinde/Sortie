"""External stores: AIM-9M, AIM-120C, R-73, Derby, Mk 82, a twin bomb rack, fuel
tanks and the F/A-18C's refuelling probe.

    python tools/blender/stores.py --out-dir data/stores

Needs only numpy and Pillow. Original geometry and paint from published
dimensions. Writes `stores_high.glb` and
`stores_potato.glb`, each with the nodes `<store>_lod0..2`, one material and one
atlas. Axes are the aircraft's: +Z nose, +Y up, +X port, metres. The origin of a
store is the middle of its length on its axis; the rack's is hardpoint 5.
"""

from __future__ import annotations

import argparse
import io
import json
import math
import struct
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

FONT = Path(__file__).resolve().parents[2] / "data/fonts/src/B612-Bold.ttf"
ATLAS = (2048, 1536)
PX_PER_M = 540.0
PAD = 4

# Published dimensions, metres: length and body radius.
AIM120 = (3.655, 0.089)
AIM9 = (2.870, 0.0635)
MK82 = (2.220, 0.1365)
R73 = (2.920, 0.085)
DERBY = (3.620, 0.080)

# Atlas rectangles in pixels: x, y, width, height.
RECTS = {
    "aim120": (4, 4, 1974, 302),
    "mk82": (4, 314, 1199, 463),
    "aim9": (4, 785, 1550, 215),
    "wing120": (1212, 314, 200, 110),
    "tail120": (1420, 314, 210, 110),
    "canard9": (1638, 314, 170, 124),
    "tail9": (1212, 446, 330, 142),
    "fin82": (1550, 446, 230, 90),
    "rack": (1212, 600, 820, 170),
    "tank": (1566, 862, 470, 154),
    "r73": (4, 1030, 1577, 288),
    "derby": (4, 1326, 1955, 200),
    "fin73": (1590, 1030, 200, 130),
    "tail73": (1590, 1168, 200, 140),
    "finderby": (1800, 1030, 200, 130),
    "tailderby": (1800, 1168, 230, 140),
    "steel": (1570, 790, 60, 60),
    "black": (1640, 790, 60, 60),
}


# --------------------------------------------------------------------------
# Geometry
# --------------------------------------------------------------------------
class Mesh:
    """Triangle soup with shared vertices inside each patch."""

    def __init__(self):
        self.p, self.n, self.t, self.i = [], [], [], []

    def patch(self, p, n, uv, tris):
        base = sum(len(q) for q in self.p)
        self.p.append(np.asarray(p, float))
        self.n.append(np.asarray(n, float))
        self.t.append(np.asarray(uv, float))
        self.i.append(np.asarray(tris, int).reshape(-1, 3) + base)

    def flat(self, corners, uv, outward):
        """One flat convex polygon facing `outward`."""
        c = np.asarray(corners, float)
        n = np.cross(c[1] - c[0], c[2] - c[0])
        tris = [(0, k, k + 1) for k in range(1, len(c) - 1)]
        if n @ outward < 0:
            n, tris = -n, [(a, d, b) for a, b, d in tris]
        n = n / max(np.linalg.norm(n), 1e-12)
        self.patch(c, np.tile(n, (len(c), 1)), uv, tris)

    def arrays(self):
        return np.vstack(self.p), np.vstack(self.n), np.vstack(self.t), np.vstack(self.i)


def rect_uv(name, a, b):
    """Atlas UV of the point (a, b), both 0..1, in a rectangle."""
    x, y, w, h = RECTS[name]
    return ((x + PAD / 2 + a * (w - PAD)) / ATLAS[0], (y + PAD / 2 + b * (h - PAD)) / ATLAS[1])


def lathe(m, length, profile, segs, rect):
    """Body of revolution. `profile` is (distance from the nose, radius).

    Atlas x runs from nose to tail; atlas y runs from the top round to port.
    """
    s = np.array([q[0] for q in profile], float)
    r = np.array([max(q[1], 0.0) for q in profile], float)
    d = np.stack([np.diff(r), np.diff(s)], 1)
    d /= np.linalg.norm(d, axis=1)[:, None]  # (radial, aft) tangent of each strip
    theta = np.linspace(0, 2 * math.pi, segs + 1)
    ring = np.stack([np.sin(theta), np.cos(theta)], 1)
    for k in range(len(d)):
        def normal(j):
            """Smooth across gentle bends, hard at steps."""
            other = d[j] if 0 <= j < len(d) else d[k]
            t = d[k] + other if other @ d[k] > 0.85 else d[k]
            return t / np.linalg.norm(t)
        p, n, uv = [], [], []
        for q, t in ((k, normal(k - 1)), (k + 1, normal(k + 1))):
            for (x, y), th in zip(ring, theta):
                p.append((x * r[q], y * r[q], length / 2 - s[q]))
                n.append((x * t[1], y * t[1], t[0]))
                uv.append(rect_uv(rect, s[q] / length, th / (2 * math.pi)))
        tris = []
        for a in range(segs):
            b, c, e = a + 1, a + segs + 1, a + segs + 2
            if r[k] > 1e-6:
                tris.append((a, c, b))
            if r[k + 1] > 1e-6:
                tris.append((b, c, e))
        # Wind to agree with the normals.
        P, N = np.array(p), np.array(n)
        i, j, l = tris[0]
        if np.cross(P[j] - P[i], P[l] - P[i]) @ (N[i] + N[j] + N[l]) < 0:
            tris = [(a, c, b) for a, b, c in tris]
        m.patch(p, n, uv, tris)


def fin(m, length, root, tip, r0, r1, thick, angle, rect, plate):
    """Fin with bevelled edges. `root` and `tip` are (leading, trailing) edge
    distances from the nose, `r0` and `r1` their radii, `angle` from the top."""
    out = np.array([math.sin(angle), math.cos(angle), 0.0])
    side = np.array([math.cos(angle), -math.sin(angle), 0.0])
    lo, hi = min(root[0], tip[0]), max(root[1], tip[1])

    def at(rad, dist, off):
        return out * rad + side * off + np.array([0, 0, length / 2 - dist])

    def uv(rad, dist):
        return rect_uv(rect, (dist - lo) / (hi - lo), 1 - (rad - r0) / (r1 - r0))

    cuts = (0.0, 1.0) if plate else (0.0, 0.16, 0.80, 1.0)
    half = (0.0, 0.0) if plate else (0.0, 0.5, 0.5, 0.0)
    for sgn in (1, -1):
        for k in range(len(cuts) - 1):
            quad, tex = [], []
            for (rad, e, taper), order in (((r0, root, 1.0), (k, k + 1)), ((r1, tip, 0.55), (k + 1, k))):
                for c in order:
                    dist = e[0] + (e[1] - e[0]) * cuts[c]
                    quad.append(at(rad, dist, sgn * half[c] * thick * taper))
                    tex.append(uv(rad, dist))
            m.flat(quad, tex, side * sgn)
    if not plate:
        chord = tip[1] - tip[0]
        o = 0.5 * thick * 0.55
        q = [(0, 0), (0.16, o), (0.80, o), (1, 0), (0.80, -o), (0.16, -o)]
        m.flat([at(r1, tip[0] + chord * c, w) for c, w in q], [uv(r1, tip[0] + chord * c) for c, _ in q], out)


def prism(m, sections, rect, caps=True):
    """Loft through closed convex sections of equal point count, flat shaded."""
    s = [np.asarray(q, float) for q in sections]
    count = len(s[0])
    span = [np.array(q).reshape(-1, 3) for q in (np.min(np.vstack(s), 0), np.max(np.vstack(s), 0))]
    size = np.maximum(span[1] - span[0], 1e-6)[0]

    def uv(q):
        f = (q - span[0][0]) / size
        return rect_uv(rect, 1 - f[2], 1 - f[1])

    for a, b in zip(s, s[1:]):
        mid = (a.mean(0) + b.mean(0)) / 2
        for k in range(count):
            quad = [a[k], a[(k + 1) % count], b[(k + 1) % count], b[k]]
            m.flat(quad, [uv(q) for q in quad], np.mean(quad, 0) - mid)
    if caps:
        for end, other in ((s[0], s[-1]), (s[-1], s[0])):
            m.flat(end, [uv(q) for q in end], end.mean(0) - other.mean(0))


def box(m, centre, size, rect, turn=0.0):
    """Box, optionally turned about the fore-aft axis."""
    c, (w, h, d) = np.asarray(centre, float), size
    cs, sn = math.cos(turn), math.sin(turn)
    ring = [np.array([x * cs - y * sn, x * sn + y * cs, 0]) for x, y in ((-w / 2, -h / 2), (w / 2, -h / 2), (w / 2, h / 2), (-w / 2, h / 2))]
    prism(m, [[c + q + (0, 0, z) for q in ring] for z in (-d / 2, d / 2)], rect)


def ogive(length, radius, start, steps, blunt=0.0):
    """Tangent ogive from a tip of radius `blunt`."""
    x = np.linspace(0, 1, steps + 1) ** 1.35
    rho = (radius * radius + length * length) / (2 * radius)
    body = np.sqrt(rho * rho - (length * (1 - x)) ** 2) + radius - rho
    return [(start + length * a, max(b, blunt * (a == 0))) for a, b in zip(x, body)]


# Segments round the body and steps along the nose for each LOD.
DETAIL = {"high": ((30, 11), (14, 5), (7, 2)), "potato": ((14, 5), (8, 3), (5, 1))}


def aim120(tier, lod):
    m, (ln, r) = Mesh(), AIM120
    segs, steps = DETAIL[tier][lod]
    prof = ogive(0.56, r, 0.0, steps)
    prof += [(ln - 0.05, r), (ln - 0.02, r * 0.93), (ln, r * 0.90)]
    if lod == 0:
        prof += [(ln, r * 0.72), (ln - 0.09, r * 0.45), (ln - 0.09, 0.0)]
    else:
        prof += [(ln, 0.0)]
    lathe(m, ln, prof, segs, "aim120")
    for k in range(4):
        a = math.pi / 4 + k * math.pi / 2
        fin(m, ln, (1.90, 2.225), (2.125, 2.205), r * 0.96, 0.2225, 0.012, a, "wing120", lod == 2)
        fin(m, ln, (3.245, 3.575), (3.415, 3.565), r * 0.96, 0.2235, 0.013, a, "tail120", lod == 2)
    if lod == 0:
        for s in (1.25, 1.95, 2.72):
            box(m, (0, r + 0.008, ln / 2 - s), (0.034, 0.030, 0.070), "steel")
        # Control-section fairings between the tail fins.
        for k in range(4):
            a = k * math.pi / 2
            c = (math.sin(a) * r, math.cos(a) * r, ln / 2 - 3.40)
            box(m, c, (0.030, 0.012, 0.22), "steel", -a)
    return m


def aim9(tier, lod):
    m, (ln, r) = Mesh(), AIM9
    segs, steps = DETAIL[tier][lod]
    dome = [(0.0, 0.0), (0.006, 0.018), (0.020, 0.031), (0.042, 0.0385)] if lod == 0 else [(0.0, 0.0), (0.030, 0.036)]
    prof = dome + [(0.055, 0.0425), (0.20, 0.054), (0.36, r)]
    prof += [(ln - 0.03, r), (ln, 0.055)]
    prof += [(ln, 0.036), (ln - 0.05, 0.022), (ln - 0.05, 0.0)] if lod == 0 else [(ln, 0.0)]
    lathe(m, ln, prof, segs, "aim9")
    for k in range(4):
        a = math.pi / 4 + k * math.pi / 2
        fin(m, ln, (0.36, 0.66), (0.585, 0.665), r * 0.94, 0.265, 0.010, a, "canard9", lod == 2)
        fin(m, ln, (2.25, 2.85), (2.55, 2.85), r * 0.94, 0.315, 0.012, a, "tail9", lod == 2)
        if lod == 0:
            # Rolleron at the tip of each tail fin.
            c = (math.sin(a) * 0.288, math.cos(a) * 0.288, ln / 2 - 2.83)
            box(m, c, (0.022, 0.050, 0.060), "steel", -a)
    if lod == 0:
        for s in (0.95, 1.65, 2.18):
            box(m, (0, r + 0.013, ln / 2 - s), (0.034, 0.036, 0.060), "steel")
    return m


def r73(tier, lod):
    """R-73: length and diameter published; the places of its fins are estimates."""
    m, (ln, r) = Mesh(), R73
    segs, steps = DETAIL[tier][lod]
    dome = [(0.0, 0.0), (0.008, 0.024), (0.026, 0.042), (0.055, 0.052)] if lod == 0 else [(0.0, 0.0), (0.040, 0.050)]
    prof = dome + [(0.075, 0.056), (0.30, 0.070), (0.62, 0.080), (0.86, r), (ln - 0.03, r), (ln, r * 0.92)]
    prof += [(ln, r * 0.66), (ln - 0.07, r * 0.42), (ln - 0.07, 0.0)] if lod == 0 else [(ln, 0.0)]
    lathe(m, ln, prof, segs, "r73")
    for k in range(4):
        a = math.pi / 4 + k * math.pi / 2
        fin(m, ln, (0.30, 0.42), (0.36, 0.42), 0.066, 0.125, 0.008, a, "fin73", lod == 2)
        fin(m, ln, (0.62, 0.84), (0.74, 0.84), 0.076, 0.190, 0.012, a, "fin73", lod == 2)
        fin(m, ln, (2.36, 2.86), (2.62, 2.86), r * 0.95, 0.255, 0.013, a, "tail73", lod == 2)
        if lod == 0:
            # Vanes in the jet of the motor.
            c = (math.sin(a) * r * 0.5, math.cos(a) * r * 0.5, -ln / 2 - 0.012)
            box(m, c, (0.006, 0.040, 0.030), "steel", -a)
    if lod == 0:
        for s in (1.10, 1.75, 2.25):
            box(m, (0, r + 0.010, ln / 2 - s), (0.034, 0.032, 0.062), "steel")
    return m


def derby(tier, lod):
    """Derby: length and diameter published; its fins are estimates."""
    m, (ln, r) = Mesh(), DERBY
    segs, steps = DETAIL[tier][lod]
    prof = ogive(0.48, r, 0.0, steps) + [(ln - 0.03, r), (ln, r * 0.92)]
    prof += [(ln, r * 0.70), (ln - 0.08, r * 0.44), (ln - 0.08, 0.0)] if lod == 0 else [(ln, 0.0)]
    lathe(m, ln, prof, segs, "derby")
    for k in range(4):
        a = math.pi / 4 + k * math.pi / 2
        fin(m, ln, (1.02, 1.26), (1.17, 1.26), r * 0.95, 0.215, 0.012, a, "finderby", lod == 2)
        fin(m, ln, (2.92, 3.50), (3.28, 3.50), r * 0.95, 0.320, 0.014, a, "tailderby", lod == 2)
    if lod == 0:
        for s in (1.45, 2.10, 2.75):
            box(m, (0, r + 0.008, ln / 2 - s), (0.034, 0.030, 0.070), "steel")
    return m


def mk82(tier, lod):
    m, (ln, r) = Mesh(), MK82
    segs, steps = DETAIL[tier][lod]
    # Nose fuze, ogive, short barrel, boat tail into the fin cone.
    fuze = [(0.0, 0.0), (0.004, 0.022), (0.055, 0.030), (0.085, 0.036)] if lod == 0 else [(0.0, 0.0)]
    x = np.linspace(0.09, 0.66, steps + 1)
    nose = [(a, 0.040 + (r - 0.040) * math.sin((a - 0.09) / 0.57 * math.pi / 2) ** 0.82) for a in x]
    tail = [(1.02, r), (1.24, r * 0.94), (1.46, r * 0.78), (1.56, r * 0.69)]
    if lod == 2:
        tail = [(1.02, r), (1.56, r * 0.69)]
    prof = fuze + nose + tail + [(ln - 0.06, 0.048), (ln, 0.042), (ln, 0.0)]
    lathe(m, ln, prof, segs, "mk82")
    for k in range(4):
        a = math.pi / 4 + k * math.pi / 2
        fin(m, ln, (1.62, 2.18), (1.95, 2.18), 0.050, 0.190, 0.010, a, "fin82", lod == 2)
    if lod == 0:
        for s in (0.80, 1.156):  # 14 inch suspension lugs
            box(m, (0, r + 0.008, ln / 2 - s), (0.020, 0.034, 0.045), "steel")
    return m


# Rack coordinates are relative to hardpoint 5 at (0, -0.95, -0.2).
RACK_BOMB = (0.150, -0.307, -0.10)


def rack(tier, lod):
    """Centreline pylon with a twin carriage for two Mk 82."""
    m = Mesh()

    def blade(y, front, back, w):
        f = 0.30 * (front - back)
        q = [(0, front), (w / 2, front - f), (w / 2, back + f), (0, back), (-w / 2, back + f), (-w / 2, front - f)]
        return [(x, y, z) for x, z in q]

    if lod == 2:
        prism(m, [blade(0.055, 0.80, -0.95, 0.13), blade(-0.125, 0.62, -0.85, 0.13)], "rack")
        box(m, (0, -0.115, -0.10), (0.36, 0.05, 0.9), "rack")
        return m
    prism(m, [blade(0.055, 0.86, -1.00, 0.13), blade(-0.03, 0.76, -0.96, 0.13), blade(-0.13, 0.60, -0.86, 0.11)], "rack")
    for z in (0.16, -0.36):  # cross beams
        prism(m, [[(x, y, z + dz) for dz, y in ((0.07, -0.10), (0.0, -0.075), (-0.07, -0.10), (0.0, -0.135))] for x in (-0.17, 0.17)], "rack")
    for sx in (1, -1):
        x0 = sx * RACK_BOMB[0]

        def body(z, w, h):
            return [(x0 + a * w / 2, -0.110 + b * h / 2, z) for a, b in ((-1, -0.6), (-0.6, -1), (0.6, -1), (1, -0.6), (1, 0.6), (0.6, 1), (-0.6, 1), (-1, 0.6))]

        prism(m, [body(0.62, 0.02, 0.02), body(0.50, 0.085, 0.075), body(-0.72, 0.085, 0.075), body(-0.84, 0.02, 0.02)], "rack")
        if lod == 0:
            for z in (0.40, -0.62):  # sway braces reaching round the bomb
                for s in (1, -1):
                    box(m, (x0 + s * 0.060, -0.152, z), (0.020, 0.055, 0.045), "steel", s * 0.55)
            box(m, (x0, -0.150, -0.11), (0.032, 0.035, 0.10), "steel")  # ejector foot
    return m


# Fuel tanks: length, radius and the gap to the wing that the pylon bridges,
# metres. Sizes follow from the volume and are estimates.
TANKS = {
    "tank_300": (5.10, 0.300, 0.05),  # F-16C, under the body
    "tank_330": (4.70, 0.365, 0.33),  # F/A-18C, under a wing
    "tank_330_body": (4.70, 0.365, 0.06),
    "tank_610": (6.10, 0.420, 0.10),  # F-15C, on the pylon of its model
    "tank_600": (6.10, 0.420, 0.30),  # F-22A
    "tank_1200l": (5.00, 0.330, 0.02),  # Tejas, on the pylons of its model
    "tank_725l": (4.20, 0.280, 0.02),
}


def tank(size):
    ln, r, gap = size

    def make(tier, lod):
        m = Mesh()
        segs, steps = DETAIL[tier][lod]
        nose = ogive(0.30 * ln, r, 0.0, steps, 0.02)
        tail = [(ln - s, q) for s, q in reversed(ogive(0.36 * ln, r, 0.0, max(steps - 2, 1), 0.03))]
        lathe(m, ln, [(0.0, 0.0)] + nose + tail + [(ln, 0.0)], segs, "tank")

        def blade(y, front, back, w):
            f = 0.22 * (front - back)
            q = [(0, front), (w / 2, front - f), (w / 2, back + f), (0, back), (-w / 2, back + f), (-w / 2, front - f)]
            return [(x, y, z) for x, z in q]

        # From inside the tank to just inside the wing.
        prism(m, [blade(r + gap + 0.05, 0.75, -1.15, 0.12), blade(r - 0.05, 0.95, -1.05, 0.12)], "rack", caps=False)
        return m

    return make


def probe(tier, lod):
    """Refuelling probe swung out. The origin is its hinge in the right side of the nose."""
    m = Mesh()
    n = (10, 6, 4)[lod]

    def ring(c, r):
        t = [2 * math.pi * k / n for k in range(n)]
        return [(c[0] + r * math.cos(a), c[1] + r * math.sin(a), c[2]) for a in t]

    arm = [((0.10, -0.06, -0.10), 0.055), ((-0.36, 0.20, 0.28), 0.050), ((-0.46, 0.26, 0.55), 0.045), ((-0.46, 0.26, 1.10), 0.040)]
    prism(m, [ring(c, r) for c, r in reversed(arm)], "rack")
    tip = [((-0.46, 0.26, 1.10), 0.055), ((-0.46, 0.26, 1.18), 0.055), ((-0.46, 0.26, 1.30), 0.022)]
    prism(m, [ring(c, r) for c, r in reversed(tip)], "steel")
    return m


# --------------------------------------------------------------------------
# Paint
# --------------------------------------------------------------------------
class Paint:
    """Albedo, roughness, metal and height layers of the atlas."""

    def __init__(self):
        self.rgb = Image.new("RGB", ATLAS, (110, 114, 118))
        self.rough = Image.new("L", ATLAS, 140)
        self.metal = Image.new("L", ATLAS, 0)
        self.height = Image.new("L", ATLAS, 128)
        self.d = [ImageDraw.Draw(q) for q in (self.rgb, self.rough, self.metal, self.height)]

    def fill(self, box_, rgb, rough=0.55, metal=0.0):
        for d, v in zip(self.d, (rgb, int(rough * 255), int(metal * 255))):
            d.rectangle(box_, fill=v)

    def ring(self, name, length, s0, s1, rgb, rough=0.55, metal=0.0):
        """Band round a body between two distances from the nose."""
        x, y, w, h = RECTS[name]
        a, b = (x + s / length * w for s in (s0, s1))
        self.fill((a, y - PAD, b, y + h + PAD), rgb, rough, metal)

    def groove(self, name, length, s, shade=0.55):
        x, y, w, h = RECTS[name]
        a = x + s / length * w
        px = self.rgb.getpixel((min(int(a), ATLAS[0] - 1), y + h // 2))
        self.d[0].line((a, y, a, y + h), fill=tuple(int(c * shade) for c in px), width=2)
        self.d[3].line((a, y, a, y + h), fill=60, width=3)

    def screws(self, name, length, s, count):
        x, y, w, h = RECTS[name]
        a = x + s / length * w
        for k in range(count):
            b = y + (k + 0.5) / count * h
            self.d[0].ellipse((a - 2, b - 2, a + 2, b + 2), fill=(74, 77, 80))
            self.d[3].ellipse((a - 2, b - 2, a + 2, b + 2), fill=80)

    def text(self, name, length, s, words, size, rgb):
        """Stencil on both flanks, upright from either side."""
        x, y, w, h = RECTS[name]
        font = ImageFont.truetype(str(FONT), size)
        l, t, r, b = font.getbbox(words)
        mask = Image.new("L", (r - l + 4, b - t + 4), 0)
        ImageDraw.Draw(mask).text((2 - l, 2 - t), words, font=font, fill=230)
        for frac, turn in ((0.25, 0), (0.75, 180)):
            q = mask.rotate(turn)
            at = (int(x + s / length * w - q.width / 2), int(y + frac * h - q.height / 2))
            self.rgb.paste(Image.new("RGB", q.size, rgb), at, q)


def paint():
    p = Paint()
    grey, dark = (150, 155, 159), (62, 65, 69)
    # AIM-120C: pale radome, grey body, live-warhead and motor bands.
    ln = AIM120[0]
    p.ring("aim120", ln, 0, ln, grey, 0.50)
    p.ring("aim120", ln, 0, 0.56, (176, 174, 166), 0.40)
    p.ring("aim120", ln, 0, 0.035, (120, 118, 112), 0.35, 0.4)
    p.ring("aim120", ln, 1.555, 1.605, (186, 146, 34), 0.50)
    p.ring("aim120", ln, 1.985, 2.035, (98, 62, 38), 0.50)
    p.ring("aim120", ln, 3.24, 3.60, (142, 147, 151), 0.48)
    p.ring("aim120", ln, 3.60, ln, dark, 0.45, 0.7)
    for s in (0.56, 1.50, 1.86, 3.23, 3.60):
        p.groove("aim120", ln, s)
    for s in (0.60, 1.46, 1.90, 3.19):
        p.screws("aim120", ln, s, 12)
    p.text("aim120", ln, 1.02, "AIM-120C", 34, (52, 55, 58))
    p.text("aim120", ln, 2.72, "NO STEP   NO LIFT", 17, (70, 73, 76))
    # AIM-9M: metal guidance section behind the seeker dome.
    ln = AIM9[0]
    p.ring("aim9", ln, 0, ln, (158, 163, 166), 0.50)
    p.ring("aim9", ln, 0, 0.043, (20, 18, 22), 0.10)
    p.ring("aim9", ln, 0.043, 0.36, (122, 125, 127), 0.38, 0.6)
    p.ring("aim9", ln, 0.90, 0.94, (186, 146, 34), 0.50)
    p.ring("aim9", ln, 1.06, 1.10, (98, 62, 38), 0.50)
    p.ring("aim9", ln, ln - 0.03, ln, dark, 0.45, 0.7)
    for s in (0.36, 0.70, 0.99, 2.22):
        p.groove("aim9", ln, s)
    for s in (0.40, 0.73, 1.02):
        p.screws("aim9", ln, s, 8)
    p.text("aim9", ln, 1.42, "AIM-9M", 26, (52, 55, 58))
    # Mk 82: olive drab, yellow live band, steel fuze.
    ln = MK82[0]
    olive = (74, 78, 54)
    p.ring("mk82", ln, 0, ln, olive, 0.78)
    p.ring("mk82", ln, 0, 0.09, (128, 126, 118), 0.40, 0.8)
    p.ring("mk82", ln, 0.215, 0.265, (190, 150, 36), 0.60)
    p.ring("mk82", ln, 1.56, ln, (68, 72, 52), 0.66)
    for s in (0.09, 1.56):
        p.groove("mk82", ln, s)
    p.screws("mk82", ln, 1.60, 12)
    p.text("mk82", ln, 0.98, "BOMB 500 LB MK 82", 28, (186, 152, 48))
    # R-73: white, a dark seeker and a metal tail. Derby: pale grey.
    ln = R73[0]
    white = (196, 198, 196)
    p.ring("r73", ln, 0, ln, white, 0.45)
    p.ring("r73", ln, 0, 0.058, (20, 18, 22), 0.10)
    p.ring("r73", ln, 0.058, 0.30, (128, 130, 131), 0.38, 0.6)
    p.ring("r73", ln, 1.02, 1.06, (186, 146, 34), 0.50)
    p.ring("r73", ln, 1.30, 1.34, (98, 62, 38), 0.50)
    p.ring("r73", ln, ln - 0.06, ln, dark, 0.45, 0.7)
    for s in (0.30, 0.58, 0.90, 1.22, 2.32):
        p.groove("r73", ln, s)
    for s in (0.55, 0.94, 1.26):
        p.screws("r73", ln, s, 10)
    p.text("r73", ln, 1.62, "R-73", 34, (52, 55, 58))
    ln = DERBY[0]
    p.ring("derby", ln, 0, ln, (172, 176, 178), 0.48)
    p.ring("derby", ln, 0, 0.48, (190, 188, 180), 0.40)
    p.ring("derby", ln, 1.34, 1.39, (186, 146, 34), 0.50)
    p.ring("derby", ln, 1.84, 1.89, (98, 62, 38), 0.50)
    p.ring("derby", ln, ln - 0.06, ln, dark, 0.45, 0.7)
    for s in (0.48, 0.96, 1.32, 1.78, 2.86):
        p.groove("derby", ln, s)
    for s in (0.52, 1.36, 1.82):
        p.screws("derby", ln, s, 10)
    p.text("derby", ln, 2.30, "DERBY", 30, (52, 55, 58))
    for name, rgb in (("fin73", white), ("tail73", white), ("finderby", (172, 176, 178)), ("tailderby", (172, 176, 178)), ("wing120", grey), ("tail120", grey), ("canard9", (158, 163, 166)), ("tail9", (158, 163, 166)), ("fin82", (68, 72, 52))):
        x, y, w, h = RECTS[name]
        p.fill((x - PAD, y - PAD, x + w + PAD, y + h + PAD), rgb, 0.50)
        # Worn leading edges and a hinge line at the root.
        for d, v in ((p.d[0], tuple(int(c * 0.72) for c in rgb)), (p.d[3], 90)):
            d.line((x, y + h - 10, x + w, y + h - 10), fill=v, width=2)
    x, y, w, h = RECTS["rack"]
    p.fill((x - PAD, y - PAD, x + w + PAD, y + h + PAD), (118, 123, 127), 0.55)
    for k in range(1, 6):
        a = x + w * k / 6
        p.d[0].line((a, y, a, y + h), fill=(86, 90, 94), width=2)
        p.d[3].line((a, y, a, y + h), fill=70, width=3)
        for b in np.arange(y + 12, y + h, 24):
            p.d[0].ellipse((a + 9, b, a + 12, b + 3), fill=(84, 88, 92))
    p.ring("tank", 1.0, 0.0, 1.0, (150, 156, 160), 0.55)
    for s in (0.30, 0.47, 0.64):
        p.groove("tank", 1.0, s)
    for name, rgb, rough, metal in (("steel", (112, 113, 114), 0.42, 0.75), ("black", (24, 25, 27), 0.7, 0.0)):
        x, y, w, h = RECTS[name]
        p.fill((x - PAD, y - PAD, x + w + PAD, y + h + PAD), rgb, rough, metal)
    return p


def finish(p):
    """Grime and tone variation, then the three texture images."""
    rng = np.random.default_rng(120)
    w, h = ATLAS

    def noise(cells, stretch):
        small = rng.random((max(2, cells // 2), max(2, int(cells / stretch))))
        img = Image.fromarray((small * 255).astype(np.uint8)).resize((w, h), Image.Resampling.BICUBIC)
        return np.asarray(img, float) / 255 - 0.5

    streak, blotch, fine = noise(160, 7), noise(22, 1), noise(700, 1)
    rgb = np.asarray(p.rgb, float)
    tone = 1 + 0.10 * streak + 0.12 * blotch + 0.05 * fine
    # Dirt settles in the grooves.
    height = np.asarray(p.height.filter(ImageFilter.GaussianBlur(0.8)), float) / 255
    dirt = np.asarray(p.height.filter(ImageFilter.GaussianBlur(5)), float) / 255
    tone *= 1 - np.clip(0.50 - dirt, 0, 1) * 0.9
    rgb = np.clip(rgb * tone[..., None], 0, 255).astype(np.uint8)
    rough = np.clip(np.asarray(p.rough, float) + 40 * blotch + 26 * streak, 20, 250)
    ao = np.clip(255 - np.clip(0.50 - dirt, 0, 1) * 300, 90, 255)
    orm = np.stack([ao, rough, np.asarray(p.metal, float)], -1).astype(np.uint8)
    gy, gx = np.gradient(height * 3.0)
    n = np.stack([-gx, gy, np.ones_like(gx)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    normal = np.clip(n * 127 + 128, 0, 255).astype(np.uint8)
    return [Image.fromarray(q) for q in (rgb, orm, normal)]


# --------------------------------------------------------------------------
# glTF
# --------------------------------------------------------------------------
def write_glb(path, meshes, images):
    blob, views, accs, gl_meshes, nodes = bytearray(), [], [], [], []

    def view(data, target=None):
        while len(blob) % 4:
            blob.append(0)
        v = {"buffer": 0, "byteOffset": len(blob), "byteLength": len(data)}
        if target:
            v["target"] = target
        blob.extend(data)
        views.append(v)
        return len(views) - 1

    def accessor(arr, ctype, kind, target, **extra):
        accs.append({"bufferView": view(arr.tobytes(), target), "componentType": ctype, "count": len(arr), "type": kind, **extra})
        return len(accs) - 1

    for name, m in meshes:
        p, n, t, i = m.arrays()
        p = p.astype("<f4")
        attrs = {
            "POSITION": accessor(p, 5126, "VEC3", 34962, min=p.min(0).tolist(), max=p.max(0).tolist()),
            "NORMAL": accessor(n.astype("<f4"), 5126, "VEC3", 34962),
            "TEXCOORD_0": accessor(t.astype("<f4"), 5126, "VEC2", 34962),
        }
        idx = accessor(i.reshape(-1, 1).astype("<u4"), 5125, "SCALAR", 34963)
        gl_meshes.append({"name": name, "primitives": [{"attributes": attrs, "indices": idx, "material": 0}]})
        nodes.append({"name": name, "mesh": len(gl_meshes) - 1})
    gl_images = []
    for name, img in images:
        buf = io.BytesIO()
        img.save(buf, "PNG", optimize=True)
        gl_images.append({"name": name, "mimeType": "image/png", "bufferView": view(buf.getvalue())})
    pbr = {"baseColorTexture": {"index": 0}, "metallicFactor": 1.0, "roughnessFactor": 1.0}
    mat = {"name": "mat_stores", "pbrMetallicRoughness": pbr, "doubleSided": False}
    if len(images) > 1:
        pbr["metallicRoughnessTexture"] = {"index": 1}
        mat["normalTexture"] = {"index": 2}
    else:
        pbr["metallicFactor"], pbr["roughnessFactor"] = 0.1, 0.55
    nodes.append({"name": "stores", "children": list(range(len(nodes)))})
    doc = {
        "asset": {"version": "2.0", "generator": "sortie stores.py"},
        "scene": 0, "scenes": [{"nodes": [len(nodes) - 1]}], "nodes": nodes, "meshes": gl_meshes, "materials": [mat],
        "textures": [{"source": k} for k in range(len(images))], "images": gl_images,
        "accessors": accs, "bufferViews": views, "buffers": [{"byteLength": len(blob) + (-len(blob)) % 4}],
    }
    blob.extend(b"\0" * (-len(blob) % 4))
    js = json.dumps(doc, separators=(",", ":")).encode()
    js += b" " * (-len(js) % 4)
    out = struct.pack("<4sII", b"glTF", 2, 28 + len(js) + len(blob)) + struct.pack("<I4s", len(js), b"JSON") + js
    path.write_bytes(out + struct.pack("<I4s", len(blob), b"BIN\0") + bytes(blob))


BUILD = {"aim9m": aim9, "aim120c": aim120, "r73": r73, "derby": derby, "mk82": mk82, "rack_twin": rack, "probe": probe}
BUILD |= {name: tank(size) for name, size in TANKS.items()}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--out-dir", type=Path, default=Path("data/stores"))
    args = ap.parse_args()
    args.out_dir.mkdir(parents=True, exist_ok=True)
    rgb, orm, normal = finish(paint())
    half = (ATLAS[0] // 2, ATLAS[1] // 2)
    small = lambda q: q.resize(half, Image.Resampling.LANCZOS)  # noqa: E731
    textures = {"high": [("stores_albedo", rgb), ("stores_orm", small(orm)), ("stores_normal", normal)], "potato": [("stores_albedo", small(rgb))]}
    for tier, images in textures.items():
        meshes = [(f"{name}_lod{lod}", make(tier, lod)) for name, make in BUILD.items() for lod in range(3)]
        path = args.out_dir / f"stores_{tier}.glb"
        write_glb(path, meshes, images)
        print(path, path.stat().st_size, {n: len(m.arrays()[3]) for n, m in meshes})


if __name__ == "__main__":
    main()
