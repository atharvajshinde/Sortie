#!/usr/bin/env python3
"""Builds the player's own body for every cockpit (headless Blender 5.x).

Torso, vest, harness, G-suit, boots, sleeves and gloves as seen from the pilot's
own eyes. There is no head: the camera is there, and its shadow would lie on the
dials whenever the sun is behind. Clothes and equipment are
original and made by this script. The hands start from the MakeHuman base mesh
(CC0), which this script poses round the stick and the throttle and gives gloves.

Positions are in the pilot frame of `cockpit_f16c.py`: r = right, f = forward,
u = up from the design eye point, in metres; parts are in millimetres.

The F-16C, F-22A and F-35A have their stick on the right console; in the F-15C and F/A-18C
(`cockpit_twins.py`) it stands between the knees. Arms, name tag and kneeboard
differ, the rest is the same.

The model is in one pose. `crates/sortie-render/src/pilot_body.rs` bends it: it
reads the joints from the `pilot_joint_*` empties and works out from them which
joint moves each vertex, so node and joint names must match there.

ESTIMATED: body measurements, colours and positions of the equipment.

Usage:
  blender --background --python tools/blender/pilot_f16c.py -- \
      --jet f16c --out-dir assets/prepared/f16c --tier both [--preview]
"""

from __future__ import annotations

import argparse
import json
import math
import sys
import time
from pathlib import Path

import bpy
import numpy as np
from mathutils import Matrix

sys.path.insert(0, str(Path(__file__).resolve().parent))
import cockpit_f16c as cf
import cockpit_kit as kit
import preprocess_aircraft as pa
from cockpit_kit import (MM, Part, Surface, box, extrude, frame, grid, lathe, loft, rotate, round_rect, smooth_path,
                         translate, tube)

HANDS = Path(__file__).resolve().parents[2] / "assets/raw/makehuman"
V = lambda *a: np.array(a, float)  # noqa: E731

SURFACES = {
    # Sage green Nomex of the flight suit, a darker G-suit and vest over it.
    "suit": Surface((0.165, 0.190, 0.122), 0.92, 0.0, grain=0.30, grain_mm=1.7, mottle=0.20),
    "gsuit": Surface((0.112, 0.130, 0.084), 0.90, 0.0, grain=0.34, grain_mm=1.9, mottle=0.24),
    "vest": Surface((0.108, 0.118, 0.078), 0.90, 0.0, grain=0.36, grain_mm=2.2, mottle=0.18),
    "strap": Surface((0.150, 0.146, 0.108), 0.84, 0.0, grain=0.34, grain_mm=1.4, mottle=0.10),
    "glove": Surface((0.120, 0.142, 0.092), 0.88, 0.0, grain=0.26, grain_mm=1.4, mottle=0.18),
    "leather": Surface((0.200, 0.190, 0.165), 0.62, 0.0, grain=0.30, grain_mm=1.5, mottle=0.22),
    "boot": Surface((0.022, 0.021, 0.020), 0.46, 0.0, wear=0.25, wear_color=(0.09, 0.08, 0.07), grain=0.20, grain_mm=1.6),
    "rubber": Surface((0.020, 0.020, 0.021), 0.72, 0.0, grain=0.12, grain_mm=1.2),
    "hose": Surface((0.050, 0.055, 0.048), 0.66, 0.0, grain=0.08),
    "steel": Surface((0.30, 0.30, 0.29), 0.36, 0.85, wear=0.4, mottle=0.12),
    "black": Surface((0.024, 0.024, 0.026), 0.50, 0.0, wear=0.3, wear_color=(0.14, 0.14, 0.13), grain=0.08),
    "paper": Surface((0.40, 0.39, 0.34), 0.85, 0.0, mottle=0.04),
}

# Joints in the pilot frame, metres. Left is -r.
SHOULDER = V(0.178, -0.135, -0.262)
UPPER_ARM, FOREARM = 0.292, 0.262
HIP = V(0.098, 0.020, -0.668)
KNEE = V(0.172, 0.462, -0.572)
ANKLE = V(0.142, 0.742, -0.862)
SPINE = V(0.0, -0.040, -0.700)


def side_of(p, s):
    return p * V(s, 1.0, 1.0)


class Jet:
    """What differs between the jets. Positions as in the cockpit scripts."""

    def __init__(self, call, name, stick, thumb_up, knuckles, shoulder, elbow_to, notes):
        self.call, self.name = call, name
        self.stick = stick  # Foot of the stick's grip.
        self.thumb_up, self.knuckles = thumb_up, knuckles  # Axes of the right hand.
        self.shoulder = shoulder  # The right one.
        self.elbow_to = elbow_to
        self.notes = notes


THROTTLE = V(-0.3795, 0.266, -0.745)
# The thumb's three bones: along the top of an upright grip, and round a bar.
UPRIGHT = ((0.62, 0.62, -0.48), (0.34, 0.80, -0.50), (0.05, 0.86, -0.50))
OVER_BAR = ((0.66, 0.70, -0.27), (0.24, 0.95, -0.14), (-0.10, 0.98, -0.08))


def holds(jet) -> dict:
    """For each hand: where its grip is, its axes (x towards the thumb, y
    towards the knuckles), its thumb, its shoulder and where the elbow goes."""
    # Right: round the upright stick with the thumb on top. Left: over the
    # throttle's bar with the thumb inboard.
    return {
        "R": (jet.stick + V(0.0, 0.007, 0.086), jet.thumb_up, jet.knuckles, UPRIGHT, jet.shoulder, jet.elbow_to),
        "L": (THROTTLE + V(0.012, 0.002, 0.2645), V(0.97, -0.06, 0.24), V(0.06, 0.985, 0.16), OVER_BAR, side_of(SHOULDER, -1), V(-0.42, -0.25, -1.0)),
    }


ARMED = (("BINGO", "900 KG"), ("GUN", "UNDER 900 M"), ("SEAT", "ARMED"))


def centre_stick(call, name, fuel, aoa, last=ARMED) -> Jet:
    # The arm comes from the right, and the shoulder forward, to reach it.
    # Fuel and angle of attack are those in the jet's `aircraft.ron`.
    return Jet(call, name, V(0.0, 0.405, -0.635), V(-0.06, 0.16, 0.98), V(-0.42, 0.90, 0.02), V(0.172, -0.092, -0.268), V(0.75, -0.25, -0.75),
               (("GEAR", "3 GREEN"), ("FUEL, FULL", fuel), ("AOA LIMIT", aoa), *last))


def side_stick(call, name, notes) -> Jet:
    return Jet(call, name, V(0.3775, 0.318, -0.545), V(-0.10, 0.20, 0.97), V(-0.14, 0.98, -0.12), SHOULDER, V(0.42, -0.25, -1.0), notes)


JETS = {
    "f16c": side_stick("VIPER", "F-16C",
                (("GEAR DOWN", "300 KT MAX"), ("FINAL AOA", "11-13 DEG"), ("CORNER", "330-440 KT"), ("BINGO", "900 KG"), ("GUN", "UNDER 900 M"), ("SEAT", "ARMED"))),
    "f15c": centre_stick("EAGLE", "F-15C", "6100 KG", "27.5 DEG"),
    "xf15": centre_stick("ALTAIR", "XF-15", "6100 KG", "35 DEG", (("CANARDS", "FREE"), ("NOZZLES", "20 DEG"), ("SEAT", "ARMED"))),
    "fa18c": centre_stick("HORNET", "F/A-18C", "4930 KG", "25 DEG"),
    "tejas": centre_stick("TEJAS", "TEJAS MK 1", "2458 KG", "24 DEG"),
    "f22a": side_stick("RAPTOR", "F-22A",
                       (("GEAR", "3 GREEN"), ("FUEL, FULL", "8165 KG"), ("AOA LIMIT", "27.5 DEG"), ("BINGO", "900 KG"), ("GUN", "UNDER 900 M"), ("SEAT", "ARMED"))),
    "f35a": side_stick("PANTHER", "F-35A",
                       (("GEAR", "3 GREEN"), ("FUEL, FULL", "8278 KG"), ("AOA LIMIT", "27.5 DEG"), ("BINGO", "900 KG"), ("GUN", "UNDER 900 M"), ("SEAT", "ARMED"))),
}


def unit(v):
    return v / max(np.linalg.norm(v), 1e-12)


def elbow_of(shoulder, wrist, hint):
    """Two-bone solution; the elbow goes towards `hint`."""
    d = wrist - shoulder
    dist = min(np.linalg.norm(d), 0.999 * (UPPER_ARM + FOREARM))
    ax = unit(d)
    a = (UPPER_ARM**2 - FOREARM**2 + dist**2) / (2 * dist)
    h = math.sqrt(max(UPPER_ARM**2 - a * a, 0.0))
    return shoulder + ax * a + unit(hint - ax * float(hint @ ax)) * h


# --------------------------------------------------------------------------
# Hands
# --------------------------------------------------------------------------
class Hand:
    """The left hand of the base mesh in its own frame: x towards the thumb,
    y towards the knuckles, z out of the back of the hand. Millimetres."""

    MM_PER_UNIT = 117.0  # The base mesh is in decimetres; a large man's hand.
    FINGERS = (2, 3, 4, 5)

    def __init__(self):
        verts, uvs, faces, group = [], [], [], ""
        for line in open(HANDS / "base.obj", encoding="utf-8"):
            t = line.split()
            if not t:
                continue
            if t[0] == "v":
                verts.append([float(x) for x in t[1:4]])
            elif t[0] == "vt":
                uvs.append([float(x) for x in t[1:3]])
            elif t[0] == "g":
                group = t[1]
            elif t[0] == "f" and group == "body":
                faces.append([[int(x) - 1 for x in c.split("/")[:2]] for c in t[1:]])
        self.v = np.array(verts)
        self.uv = np.array(uvs)
        skel = json.load(open(HANDS / "default.mhskel", encoding="utf-8"))
        self.weights = json.load(open(HANDS / "default_weights.mhw", encoding="utf-8"))["weights"]
        joint = {k: self.v[ids].mean(0) for k, ids in skel["joints"].items()}
        self.head = {k: joint[b["head"]] for k, b in skel["bones"].items()}
        self.tail = {k: joint[b["tail"]] for k, b in skel["bones"].items()}

        own = {}
        for name, pairs in self.weights.items():
            if name.endswith(".L") and name.startswith(("finger", "metacarpal", "wrist")):
                for i, w in pairs:
                    own[i] = own.get(i, 0.0) + w
        self.faces = [f for f in faces if all(own.get(i, 0.0) > 0.25 for i, _ in f)]

        knuckles = np.mean([self.head[f"finger{k}-1.L"] for k in self.FINGERS], axis=0)
        wrist = self.head["wrist.L"]
        y = unit(knuckles - wrist)
        x = self.head["finger2-1.L"] - self.head["finger5-1.L"]
        x = unit(x - y * float(x @ y))
        self.axes = np.stack([x, y, np.cross(x, y)])
        self.origin = knuckles

    def local(self, p):
        return (np.asarray(p) - self.origin) @ self.axes.T * self.MM_PER_UNIT

    def posed(self, bend, thumb, reach=0.0):
        """Vertices with the fingers bent. `bend` gives the angle below the
        back of the hand of the three bones of each finger, `thumb` the
        directions of the thumb's bones."""
        moves = {}
        for k in (1, *self.FINGERS):
            m = np.eye(4)
            for b in (1, 2, 3):
                name = f"finger{k}-{b}.L"
                head, tail = self.local(self.head[name]), self.local(self.tail[name])
                d = unit(tail - head)
                if k == 1:
                    want = unit(V(*thumb[b - 1]))
                else:
                    a = math.radians(bend[k][b - 1])
                    # Bent fingers come together.
                    want = unit(V(d[0] * 0.35, math.cos(a), -math.sin(a)))
                turn = np.eye(4)
                turn[:3, :3] = shortest_turn(d, want)
                at = m @ np.append(head, 1.0)
                m = translate(*at[:3]) @ turn @ translate(*-head)
                moves[name] = m
        out = self.local(self.v)
        total, moved = np.zeros(len(out)), np.zeros_like(out)
        rest = np.c_[out, np.ones(len(out))]
        for name, m in moves.items():
            for i, w in self.weights.get(name, ()):
                moved[i] += w * (m @ rest[i])[:3]
                total[i] += w
        return out * (1.0 - np.minimum(total, 1.0))[:, None] + moved


def shortest_turn(a, b):
    v, c = np.cross(a, b), float(a @ b)
    k = np.array([[0, -v[2], v[1]], [v[2], 0, -v[0]], [-v[1], v[0], 0]])
    return np.eye(3) + k + k @ k / (1.0 + c)


def glove(hand: Hand, verts, keep, ratio) -> Part:
    """Part of the hand mesh with a glove's thickness. `ratio` thins it out."""
    used = sorted({i for f in hand.faces for i, _ in f})
    index = {i: n for n, i in enumerate(used)}
    p = verts[used]
    me = bpy.data.meshes.new("hand")
    me.from_pydata(p.tolist(), [], [[index[i] for i, _ in f] for f in hand.faces])
    layer = me.uv_layers.new(name="UVMap")
    layer.data.foreach_set("uv", np.array([hand.uv[t] for f in hand.faces for _, t in f]).ravel())
    ob = bpy.data.objects.new("hand", me)
    bpy.context.scene.collection.objects.link(ob)
    # Cloth hides tendons and nails and adds a little all round.
    smooth = ob.modifiers.new("smooth", "SMOOTH")
    smooth.factor, smooth.iterations = 0.5, 3
    thick = ob.modifiers.new("thick", "DISPLACE")
    thick.strength, thick.mid_level = 1.9, 0.0
    if ratio < 1.0:
        thin = ob.modifiers.new("thin", "DECIMATE")
        thin.ratio = ratio
    got = ob.evaluated_get(bpy.context.evaluated_depsgraph_get()).to_mesh()
    got.calc_loop_triangles()
    co = np.array([v.co[:] for v in got.vertices])
    uv = np.array([d.uv[:] for d in got.uv_layers[0].data])
    tris = [(tuple(t.vertices), tuple(t.loops)) for t in got.loop_triangles]
    # Both halves of a quad get one material, which keeps the seams straight.
    whole = [(np.array(got.polygons[t.polygon_index].center), np.array(got.polygons[t.polygon_index].normal)) for t in got.loop_triangles]
    # Texture islands in millimetres, so the cloth has one scale.
    area = lambda q: 0.5 * abs((q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[1][1] - q[0][1]) * (q[2][0] - q[0][0]))  # noqa: E731
    flat = sum(area(uv[list(ls)]) for _, ls in tris)
    solid = sum(0.5 * np.linalg.norm(np.cross(co[b] - co[a], co[c] - co[a])) for (a, b, c), _ in tris)
    uv *= math.sqrt(solid / max(flat, 1e-12))
    # Islands: triangles that share texture corners.
    root = {}

    def find(a):
        while root.setdefault(a, a) != a:
            root[a] = root[root[a]]
            a = root[a]
        return a

    key = lambda l: tuple(np.round(uv[l], 2))  # noqa: E731
    for _, ls in tris:
        for l in ls[1:]:
            root[find(key(ls[0]))] = find(key(l))
    part, charts = Part(75.0), {}
    for (vs, ls), (mid, n) in zip(tris, whole):
        q = co[list(vs)]
        if not keep(mid):
            continue
        isle = find(key(ls[0]))
        if isle not in charts:
            charts[isle] = part.new_chart()
        # Leather on the palm and on what touches the grip.
        grip = unit(V(0.0, GRIP[1] - mid[1], GRIP[2] - mid[2]))
        palm = n[2] < -0.55 if mid[1] < -30 else n @ grip > 0.45
        part.tri(q, uv[list(ls)], charts[isle], "leather" if palm and mid[1] > -78 else "glove")
    bpy.data.objects.remove(ob, do_unlink=True)
    return part


# Gripped cylinder in the hand frame: below the knuckles.
GRIP = V(0.0, 1.0, -33.0)
FIST = {2: (30, 84, 134), 3: (34, 90, 142), 4: (36, 94, 146), 5: (36, 94, 146)}


# --------------------------------------------------------------------------
# Cloth
# --------------------------------------------------------------------------
def noise(seed):
    rng = np.random.default_rng(seed)
    k = rng.normal(size=(7, 2)) * V(1.0, 1.0)
    ph = rng.uniform(0, 6.28, 7)
    return lambda a, b: sum(math.sin(k[i][0] * a + round(k[i][1] * 1.4) * b + ph[i]) for i in range(7)) / 3.5


def cloth_tube(path, radii, n, mat, folds=(), seed=1, flat=1.0, wrinkle=1.0, up=(0, 0, 1)) -> Part:
    """Sleeve or trouser leg along `path` (mm). `folds` are (distance along the
    path, reach, depth, inner side) of the places where it bunches up."""
    p = np.array(path, float)
    d = np.concatenate([[0.0], np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))])
    rad = np.interp(d, *zip(*radii))
    t = np.gradient(p, axis=0)
    t /= np.linalg.norm(t, axis=1, keepdims=True)
    x = unit(np.cross(V(*up), t[0]))
    wob, rows = noise(seed), []
    ang = np.linspace(0.0, 2.0 * math.pi, n + 1)
    for q, tt, r, s in zip(p, t, rad, d):
        x = unit(x - tt * float(x @ tt))
        y = np.cross(tt, x)
        ring = []
        for a in ang:
            out = math.cos(a) * x + math.sin(a) * y
            a = a % (2.0 * math.pi)
            depth = wrinkle * 2.4 * wob(s * 0.035, a)
            for at, reach, deep, inner in folds:
                near = math.exp(-(((s - at) / reach) ** 2))
                bunch = 0.35 + 0.65 * max(0.0, float(out @ unit(V(*inner))))
                wave = math.sin(s * 2 * math.pi / 27.0 + 1.5 * math.sin(a + seed) + 1.6 * wob(s * 0.02, a))
                depth += wrinkle * 1.7 * deep * near * bunch * (1.0 - 2.0 * abs(wave) ** 0.7)
            ring.append(q + out * (r + depth) * (1.0 if flat == 1.0 else (abs(math.cos(a)) + abs(math.sin(a)) * flat)))
        rows.append(ring)
    return grid(np.array(rows), mat, Part(80.0))


def bent_path(a, b, c, rows, round_mm=55.0):
    """From a over b to c with a rounded corner."""
    a, b, c = (np.asarray(q, float) for q in (a, b, c))
    p, q = b + unit(a - b) * round_mm, b + unit(c - b) * round_mm
    curve = [(1 - t) ** 2 * p + 2 * t * (1 - t) * b + t * t * q for t in np.linspace(0, 1, 12)]
    pts = np.array([a, *curve, c])
    d = np.concatenate([[0.0], np.cumsum(np.linalg.norm(np.diff(pts, axis=0), axis=1))])
    s = np.linspace(0.0, d[-1], rows)
    return np.stack([np.interp(s, d, pts[:, k]) for k in range(3)], 1), float(np.interp(6, range(len(d)), d))


class Body:
    """Rows of the torso: height, middle, half width, half depth (mm)."""

    ROWS = np.array([(-760, 12, 172, 118), (-700, 0, 178, 124), (-620, -26, 172, 124), (-530, -60, 168, 122), (-440, -94, 184, 126),
                     (-360, -124, 198, 124), (-300, -146, 194, 108), (-262, -154, 168, 92), (-234, -152, 118, 78), (-214, -142, 82, 70),
                     (-190, -126, 70, 66), (-168, -114, 67, 64)], float)

    @classmethod
    def at(cls, u):
        return [np.interp(u, cls.ROWS[:, 0], cls.ROWS[:, k]) for k in (1, 2, 3)]

    @classmethod
    def front(cls, r, u, out=0.0):
        """Point of the chest at height `u` and `r` to the right, and its normal."""
        def p(r_, u_):
            f, w, d = cls.at(u_)
            x = min(abs(r_) / w, 0.985)
            return V(r_, f + d * (1.0 - x**2.5) ** (1 / 2.5), u_)

        a = p(r, u)
        n = unit(np.cross(p(r + 4, u) - p(r - 4, u), p(r, u + 6) - p(r, u - 6)))
        n = n if n[1] > 0 else -n
        return a + n * out, n


def on_chest(r, u, out=0.0, turn=0.0):
    """Frame on the chest in metres: x right, y up along the cloth, z out."""
    p, n = Body.front(r, u, out)
    m = frame(p * MM, np.cross(V(0, 0, 1), n) * (1 if n[1] > 0 else -1), (0, 0, 1))
    if m[:3, 2] @ n < 0:
        m = frame(p * MM, -np.cross(V(0, 0, 1), n), (0, 0, 1))
    return m @ rotate("Z", turn)


def strap(points, width, mat, side, lift=3.0, n=4) -> Part:
    """Webbing along `points` (mm); `side` points along its width, per point."""
    path = smooth_path(points, n)
    across = smooth_path(side, n)
    rows = []
    for k, (p, s) in enumerate(zip(path, across)):
        t = path[min(k + 1, len(path) - 1)] - path[max(k - 1, 0)]
        s = unit(s - unit(t) * float(s @ unit(t)))
        nrm = unit(np.cross(s, t))
        rows.append([p - s * width / 2, p - s * width / 2 + nrm * lift, p + s * width / 2 + nrm * lift, p + s * width / 2])
    return grid(np.array(rows), mat, Part(30.0))


# --------------------------------------------------------------------------
# The pilot
# --------------------------------------------------------------------------
class Pilot:
    roofed = False

    def __init__(self, high: bool, px: int, jet: Jet):
        self.b = kit.Builder(high, {"pilot": px})
        self.high = high
        self.jet = jet
        self.joints = {}

    def seg(self, a, b):
        return a if self.high else b

    def put(self, node, part, m=None, key=None, density=1.0, decal=None):
        self.b.add(part, cf.TO_BLENDER @ (np.eye(4) if m is None else m), node, "pilot", key, density, decal)


def torso(c: Pilot) -> None:
    n = c.seg(36, 16)
    us = np.linspace(-760, -168, c.seg(44, 13))
    wob = noise(5)
    rows = []
    for u in us:
        f, w, d = Body.at(u)
        ring = []
        for x, y in kit.superellipse(w, d, n, 2.5):
            a = math.atan2(y, x) % (2 * math.pi)
            # The suit bunches up at the belt and pulls at the shoulders.
            belly = math.exp(-(((u + 640) / 80) ** 2))
            wave = math.sin(u * 2 * math.pi / 34.0 + 1.3 * math.sin(2 * a) + 1.5 * wob(u * 0.02, a))
            k = 2.6 * wob(u * 0.03, a) + 7.0 * belly * (1 - 2 * abs(wave) ** 0.7)
            q = unit(V(x, y))
            ring.append((x + q[0] * k * c.high, f + y + q[1] * k * c.high, u))
        rows.append(ring)
    suit = grid(np.array(rows), "suit", Part(80.0))
    c.put("pilot_torso", suit.outward(), density=0.8)
    # Collar, open at the front, and the dark inside of the neck.
    ring = kit.superellipse(76, 74, c.seg(26, 12), 2.0)
    collar = [[(x * s, -114 + y * s + g, u) for x, y in ring] for s, u, g in ((1.0, -196, -6), (1.10, -176, 0), (1.06, -160, 3), (0.92, -166, 2), (0.8, -200, -4))]
    c.put("pilot_torso", grid(np.array(collar), "suit", Part(60.0)).outward())
    c.put("pilot_torso", lathe([(66, 0), (0, 1)], c.seg(18, 10), "black"), translate(0, -0.114, -0.180), density=0.3)

    # Survival vest: a second skin with an open front, hemmed all round.
    for s in (-1, 1):
        rows = []
        for u in np.linspace(-590, -290, c.seg(22, 7)):
            row = []
            for r in np.linspace(36, 178, c.seg(14, 5)):
                p, _ = Body.front(s * r, u, 9.0 + (1.2 * wob(u * 0.05, r * 0.03) if c.high else 0))
                row.append(p)
            rows.append(row)
        vest = grid(np.array(rows), "vest", Part(60.0)).facing((0, 2000, -400))
        c.put("pilot_torso", vest, density=0.9)
        hem = [Body.front(s * 36, u, 8.0)[0] for u in np.linspace(-590, -290, c.seg(18, 6))]
        c.put("pilot_torso", tube(hem, 3.4, c.seg(7, 4), "strap", caps=(False, False)), density=0.7)
        low = [Body.front(s * r, -590, 7.0)[0] for r in np.linspace(36, 178, c.seg(12, 5))]
        c.put("pilot_torso", tube(low, 3.4, c.seg(7, 4), "strap", caps=(False, False)), density=0.7)
        # Pockets with flaps and a snap.
        for r, u, w, h, dep in ((104, -540, 88, 84, 24), (108, -435, 84, 74, 20)):
            m = on_chest(s * r, u, 9.0)
            pocket = extrude(round_rect(w, h, 9, c.seg(4, 1)), dep, "vest", 6.0, 50.0)
            c.put("pilot_torso", pocket, m, density=0.9)
            flap = extrude(round_rect(w + 5, h * 0.42, 6, c.seg(4, 1)), 5, "vest", 2.0, 50.0)
            c.put("pilot_torso", flap, m @ translate(0, h * 0.31 * MM, dep * MM), density=0.9)
            if c.high:
                c.put("pilot_torso", lathe([(6, 0), (5.4, 2.4), (0, 3)], 12, "steel"), m @ translate(0, h * 0.18 * MM, (dep + 5) * MM), key="snap")

    # Torso harness: webbing over the shoulders, chest strap, leg straps.
    for s in (-1, 1):
        pts, across = [], []
        for u, r in ((-600, 74), (-520, 70), (-430, 66), (-350, 72), (-300, 84)):
            pts.append(Body.front(s * r, u, 11.0)[0])
            across.append(V(1, 0, 0))
        f, _, d = Body.at(-262)
        pts += [V(s * 98, f + d * 0.52 + 12, -246), V(s * 104, f - 20, -238), V(s * 100, f - 95, -290)]
        across += [V(1, 0.1 * s, 0), V(1, 0, 0), V(1, 0, 0)]
        c.put("pilot_torso", strap(pts, 44, "strap", across, n=c.seg(5, 2)).facing((0, 1500, 900)), density=1.0)
        # Koch fitting where the seat's shoulder belt joins.
        m = on_chest(s * 74, -330, 16.0, turn=s * -8)
        c.put("pilot_torso", extrude(round_rect(46, 58, 7, c.seg(4, 1)), 7, "steel", 2.0), m, key="koch")
        c.put("pilot_torso", extrude(round_rect(28, 30, 5, c.seg(3, 1)), 5, "black", 1.4), m @ translate(0, 0.004, 0.007), key="kochin")
        if c.high:
            c.put("pilot_torso", tube([(-17, -20, 9), (17, -20, 9)], 3.2, 8, "steel"), m, key="kochbar")
    chest = [Body.front(r, -404, 13.0)[0] for r in np.linspace(-96, 96, 7)]
    c.put("pilot_torso", strap(chest, 42, "strap", [V(0, 0, 1)] * 7, n=c.seg(4, 1)).facing((0, 2000, -400)))
    m = on_chest(0, -404, 16.0)
    c.put("pilot_torso", extrude(round_rect(62, 54, 6, c.seg(4, 1)), 6, "steel", 1.8), m)
    c.put("pilot_torso", extrude(round_rect(40, 34, 4, c.seg(3, 1)), 4, "black", 1.2), m @ translate(0, 0, 0.006))

    # Oxygen connector on the right chest, hose down to the console. The mask's own
    # hose would fill the view when looking down, so it is left out.
    base = Body.front(118, -352, 24.0)[0]
    c.put("pilot_torso", box(46, 60, 18, "black", 4.0), on_chest(118, -352, 9.0))
    c.put("pilot_torso", lathe([(17, 0), (17, 16), (21, 17), (21, 26), (15, 28), (0, 28)], c.seg(20, 9), "black"),
          frame(base * MM, (1, 0, 0), (0, 0.6, 0.5)))
    down = smooth_path([base + V(8, 10, -18), base + V(34, 36, -80), base + V(46, 20, -180), base + V(52, -24, -300)], c.seg(16, 4))
    c.put("pilot_torso", ribbed(down, 13.5, c.seg(14, 7), c.high), density=0.8)

    # Name tag on the left chest.
    area = c.b.sheet.area(92, 46)
    area.rect(0, 0, 90, 44, (28, 24, 20, 255), (150, 132, 84, 255), 1.0, 4)
    area.text(0, 9, c.jet.call, 11, (196, 176, 118, 255))
    area.text(0, -9, c.jet.name, 8, (196, 176, 118, 255))
    tag = extrude(round_rect(92, 46, 4, c.seg(3, 1)), 2.0, "leather", 0.6)
    c.put("pilot_torso", tag, on_chest(-104, -352, 10.0), density=2.0, decal=lambda p, k: area.uv(p[0], p[1]) if k[2] > 0.6 else None)


def ribbed(path, r, n, high):
    rad = np.full(len(path), float(r))
    if high:
        rad[1::2] -= 2.2
    return tube(path, rad, n, "hose")


def legs(c: Pilot) -> None:
    for s in (-1, 1):
        name = "R" if s > 0 else "L"
        hip, knee, ankle = (side_of(p, s) * 1000 for p in (HIP, KNEE, ANKLE))
        rows = c.seg(72, 14)
        path, bend = bent_path(hip + (hip - knee) * 0.10, knee, ankle + (ankle - knee) * 0.02, rows, 80.0)
        end = np.linalg.norm(np.diff(path, axis=0), axis=1).sum()
        radii = [(0, 92), (bend * 0.45, 88), (bend * 0.85, 71), (bend, 69), (bend + 70, 64), (bend + 170, 62), (end, 52)]
        leg = cloth_tube(path, radii, c.seg(28, 11), "gsuit", [(bend + 20, 70, 6.5, (0, -0.7, -0.7)), (30, 60, 5.0, (0, 0.3, 1)), (end - 30, 40, 4.0, (0, 1, 0))],
                         seed=3 + s, wrinkle=float(c.high))
        c.put(f"pilot_leg_{name}", leg.outward(), density=0.75)
        c.joints[f"knee_{name}"], c.joints[f"ankle_{name}"] = knee / 1000, ankle / 1000

        axis = unit(knee - hip)
        side = unit(np.cross(axis, V(0, 0, 1)))
        top = unit(np.cross(side, axis))
        # G-suit bladder panel, with its zip along the thigh.
        if c.high:
            zip_ = [hip + axis * t + top * (60 + 6 * math.sin(t * 0.008)) - side * s * 64 for t in np.linspace(60, 370, 26)]
            c.put(f"pilot_leg_{name}", tube(zip_, 3.0, 6, "steel", caps=(False, False)), density=0.6)
        pocket = extrude(round_rect(104, 150, 10, c.seg(4, 1)), 13, "gsuit", 5.0, 50.0)
        shin = unit(ankle - knee)
        fwd = unit(np.cross(V(1, 0, 0), shin))
        fwd = fwd if fwd[2] > 0 else -fwd
        c.put(f"pilot_leg_{name}", pocket, frame((knee + shin * 165 + fwd * 58) * MM, (1, 0, 0), -shin), density=0.8)

        boot(c, s, name, ankle)

    # Kneeboard on the left thigh: notes for the flight.
    hip, knee = side_of(HIP, -1) * 1000, side_of(KNEE, -1) * 1000
    axis = unit(knee - hip)
    m = frame((hip + axis * 285 + V(0, 0, 1) * 86) * MM, (1, 0, 0), axis)
    w, h = 128, 178
    area = c.b.sheet.area(w, h)
    ink = (34, 36, 40, 255)
    area.rect(0, 0, w - 8, h - 8, (176, 172, 156, 255))
    area.text(0, 72, f"SORTIE  {c.jet.name}", 9, ink)
    for k, (a, b) in enumerate(c.jet.notes):
        y = 52 - 19 * k
        area.text(-54, y, a, 6.4, ink, "lm")
        area.text(54, y, b, 6.4, ink, "rm")
        area.line([(-54, y - 9), (54, y - 9)], (120, 124, 128, 255), 0.5)
    c.put("pilot_leg_L", extrude(round_rect(w + 14, h + 18, 7, c.seg(4, 1)), 7, "black", 2.0), m, density=0.7)
    card = extrude(round_rect(w, h, 3, 1), 1.2, "paper")
    c.put("pilot_leg_L", card, m @ translate(0, 0, 0.007), density=2.0, decal=lambda p, k: area.uv(p[0], p[1]) if k[2] > 0.6 else None)
    c.put("pilot_leg_L", box(60, 14, 8, "steel", 2.0), m @ translate(0, 0.088, 0.007))
    band = [hip + axis * 285 + V(math.cos(a) * 88, 0, math.sin(a) * 84) for a in np.linspace(-0.6, math.pi + 0.6, c.seg(20, 8))]
    c.put("pilot_leg_L", strap(band, 38, "strap", [axis] * len(band), n=1).facing(hip + axis * 285 + V(0, 0, 3000)), density=0.7)


def boot(c: Pilot, s, name, ankle) -> None:
    """Flight boot flat on its pedal. The toe points forward and up."""
    toe, up = unit(V(0.02 * s, 0.62, 0.78)), unit(V(0, -0.78, 0.62))
    heel = ankle + V(0, 22, -52)
    n = c.seg(20, 9)
    rows = []
    for t, w, h, lift in ((-34, 20, 30, 20), (-26, 34, 44, 26), (0, 40, 52, 30), (50, 40, 46, 26), (100, 44, 36, 16), (150, 48, 29, 8), (190, 45, 25, 4), (218, 34, 20, 0), (230, 14, 9, -4)):
        mid = heel + toe * t + up * (lift + 18)
        rows.append([mid + V(1, 0, 0) * x + up * y for x, y in kit.superellipse(w, h, n, 2.4)])
    c.put(f"pilot_foot_{name}", loft(rows, "boot", smooth_deg=70.0), density=0.7)
    shaft = np.array([ankle + V(0, -30, 62), ankle + V(0, -10, 24), ankle + V(0, 6, -10), ankle + V(0, 16, -34)])
    c.put(f"pilot_foot_{name}", tube(shaft, [55, 50, 47, 44], n, "boot"), density=0.6)
    if c.high:
        for t in np.linspace(34, 116, 7):
            a = heel + toe * t + up * (100 - 0.42 * t)
            for d in (-1, 1):
                c.put(f"pilot_foot_{name}", tube([a - V(24, 0, 0) - toe * 6 * d - up * 9, a + up * 4, a + V(24, 0, 0) + toe * 6 * d - up * 9], 2.1, 5, "rubber"), density=0.5)


def arms(c: Pilot, hand: Hand) -> None:
    held = holds(c.jet)
    for name, s in (("R", 1), ("L", -1)):
        # Frame of the hand: z comes out of its back.
        at, x, y, thumb, shoulder, elbow_to = held[name]
        verts = hand.posed(FIST, thumb)
        x = unit(x)
        y = unit(y - x * float(x @ y))
        # The right hand is the left one mirrored.
        z = np.cross(x, y) * (1 if name == "L" else -1)
        m = np.eye(4)
        m[:3, 0], m[:3, 1], m[:3, 2] = x, y, z
        m[:3, 3] = at - m[:3, :3] @ (GRIP * MM)

        index_tip = hand.local(hand.head["finger2-1.L"])
        fingers = set()
        for b in (1, 2, 3):
            fingers |= {i for i, w in hand.weights[f"finger2-{b}.L"] if w > 0.5}
        pts = verts[sorted(fingers)]

        def is_index(p):
            return float(np.min(np.linalg.norm(pts - p, axis=1))) < 5.0 and p[1] > -4.0

        ratio = 1.0 if c.high else 0.21
        split = name == "R"
        parts = [(f"pilot_hand_{name}", glove(hand, verts, (lambda p: not is_index(p)) if split else (lambda p: True), ratio))]
        if split:
            parts.append(("pilot_index_R", glove(hand, verts, is_index, ratio)))
            c.joints["index_R"] = (m @ np.append(index_tip * MM, 1.0))[:3]
        for node, part in parts:
            if name == "R":
                part.flip()
            # Builder expects a rotation for normals; mirroring is done here.
            part.xform(np.diag([1, 1, -1 if name == "R" else 1, 1.0]))
            k = m.copy()
            k[:3, 2] *= -1 if name == "R" else 1
            c.put(node, part, k, density=1.5)

        wrist = (m @ np.append(hand.local(hand.head["wrist.L"]) * MM, 1.0))[:3]
        elbow = elbow_of(shoulder, wrist, elbow_to)
        for k, p in (("shoulder", shoulder), ("elbow", elbow), ("wrist", wrist)):
            c.joints[f"{k}_{name}"] = p
        c.joints[f"grip_{name}"] = at

        past = wrist + m[:3, 1] * 0.012
        path, bend = bent_path(shoulder * 1000, elbow * 1000, past * 1000, c.seg(74, 13), 50.0)
        # The sleeve starts inside the chest and comes over the shoulder.
        inside = smooth_path([V(68 * s, -128, -262), V(122 * s, -131, -244), shoulder * 1000], c.seg(5, 2))[:-1]
        over = np.linalg.norm(np.diff(np.vstack([inside, path[:1]]), axis=0), axis=1).sum()
        path, bend = np.vstack([inside, path]), bend + over
        end = np.linalg.norm(np.diff(path, axis=0), axis=1).sum()
        radii = [(0, 46), (over * 0.55, 62), (over, 71), (over + 50, 69), (over + 0.6 * (bend - over), 60), (bend, 55), (bend + 70, 53), (end - 70, 42), (end - 14, 38.5), (end, 39.5)]
        sleeve = cloth_tube(path, radii, c.seg(24, 11), "suit",
                            [(bend, 62, 6.0, (-0.4 * s, 0.6, 0.7)), (over + 40, 50, 5.0, (0, 0.5, -0.8)), (end - 48, 34, 3.4, (0, 0, 1))], seed=11 + s, wrinkle=float(c.high))
        c.put(f"pilot_arm_{name}", sleeve.outward(), density=0.9)
        # Turned edge and tab of the cuff.
        d = unit(path[-1] - path[-2])
        fr = frame((path[-1] - d * 2) * MM, np.cross(d, V(0, 0, 1)), np.cross(np.cross(d, V(0, 0, 1)), d))
        fr = fr if fr[:3, 2] @ d > 0 else fr @ rotate("X", 180)
        c.put(f"pilot_arm_{name}", lathe([(38, -13), (40.5, -12), (41, 0), (38, 2), (30, -4)], c.seg(24, 11), "suit", 60.0), fr, density=0.8)
        if name == "L" and c.high:
            watch(c, wrist, m)


def watch(c: Pilot, wrist, m) -> None:
    """Pilot's watch, strapped over the left cuff."""
    area = c.b.sheet.area(40, 40)
    area.disc(0, 0, 19, (12, 13, 15, 255))
    for k in range(12):
        a = math.radians(30 * k)
        area.line([(math.sin(a) * 14.5, math.cos(a) * 14.5), (math.sin(a) * 17.5, math.cos(a) * 17.5)], (222, 226, 214, 255), 1.4 if k % 3 == 0 else 0.7)
    area.line([(0, 0), (-7.5, 5.5)], (222, 226, 214, 255), 1.6)
    area.line([(0, 0), (5, 12.5)], (222, 226, 214, 255), 1.1)
    k = m.copy()
    k[:3, 3] = wrist - m[:3, 1] * 0.036 + m[:3, 2] * 0.050
    case = lathe([(22, -4), (22, 5), (20, 8), (18.4, 8.2)], 28, "steel")
    c.put("pilot_arm_L", case, k)
    face = lathe([(18.6, 0), (0, 0.4)], 28, "black")
    c.put("pilot_arm_L", face, k @ translate(0, 0, 0.007), density=2.5, decal=lambda p, n: area.uv(-p[1], p[0]) if n[2] > 0.5 else None)
    ring = [wrist * 1000 - m[:3, 1] * 36 + m[:3, 0] * math.cos(a) * 50 + m[:3, 2] * (math.sin(a) * 50 - 1) for a in np.linspace(0, 2 * math.pi, 25)]
    c.put("pilot_arm_L", strap(ring, 20, "black", [m[:3, 1]] * 25, 2.5, 1), density=0.6)


def surroundings() -> None:
    """Rough cockpit round the body, only to shade it while baking."""
    def slab(r0, r1, f0, f1, u0, u1):
        p = [cf.TO_BLENDER @ V(r, f, u, 1) for r in (r0, r1) for f in (f0, f1) for u in (u0, u1)]
        me = bpy.data.meshes.new("shade")
        me.from_pydata([q[:3].tolist() for q in p], [], [(0, 1, 3, 2), (4, 5, 7, 6), (0, 1, 5, 4), (2, 3, 7, 6), (0, 2, 6, 4), (1, 3, 7, 5)])
        bpy.context.scene.collection.objects.link(bpy.data.objects.new("shade", me))

    slab(-0.30, 0.30, -0.45, -0.31, -0.95, 0.05)  # seat back
    slab(-0.21, 0.21, -0.20, 0.32, -0.95, -0.79)  # seat pan
    for s in (-1, 1):
        slab(s * 0.30, s * 0.50, -0.35, 0.60, -1.0, -0.62)  # consoles
        slab(s * 0.48, s * 0.52, -0.35, 1.0, -1.0, -0.26)  # walls
    slab(-0.40, 0.40, 0.58, 0.95, -0.46, -0.12)  # panel
    slab(-0.09, 0.09, 0.50, 0.95, -0.95, -0.46)  # pedestal
    slab(-0.50, 0.50, -0.35, 1.1, -1.05, -1.0)  # floor


def build(high: bool, px: int, hand: Hand, jet: Jet) -> Pilot:
    c = Pilot(high, px, jet)
    torso(c)
    legs(c)
    arms(c, hand)
    c.joints["spine"] = SPINE
    return c


def export(c: Pilot, maps, out: Path) -> None:
    mat = cf.baked_material("mat_pilot", maps["pilot"])
    mats = {("pilot", s): mat for s in SURFACES}
    root = bpy.data.objects.new("pilot_root", None)
    bpy.context.scene.collection.objects.link(root)
    for name, parts in c.b.nodes.items():
        c.b.mesh(name, parts, mats, np.eye(4), False).parent = root
    for name, p in c.joints.items():
        e = bpy.data.objects.new(f"pilot_joint_{name}", None)
        bpy.context.scene.collection.objects.link(e)
        e.parent = root
        e.matrix_world = Matrix.Translation((cf.TO_BLENDER @ np.append(p, 1.0))[:3])
    bpy.context.view_layer.update()
    pa.export_glb(out)


def main() -> None:
    argv = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else []
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--jet", choices=list(JETS), default="f16c")
    ap.add_argument("--out-dir", required=True, type=Path)
    ap.add_argument("--tier", choices=["high", "potato", "both"], default="both")
    ap.add_argument("--preview", action="store_true", help="half-size textures, few samples")
    a = ap.parse_args(argv)
    a.out_dir.mkdir(parents=True, exist_ok=True)
    cf.SURFACES = SURFACES
    for tier in (["high", "potato"] if a.tier == "both" else [a.tier]):
        t0 = time.time()
        pa.clear_scene()
        high = tier == "high"
        c = build(high, (2048 if high else 1024) // (2 if a.preview else 1), Hand(), JETS[a.jet])
        density = c.b.pack()
        tris = c.b.triangles()
        print(f"[pilot] {tier}: {sum(tris.values())} triangles, texels/mm {density}, geometry {time.time() - t0:.0f} s")
        print("[pilot]", json.dumps(tris), flush=True)
        surroundings()
        maps = cf.bake_maps(c, high, a.preview)
        for ob in [o for o in bpy.data.objects if o.name.startswith("shade")]:
            bpy.data.objects.remove(ob, do_unlink=True)
        out = a.out_dir / f"{a.jet}_pilot_{tier}.glb"
        export(c, maps, out)
        s = pa.inspect_exported_glb(out)
        print(f"[pilot] {out}: {s['triangles']} tris, {s['materials']} materials, {s['file_bytes'] // 1024} KB, {time.time() - t0:.0f} s", flush=True)


if __name__ == "__main__":
    main()
