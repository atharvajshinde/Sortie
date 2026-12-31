"""Makes the three ships of data/ships/ships.glb: a cargo ship, a fishing boat and a warship.

They are our own designs; none is a real ship and none carries a name, number or flag. Run with
    blender --background --python tools/blender/ships.py -- --out data/ships/ships.glb

Axes as for the jets: +X port, +Y up, +Z bow, waterline at 0, metres. The solid boxes in
crates/sortie-core/src/ships.rs follow the sizes used here. Colours are per vertex, linear, with the shade in alpha.
Alpha 0 marks glass, which the game lights after dark.
"""

import argparse
import json
import math
import struct
import sys
from pathlib import Path

import bpy  # noqa: F401  With Blender as a Python module this must come first.
import numpy as np
from mathutils import Vector
from mathutils.bvhtree import BVHTree

LEVELS = 4


def srgb(r, g, b):
    c = np.array([r, g, b]) / 255.0
    return tuple(np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4))


ANTIFOUL = srgb(118, 44, 36)
BOOT = srgb(30, 31, 34)
WHITE = srgb(214, 212, 204)
GLASS = (*srgb(38, 46, 52), "glass")
DARK = srgb(46, 48, 50)
STEEL = srgb(122, 124, 122)


class Mesh:
    """Triangles with a colour each. Faces are wound counter-clockwise from outside."""

    def __init__(self):
        self.tri, self.col, self.glass = [], [], []

    def face(self, pts, color):
        """A flat convex polygon."""
        pts = [np.asarray(p, float) for p in pts]
        for i in range(1, len(pts) - 1):
            t = np.array([pts[0], pts[i], pts[i + 1]])
            if np.linalg.norm(np.cross(t[1] - t[0], t[2] - t[0])) > 1e-7:
                self.tri.append(t)
                self.col.append(color[:3])
                self.glass.append(len(color) > 3)

    def away(self, pts, centre, color):
        """The same, turned to face away from `centre`."""
        p = np.asarray(pts, float)
        n = sum(np.cross(p[i] - p[0], p[i + 1] - p[0]) for i in range(1, len(p) - 1))
        self.face(p if n @ (p.mean(0) - centre) > 0 else p[::-1], color)

    def loft(self, rings, colors, bottom=False, top=True):
        """Skin over convex rings of equal length, from bottom to top. `colors`: one, or one per storey."""
        rings = [np.asarray(r, float) for r in rings]
        many = isinstance(colors, list)
        c = np.mean([r.mean(0) for r in rings], 0)
        for k, (a, b) in enumerate(zip(rings, rings[1:])):
            for i in range(len(a)):
                j = (i + 1) % len(a)
                mid = 0.5 * (a.mean(0) + b.mean(0))
                self.away([a[i], a[j], b[j], b[i]], mid, colors[k] if many else colors)
        end = (colors[-1], colors[0]) if many else (colors, colors)
        if top:
            self.away(rings[-1], c, end[0])
        if bottom:
            self.away(rings[0], c, end[1])

    def box(self, x, y, z, color, bottom=False, top_color=None, shrink=(0, 0)):
        """Between the pairs `x`, `y` and `z`; the top is smaller by `shrink` on each side."""
        ring = lambda h, dx, dz: [(x[0] + dx, h, z[0] + dz), (x[1] - dx, h, z[0] + dz), (x[1] - dx, h, z[1] - dz), (x[0] + dx, h, z[1] - dz)]
        self.loft([ring(y[0], 0, 0), ring(y[1], *shrink)], color, bottom, top_color is None)
        if top_color is not None:
            self.away(ring(y[1], *shrink), np.array([np.mean(x), y[0], np.mean(z)]), top_color)

    def tube(self, a, b, r, color, sides=6, r2=None, caps=True):
        """A cylinder or cone between two points."""
        a, b = np.asarray(a, float), np.asarray(b, float)
        d = (b - a) / np.linalg.norm(b - a)
        u = np.cross(d, (0, 1, 0) if abs(d[1]) < 0.9 else (1, 0, 0))
        u /= np.linalg.norm(u)
        v = np.cross(d, u)
        ang = np.arange(sides) * 2 * math.pi / sides + math.pi / sides
        ring = lambda p, q: [p + q * (math.cos(t) * u + math.sin(t) * v) for t in ang]
        self.loft([ring(a, r), ring(b, r if r2 is None else r2)], color, caps, caps)

    def storey(self, outline, y, color, win=None, band=None, roof=None, lean=0.0, detail=True):
        """Walls over a convex `outline` of (x, z) from `y[0]` to `y[1]`, leaning in by `lean` at the top.
        `band`: heights of the windows, `win`: (width, gap). Without `detail` the windows run into one strip."""
        o = np.asarray(outline, float)
        c = o.mean(0)
        up = lambda p, h: np.array([p[0], h, p[1]]) + np.array([c[0] - p[0], 0, c[1] - p[1]]) / max(np.linalg.norm(c - p), 1e-6) * lean * (h - y[0]) / (y[1] - y[0])
        mid = np.array([c[0], np.mean(y), c[1]])
        for i in range(len(o)):
            a, b = o[i], o[(i + 1) % len(o)]
            length = np.linalg.norm(b - a)
            cuts, panes = [0.0, 1.0], [False]
            if band and length > 1.6:
                if detail and win:
                    n = max(int((length - 0.6) / (win[0] + win[1])), 1)
                    side = (length - n * win[0] - (n - 1) * win[1]) / 2
                    cuts, panes = [0.0], []
                    for k in range(n):
                        s = side + k * (win[0] + win[1])
                        cuts += [s / length, (s + win[0]) / length]
                        panes += [False, True]
                    cuts.append(1.0)
                    panes.append(False)
                else:
                    e = 0.3 / length
                    cuts, panes = [0.0, e, 1 - e, 1.0], [False, True, False]
            rows = [y[0], *band, y[1]] if band else list(y)
            for r, (h0, h1) in enumerate(zip(rows, rows[1:])):
                for s0, s1, pane in zip(cuts, cuts[1:], panes):
                    q = [up(a + (b - a) * s0, h0), up(a + (b - a) * s1, h0), up(a + (b - a) * s1, h1), up(a + (b - a) * s0, h1)]
                    self.away(q, mid, GLASS if pane and r == 1 else color)
        self.away([up(p, y[1]) for p in o], mid - (0, 100, 0), roof or color)

    def rail(self, path, h=1.05, step=2.2, color=WHITE):
        """Posts and two bars along points on the deck."""
        for a, b in zip(path, path[1:]):
            a, b = np.asarray(a, float), np.asarray(b, float)
            for up in (0.55 * h, h):
                self.tube(a + (0, up, 0), b + (0, up, 0), 0.035, color, 3, caps=False)
            n = max(int(np.linalg.norm(b - a) / step), 1)
            for k in range(n + 1):
                p = a + (b - a) * k / n
                self.tube(p, p + (0, h, 0), 0.035, color, 3, caps=False)


def rect(x, z):
    return [(-x, z[0]), (x, z[0]), (x, z[1]), (-x, z[1])]


def hull(m, spec, stations, deck_color, cross=1):
    """The hull from its lines. `spec`: ends(y) -> (stern z, bow z); half(s, y) -> half width at share `s` of the
    length; deck(s) -> its height; paint: (height, colour up to there), from the keel up."""
    rows = []
    for s in stations:
        top = spec["deck"](s)
        row = []
        for y, _ in spec["paint"]:
            h = min(y, top) if y is not None else top
            z0, z1 = spec["ends"](h)
            row.append((max(spec["half"](s, h), 0.0), h, z0 + s * (z1 - z0)))
        rows.append(np.array(row))
    colors = [c for _, c in spec["paint"][1:]]
    flip = np.array([-1.0, 1.0, 1.0])
    for a, b in zip(rows, rows[1:]):
        for k, c in enumerate(colors):
            q = [a[k], a[k + 1], b[k + 1], b[k]]
            n = np.cross(q[1] - q[0], q[2] - q[0])
            assert n[0] > -1e-6 or abs(n[0]) < 0.35 * np.linalg.norm(n), "a side of the hull is inside out"
            m.face(q, c)
            m.face([p * flip for p in q[::-1]], c)
        # Bottom and deck, wound by hand because they need not be flat.
        m.face([a[0], b[0], b[0] * flip, a[0] * flip], colors[0])
        for i in range(cross):
            f, g = 1 - 2 * i / cross, 1 - 2 * (i + 1) / cross
            at = lambda p, w: p * (w, 1, 1)
            m.face([at(a[-1], f), at(a[-1], g), at(b[-1], g), at(b[-1], f)], deck_color)
    stern = rows[0]
    for k, c in enumerate(colors):
        m.face([stern[k], stern[k] * flip, stern[k + 1] * flip, stern[k + 1]], c)


def spread(n, sharp=1.6):
    """Shares of the length, closer together at the bow."""
    s = np.linspace(0, 1, n)
    return 1 - (1 - s) ** sharp


def ease(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return float(t * t * (3 - 2 * t))


# --------------------------------------------------------------------------
# The ships
# --------------------------------------------------------------------------
def cargo(lod):
    m = Mesh()
    side, deck, cream = srgb(28, 52, 82), srgb(104, 58, 48), srgb(206, 202, 188)

    def half(s, h):
        full = 10.5 * (1 - 0.12 * (1 - ease(0, 0.12, s)))
        low = np.clip((h + 6) / 3, 0, 1)
        sharp = 2.2 + 0.09 * max(h, 0) * 4
        bow = 1 - max((s - 0.74) / 0.26, 0) ** sharp
        stern = 1 - (1 - low) * 0.9 * max((0.22 - s) / 0.22, 0) ** 1.3
        return full * bow * stern * (0.82 + 0.18 * low**0.5)

    lines = {
        "ends": lambda y: (-68.0 + max(-y, 0) * 0.7, 62.5 + max(y, 0) * 0.62),
        "half": half,
        "deck": lambda s: 6.0,
        "paint": [(-6.0, None), (-3.6, ANTIFOUL), (0.35, ANTIFOUL), (1.0, BOOT), (3.4, side), (None, side)]
        if lod < 2 else [(-6.0, None), (-3.0, ANTIFOUL), (0.7, ANTIFOUL), (None, side)],
    }
    hull(m, lines, spread([33, 17, 9, 6][lod]), deck, [6, 2, 1, 1][lod])
    # Forecastle: the same lines carried on upward.
    fore = dict(lines, deck=lambda s: 8.4, paint=[(5.98, None), (None, side)])
    first = (46.0 + 68.0) / (62.5 + 6 * 0.62 + 68.0)
    n = [10, 6, 4, 3][lod]
    hull(m, fore, first + (1 - first) * spread(n, 1.4), deck, [4, 1, 1, 1][lod])
    # Containers: six bays of eight rows, stacked up to three high.
    pick = np.random.default_rng(4)
    paints = [srgb(*c) for c in [(136, 54, 42), (42, 74, 112), (52, 96, 74), (150, 98, 44), (120, 122, 118), (70, 60, 58), (168, 164, 150), (96, 44, 52)]]
    for bay, z in enumerate([-37.0, -24.6, -9.6, 2.8, 21.6, 33.8]):
        length = 11.9
        tall = pick.integers(2, 4, 8) if bay not in (2, 5) else pick.integers(1, 3, 8)
        paint = pick.integers(0, len(paints), (8, 3))
        # The bow is narrower than the stacks at the last bay.
        rows = range(8) if bay < 5 else range(1, 7)
        if lod >= 2:
            groups = [(rows[0], rows[-1] + 1)] if lod == 3 else [(rows[0], 4), (4, rows[-1] + 1)]
            for a, b in groups:
                h = 6.0 + 2.6 * float(np.mean(tall[a:b]))
                shade = tuple(np.mean([paints[paint[r, 0]] for r in range(a, b)], 0))
                m.box((-9.8 + a * 2.45, -9.8 + b * 2.45), (6.0, h), (z, z + length), shade)
            continue
        gap = 0.06 if lod == 0 else 0.0
        for r in rows:
            x = -9.8 + r * 2.45
            for t in range(tall[r]):
                c = paints[paint[r, t]]
                y = 6.0 + 2.6 * t
                q = [(x + gap, z), (x + 2.45 - gap, z), (x + 2.45 - gap, z + length), (x + gap, z + length)]
                low, high = [(a, y, b) for a, b in q], [(a, y + 2.6 - gap, b) for a, b in q]
                mid = np.array([x + 1.2, y + 1.3, z + 6])
                for i in range(4):
                    # Walls between two stacks are never seen.
                    beside = {1: r + 1, 3: r - 1}.get(i)
                    if beside is not None and beside in rows and tall[beside] > t:
                        continue
                    j = (i + 1) % 4
                    m.away([low[i], low[j], high[j], high[i]], mid, c)
                if t == tall[r] - 1:
                    m.away(high, mid, c)
    # Accommodation, bridge with its wings, funnel.
    tiers = 5
    if lod < 3:
        for k in range(tiers):
            y = 6.0 + 2.7 * k
            z1 = -46.0 - 0.15 * k
            band = (y + 1.1, y + 1.95) if lod < 2 else None
            m.storey(rect(9.0, (-60.0 + 0.5 * k, z1)), (y, y + 2.7), cream, (0.8, 1.5), band, detail=lod == 0)
            if lod == 0 and k:
                for x in (-9.0, 9.0):
                    m.box((min(x, x * 1.12), max(x, x * 1.12)), (y - 0.12, y), (-59.5, -48.0), STEEL, True)
                    m.rail([(x * 1.11, y, -59.4), (x * 1.11, y, -48.1)])
        wing = 10.4 if lod < 2 else 9.6
        m.storey(rect(wing, (-55.0, -45.8)), (19.5, 22.6), cream, (1.5, 0.22), (20.7, 21.9), detail=lod == 0, roof=STEEL)
    else:
        m.box((-9.0, 9.0), (6.0, 22.0), (-60.0, -46.0), cream)
    m.box((-3.4, 3.4), (6.0, 17.2), (-65.4, -59.6), cream)
    m.box((-2.2, 2.2), (17.2, 23.0), (-65.0, -60.6), side, shrink=(0.25, 0.5))
    m.box((-1.8, 1.8), (23.0, 24.2), (-64.4, -61.2), DARK)
    if lod < 3:
        m.tube((0, 22.6, -50.0), (0, 29.0, -50.0), 0.22, WHITE, 5, 0.12)
        for z in (-11.3, 20.1):
            m.tube((9.2, 6.0, z), (9.2, 18.0, z), 1.05, cream, [12, 7, 4][lod])
            m.box((8.1, 10.3), (18.0, 21.4), (z - 1.1, z + 1.1), cream, True)
            # The boom lies along the ship on its rest.
            tip = (9.2, 17.2, z + 21.5)
            m.tube((9.2, 19.6, z + 0.9), tip, 0.42, srgb(196, 146, 40), 4, 0.28)
            if lod < 2:
                m.tube((9.2, 21.4, z), (9.2, 23.0, z), 0.3, cream, 4)
                m.tube((9.2, 22.9, z), tip, 0.05, DARK, 3, caps=False)
        m.tube((0, 8.4, 57.0), (0, 17.0, 57.0), 0.25, cream, 5, 0.14)
    if lod < 2:
        for k in range(2):
            y = 24.6 + 1.7 * k
            m.box((-1.7 + k * 0.4, 1.7 - k * 0.4), (y, y + 0.24), (-49.9, -49.55), WHITE, True)
        for x in (-1, 1):
            # Lifeboats, orange as everywhere.
            m.loft([[(x * 9.9 + a * 0.4, 12.0, z) for a, z in [(-1, -57.4), (1, -57.4), (1, -52.0), (-1, -52.0)]],
                    [(x * 9.9 + a * 1.1, 12.9, z) for a, z in [(-1, -58.0), (1, -58.0), (1, -51.2), (-1, -51.2)]],
                    [(x * 9.9 + a * 0.6, 14.0, z) for a, z in [(-1, -57.2), (1, -57.2), (1, -52.2), (-1, -52.2)]]], srgb(204, 82, 28), True)
            m.tube((x * 2.4, 8.4, 52.0), (x * 2.4, 9.6, 52.0), 0.7, DARK, 8 if lod == 0 else 5)
        m.box((-1.4, 1.4), (8.4, 9.5), (49.0, 50.6), STEEL)
    if lod == 0:
        at = lambda s, dx: (lines["half"](s, 8.4) - dx, 8.4, -68 + s * (62.5 + 8.4 * 0.62 + 68))
        side_rail = [at(s, 0.15) for s in first + (1 - first) * spread(8, 1.4)[:-1]]
        for f in (1, -1):
            m.rail([(p[0] * f, p[1], p[2]) for p in side_rail])
            m.rail([(f * 10.25, 6.0, -44.5), (f * 10.25, 6.0, 8.0), (f * 10.1, 6.0, 26.0)])
            m.rail([(f * 9.0, 6.0, -67.6), (f * 10.0, 6.0, -60.0)])
            m.rail([(f * 10.3, 22.62, -54.9), (f * 10.3, 22.62, -46.0)])
        m.rail([(-9.0, 6.0, -67.6), (9.0, 6.0, -67.6)])
        m.rail([(-10.3, 22.62, -46.0), (10.3, 22.62, -46.0)])
        for z in (-39.0, -11.3, 18.6, 47.5):
            for x in (-4.0, 0.0, 4.0):
                if 7 < x or z != 47.5:
                    m.box((x - 0.5, x + 0.5), (6.0, 7.1), (z - 0.4, z + 0.4), STEEL)
        for z in (-10.9, 20.5):
            m.box((8.4, 10.0), (15.0, 15.2), (z - 2.4, z + 1.4), STEEL, True)
    return m


def fishing(lod):
    m = Mesh()
    blue, deck, cream = srgb(34, 78, 112), srgb(96, 92, 82), srgb(222, 218, 206)

    def sheer(s):
        return 1.25 + 1.25 * max((s - 0.45) / 0.55, 0) ** 1.8

    def half(s, h):
        low = np.clip((h + 1.4) / 1.3, 0, 1) ** 0.6
        bow = 1 - max((s - 0.5) / 0.5, 0) ** (2.0 + 0.5 * max(h, 0))
        return 2.4 * (1 - 0.16 * (1 - ease(0, 0.2, s))) * bow * (0.35 + 0.65 * low)

    lines = {
        "ends": lambda y: (-7.4 + max(-y, 0) * 0.5, 6.3 + max(y, 0) * 0.42),
        "half": half,
        "deck": sheer,
        "paint": [(-1.4, None), (-0.7, ANTIFOUL), (0.12, ANTIFOUL), (0.95, blue), (None, WHITE)]
        if lod < 2 else [(-1.4, None), (0.12, ANTIFOUL), (None, blue)],
    }
    st = spread([21, 11, 7, 5][lod])
    hull(m, lines, st, deck, [4, 2, 1, 1][lod])
    if lod < 2:
        # A bulwark around the deck, with an inner face.
        for a, b in zip(st[:-1], st[1:]):
            for f in (1, -1):
                q = []
                for s, up, inn in ((a, 0, 0), (b, 0, 0), (b, 0.6, 0), (a, 0.6, 0), (a, 0, 0.09), (b, 0, 0.09), (b, 0.6, 0.09), (a, 0.6, 0.09)):
                    y = sheer(s)
                    z0, z1 = lines["ends"](y)
                    q.append(np.array([f * max(half(s, y) - inn, 0.0), y + up, z0 + s * (z1 - z0)]))
                mid = np.mean(q, 0)
                for i in ((0, 1, 2, 3), (4, 5, 6, 7), (3, 2, 6, 7)):
                    m.away([q[k] for k in i], mid, WHITE)
    band = (3.0, 3.75)
    m.storey(rect(1.5, (-1.0, 2.6)), (1.3, 4.45), cream, (0.62, 0.16), band if lod < 3 else None, roof=blue, detail=lod == 0)
    if lod < 3:
        m.tube((0, 4.4, -0.3), (0, 8.6, -0.3), 0.09, WHITE, 5, 0.05)
        # Gantry for the nets.
        for x in (-1.6, 1.6):
            m.tube((x, 1.25, -6.3), (x * 0.8, 4.4, -6.6), 0.09, STEEL, 5)
        m.tube((-1.4, 4.4, -6.6), (1.4, 4.4, -6.6), 0.1, STEEL, 5)
    if lod < 2:
        m.box((-1.62, 1.62), (4.45, 4.6), (-1.1, 2.85), blue, True)
        m.tube((-1.0, 1.95, -4.6), (1.0, 1.95, -4.6), 0.6, srgb(52, 104, 84), 10 if lod == 0 else 6)
        m.tube((0, 4.6, 0.8), (0, 5.2, 0.8), 0.28, STEEL, 6)
        m.box((-0.65, 0.65), (5.2, 5.38), (0.68, 0.92), WHITE, True)
        m.tube((0, 5.8, -0.3), (0, 3.2, -5.4), 0.07, srgb(196, 146, 40), 4)
        m.tube((0.8, 4.4, -0.7), (0.8, 5.7, -0.7), 0.14, DARK, 6)
        m.box((-0.5, 0.5), (1.5, 2.3), (3.4, 4.4), STEEL)
        for x, z, c in [(-1.3, -2.2, (40, 110, 160)), (-1.3, -3.0, (190, 92, 36)), (1.3, -2.3, (190, 92, 36)), (1.25, -3.1, (188, 184, 170))]:
            m.box((x - 0.35, x + 0.35), (1.25, 1.85), (z - 0.3, z + 0.3), srgb(*c))
    if lod == 0:
        for x in (-1.55, 1.55):
            for z in (-0.4, 1.0):
                m.tube((x, 1.9, z - 0.25), (x, 1.9, z + 0.25), 0.22, srgb(204, 82, 28), 8)
        for f in (1, -1):
            pts = []
            for s in st[9:-1]:
                y = sheer(s)
                z0, z1 = lines["ends"](y)
                pts.append((f * (half(s, y) - 0.06), y + 0.6, z0 + s * (z1 - z0)))
            m.rail(pts, 0.6, 1.0)
        m.tube((0, 8.3, -0.3), (0, 3.4, 5.8), 0.02, DARK, 3, caps=False)
        m.tube((0, 8.3, -0.3), (0, 4.5, -6.6), 0.02, DARK, 3, caps=False)
    return m


def warship(lod):
    m = Mesh()
    grey, light, deck = srgb(112, 118, 122), srgb(126, 132, 135), srgb(74, 78, 80)

    def sheer(s):
        return 5.2 + 3.0 * max((s - 0.66) / 0.34, 0) ** 1.6

    def half(s, h):
        low = np.clip((h + 4.5) / 3.6, 0, 1) ** 0.6
        full = 7.4 * (1 - 0.13 * (1 - ease(0, 0.25, s)))
        bow = 1 - max((s - 0.48) / 0.52, 0) ** (1.75 + 0.16 * max(h, 0))
        stern = 1 - (1 - low) * 0.8 * max((0.25 - s) / 0.25, 0)
        return full * bow * stern * (0.3 + 0.7 * low)

    lines = {
        "ends": lambda y: (-61.5 + max(-y, 0) * 0.8, 56.0 + max(y, 0) * 0.7),
        "half": half,
        "deck": sheer,
        "paint": [(-4.5, None), (-2.4, ANTIFOUL), (-0.1, ANTIFOUL), (0.55, BOOT), (3.0, grey), (None, grey)]
        if lod < 2 else [(-4.5, None), (0.3, BOOT), (None, grey)],
    }
    hull(m, lines, spread([33, 17, 9, 6][lod], 1.5), deck, [6, 2, 1, 1][lod])
    rows = lambda *r: [[(x, y, z0), (-x, y, z0), (-x, y, z1), (x, y, z1)] for x, y, z0, z1 in r]
    # Main block with sloping sides, hangar at its after end.
    m.loft(rows((6.2, 5.1, -37.0, 30.0), (5.5, 10.6, -36.4, 28.6)), light)
    # Bridge.
    if lod < 3:
        front = lambda x, z: [(-x, 13.0), (x, 13.0), (x, z - 2.6), (x * 0.62, z), (-x * 0.62, z), (-x, z - 2.6)]
        m.storey(front(5.5, 28.4), (10.6, 12.4), light, lean=0.15)
        m.storey(front(5.35, 28.2), (12.4, 15.0), light, (1.15, 0.2), (13.1, 14.1), detail=lod == 0, roof=deck, lean=0.35)
    else:
        m.box((-5.4, 5.4), (10.6, 15.0), (13.0, 28.4), light)
    # Closed mast: a tapering tower with flat aerials in its faces.
    m.loft([[(x * 2.0, 15.0, 14.0), (-x * 2.0, 15.0, 14.0), (-x * 2.0, 15.0, 18.6), (x * 2.0, 15.0, 18.6)] for x in (1,)]
           + [[(1.5, 20.0, 14.7), (-1.5, 20.0, 14.7), (-1.5, 20.0, 18.0), (1.5, 20.0, 18.0)],
              [(1.05, 23.4, 15.2), (-1.05, 23.4, 15.2), (-1.05, 23.4, 17.5), (1.05, 23.4, 17.5)]], [light, srgb(96, 102, 106)])
    if lod < 3:
        m.tube((0, 23.4, 16.3), (0, 28.0, 16.3), 0.2, grey, 5, 0.08)
    # Funnel.
    m.loft(rows((2.4, 10.6, -15.0, -5.0), (1.9, 15.2, -14.2, -6.4)), light)
    m.loft(rows((1.7, 15.2, -13.8, -6.8), (1.6, 16.0, -13.6, -7.2)), DARK)
    # Gun.
    if lod < 3:
        m.loft([[(1.2, sheer(0.84) - 0.6, 38.4), (-1.2, sheer(0.84) - 0.6, 38.4), (-0.9, sheer(0.84) - 0.6, 42.0), (0.9, sheer(0.84) - 0.6, 42.0)],
                [(0.8, 8.5, 38.7), (-0.8, 8.5, 38.7), (-0.35, 8.0, 41.0), (0.35, 8.0, 41.0)]], light)
        m.tube((0, 7.7, 41.2), (0, 8.4, 45.4), 0.11, grey, 6 if lod == 0 else 4)
        m.box((-2.7, 2.7), (5.1, 6.3), (30.6, 35.6), grey, top_color=deck)
    if lod < 2:
        # Hatches of the launcher.
        for i in range(4):
            for j in range(4 if lod == 0 else 0):
                x, z = -2.1 + 1.1 * i, 31.0 + 1.1 * j
                m.box((x, x + 0.9), (6.3, 6.42), (z, z + 0.9), light)
        # Hangar door and the marks of the flight deck, on it and not in its plane.
        m.box((-3.4, 3.4), (5.2, 9.7), (-37.1, -36.6), srgb(92, 98, 102))
        for f in (1, -1):
            m.loft([[(f * 5.6, 6.1, z) for z in (-6.0, 3.0)] + [(f * 6.35, 6.1, z) for z in (3.0, -6.0)],
                    [(f * 5.4, 8.6, z) for z in (-6.0, 3.0)] + [(f * 6.05, 8.6, z) for z in (3.0, -6.0)]], srgb(70, 75, 78))
            m.box((min(f * 3.0, f * 4.6), max(f * 3.0, f * 4.6)), (10.6, 12.0), (-33.0, -29.0), light, shrink=(0.15, 0.2))
        m.tube((0, 10.6, -31.0), (0, 11.6, -31.0), 0.9, light, 10 if lod == 0 else 6)
        m.tube((0, 11.6, -31.0), (0, 13.3, -31.0), 0.85, WHITE, 10 if lod == 0 else 6, 0.45)
        m.tube((0, 10.6, 4.0), (0, 12.4, 4.0), 0.7, light, 8)
        m.box((-2.3, 2.3), (12.4, 14.0), (3.7, 4.4), srgb(84, 90, 94), True)
        for f in (1, -1):
            m.tube((f * 3.4, 15.0, 20.5), (f * 3.4, 16.0, 20.5), 0.3, light, 6)
            m.tube((f * 3.4, 16.0, 20.5), (f * 3.4, 17.6, 20.5), 0.9, WHITE, 10 if lod == 0 else 6, 0.35)
        m.box((-3.2, 3.2), (20.9, 21.15), (15.6, 16.4), grey, True)
    if lod == 0:
        pad = srgb(176, 176, 168)
        ring = [(math.cos(t) * 3.4, math.sin(t) * 3.4 - 49.0) for t in np.linspace(0, 2 * math.pi, 25)]
        for (x0, z0), (x1, z1) in zip(ring, ring[1:]):
            q = [(x0, 5.24, z0), (x1, 5.24, z1), (x1 * 0.9, 5.24, (z1 + 49) * 0.9 - 49), (x0 * 0.9, 5.24, (z0 + 49) * 0.9 - 49)]
            m.away(q, np.array([0, -90, -49.0]), pad)
        m.away([(-0.15, 5.24, -60.0), (0.15, 5.24, -60.0), (0.15, 5.24, -38.5), (-0.15, 5.24, -38.5)], np.array([0, -90, -49.0]), pad)
        for f in (1, -1):
            for k in range(5):
                m.tube((f * 5.75, 11.0, -26.0 + 1.8 * k), (f * 5.75, 11.0, -24.7 + 1.8 * k), 0.36, WHITE, 8)
            pts = []
            for s in np.linspace(0.8, 0.985, 9):
                y = sheer(s)
                z0, z1 = lines["ends"](y)
                pts.append((f * (half(s, y) - 0.12), y, z0 + s * (z1 - z0)))
            m.rail(pts, color=grey)
            m.rail([(f * 5.35, 10.6, -28.0), (f * 5.35, 10.6, 12.0)], color=grey)
            m.tube((f * 4.9, 15.0, 14.0), (f * 4.9, 21.0, 13.4), 0.05, DARK, 3)
            m.tube((f * 3.9, 10.6, -20.0), (f * 4.2, 17.5, -20.5), 0.05, DARK, 3)
        m.box((-1.0, 1.0), (sheer(0.93), sheer(0.93) + 0.9), (47.5, 49.0), light)
    return m


# --------------------------------------------------------------------------
# Shade, normals and the file
# --------------------------------------------------------------------------
def finish(m, lod, reach_m):
    """Vertices (place, normal, colour with shade) and indices, with creases above 38 degrees kept sharp."""
    t = np.array(m.tri)
    n = np.cross(t[:, 1] - t[:, 0], t[:, 2] - t[:, 0])
    area = np.linalg.norm(n, axis=1, keepdims=True)
    unit = n / area
    key = np.round(t.reshape(-1, 3) * 500).astype(np.int64)
    _, place = np.unique(key, axis=0, return_inverse=True)
    place = place.ravel()
    at = {}
    for c, p in enumerate(place):
        at.setdefault(int(p), []).append(c // 3)
    normal = np.zeros((len(place), 3))
    for c, p in enumerate(place):
        near = [f for f in at[int(p)] if unit[f] @ unit[c // 3] > 0.79]
        s = n[near].sum(0)
        normal[c] = s / np.linalg.norm(s)
    tree = BVHTree.FromPolygons([tuple(p) for p in t.reshape(-1, 3)], [(3 * i, 3 * i + 1, 3 * i + 2) for i in range(len(t))])
    # An even spread of directions over the half sphere, weighted by the cosine.
    count = 48
    k = np.arange(count) + 0.5
    r, a = np.sqrt(k / count), k * 2.399963
    rays = np.c_[r * np.cos(a), r * np.sin(a), np.sqrt(1 - r * r)]
    shade = np.ones(len(place))
    centre = t.mean(1)
    known = {}
    for c in range(len(place)):
        f = c // 3
        k = (int(place[c]), *np.round(normal[c] * 8).astype(int))
        if k in known:
            shade[c] = known[k]
            continue
        w = unit[f]
        to = centre[f] - t[f, c % 3]
        p = t[f, c % 3] + to * min(0.25 / max(np.linalg.norm(to), 1e-6), 0.3) + w * 0.04
        u = np.cross(w, (0, 1, 0) if abs(w[1]) < 0.9 else (1, 0, 0))
        u /= np.linalg.norm(u)
        v = np.cross(w, u)
        hits = 0.0
        for d in rays:
            _, _, _, dist = tree.ray_cast(Vector(p), Vector(d[0] * u + d[1] * v + d[2] * w), reach_m)
            if dist is not None:
                hits += 1.0 - dist / reach_m
        shade[c] = known[k] = 1.0 - 0.85 * hits / count
    col = np.repeat(np.array(m.col), 3, 0)
    glass = np.repeat(np.array(m.glass), 3)
    rgba = np.c_[np.clip(col, 0, 1), np.where(glass, 0.0, np.maximum(shade, 0.1))]
    rgba = np.round(rgba * 255).astype(np.uint8)
    full = np.concatenate([key, np.round(normal * 60).astype(np.int64), rgba.astype(np.int64)], 1)
    _, first, back = np.unique(full, axis=0, return_index=True, return_inverse=True)
    order = np.argsort(first)
    rank = np.empty_like(order)
    rank[order] = np.arange(len(order))
    first = first[order]
    return t.reshape(-1, 3)[first].astype(np.float32), normal[first].astype(np.float32), rgba[first], rank[back.ravel()].astype(np.uint16)


def write_glb(path, meshes):
    """One node per mesh, with places, normals and colours."""
    blob, views, accessors = bytearray(), [], []

    def put(a, kind, comp, target, bounds=False, norm=False):
        while len(blob) % 4:
            blob.append(0)
        views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": a.nbytes, "target": target})
        blob.extend(a.tobytes())
        acc = {"bufferView": len(views) - 1, "componentType": comp, "count": len(a), "type": kind}
        if bounds:
            acc |= {"min": a.min(0).tolist(), "max": a.max(0).tolist()}
        if norm:
            acc["normalized"] = True
        accessors.append(acc)
        return len(accessors) - 1

    nodes, out = [], []
    for name, (p, n, c, i) in meshes.items():
        out.append({"name": name, "primitives": [{
            "attributes": {"POSITION": put(p, "VEC3", 5126, 34962, True), "NORMAL": put(n, "VEC3", 5126, 34962), "COLOR_0": put(c, "VEC4", 5121, 34962, norm=True)},
            "indices": put(i, "SCALAR", 5123, 34963)}]})
        nodes.append({"name": name, "mesh": len(out) - 1})
    while len(blob) % 4:
        blob.append(0)
    doc = {"asset": {"version": "2.0", "generator": "Sortie tools/blender/ships.py"}, "scene": 0, "scenes": [{"nodes": list(range(len(nodes)))}],
           "nodes": nodes, "meshes": out, "accessors": accessors, "bufferViews": views, "buffers": [{"byteLength": len(blob)}]}
    text = json.dumps(doc, separators=(",", ":")).encode()
    text += b" " * (-len(text) % 4)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(struct.pack("<III", 0x46546C67, 2, 20 + len(text) + 8 + len(blob)) + struct.pack("<II", len(text), 0x4E4F534A) + text
                     + struct.pack("<II", len(blob), 0x004E4942) + bytes(blob))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args(sys.argv[sys.argv.index("--") + 1:])
    meshes = {}
    for name, make, reach in (("cargo", cargo, 9.0), ("fishing", fishing, 2.5), ("warship", warship, 7.0)):
        for lod in range(LEVELS):
            m = make(lod)
            t = np.array(m.tri)
            volume = np.einsum("ij,ij->i", t[:, 0], np.cross(t[:, 1], t[:, 2])).sum() / 6
            assert volume > 0, f"{name} {lod} is inside out"
            v = finish(m, lod, reach)
            assert len(v[0]) < 65536, f"{name} {lod}: too many vertices"
            meshes[f"{name}_lod{lod}"] = v
            lo, hi = v[0].min(0), v[0].max(0)
            print(f"{name} lod{lod}: {len(v[3]) // 3} triangles, {len(v[0])} vertices, from {np.round(lo, 1)} to {np.round(hi, 1)}, {volume:.0f} m3")
    write_glb(args.out, meshes)
    print(f"{args.out}: {args.out.stat().st_size} bytes")


main()
