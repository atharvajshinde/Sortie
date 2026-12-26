"""The fighter pilot of `escape.py` and what leaves the jet with them. All of it is original geometry on the CC0
MakeHuman body. Places on the body are canonical decimetres, as in `people_gear.py`; the seat, the kit and the raft
are in metres about the pilot's hips. ESTIMATED: every size of the equipment, by eye from public photographs."""

from __future__ import annotations

import math

import numpy as np

import people_body as pb
import people_gear as pg
import people_kit as pk
from people_body import along, arm_part, collar, forearm
from people_gear import DM, flat, halves, largest, mirror, rect, sweep
from people_kit import JOINT, V, Mesh, block, lathe, smooth, spline, tube, unit

M = "macrodetails/"
PILOT = pb.Look("Pilot", 1.80, {
    M + "caucasian-male-young": 0.75, M + "african-male-young": 0.15, M + "asian-male-young": 0.10, M + "universal-male-young-maxmuscle-averageweight": 0.45,
    M + "height/male-young-averagemuscle-averageweight-maxheight": 0.12, "head/head-rectangular": 0.25, "chin/chin-width-incr": 0.2, "neck/neck-scale-horiz-incr": 0.3},
    (190, 138, 112), (52, 38, 28), 0.3, "coverall", iris=(74, 92, 96), curl=(26, 36, 22), thumb=(8, 14, 16), seed=41, stubble=0.4)
SEAT, KIT, RAFT, LOBES = (pb.Look(n, 1.0, {}, (120, 120, 120), (0, 0, 0), 0.0, "") for n in ("Seat", "Kit", "Raft", "Lobes"))
LOOKS = [PILOT, SEAT, KIT, RAFT, LOBES]
BUDGET = {"Pilot": (30000, 7000, 1100), "Seat": (12000, 3200, 420), "Kit": (900, 340, 60), "Raft": (2200, 700, 130), "Lobes": (900, 300, 60)}


# --------------------------------------------------------------------------
# Layers on the flight suit: metres inside the border
# --------------------------------------------------------------------------
def leg_of(w, side):
    s = "L" if side > 0 else "R"
    return w[:, JOINT["Thigh" + s]] + w[:, JOINT["Shin" + s]] + w[:, JOINT["Foot" + s]]


def around(c):
    """Angle round a leg from its front towards the outside, for the left leg; the right one is mirrored."""
    x = np.abs(c[:, 0])
    mid = np.interp(c[:, 1], [-7.4, -3.7, -0.3], [2.18, 1.58, 1.12])
    return np.arctan2(x - mid, c[:, 2] - np.interp(c[:, 1], [-7.4, -3.7, -0.3], [-0.05, 0.25, 0.2]))


def g_suit(c, w):
    """Anti-G suit: thighs, shins and belly, with the knees and the fork left open."""
    a = np.abs(around(c))
    leg = np.maximum(leg_of(w, 1), leg_of(w, -1))
    thigh = np.minimum(DM * (c[:, 1] + 2.72), DM * (-0.62 - 0.75 * smooth(0.9, 0.2, np.abs(c[:, 0])) - c[:, 1]))
    shin = np.minimum(DM * (c[:, 1] + 6.75), DM * (-4.42 - c[:, 1]))
    # Side straps join the two past the knee.
    strap = np.minimum(DM * 0.8 * (0.42 - np.abs(np.abs(around(c)) - 1.75)), DM * np.minimum(c[:, 1] + 5.2, -2.0 - c[:, 1]))
    legs = np.where(leg > 0.5, np.maximum(np.maximum(thigh, shin), np.where(a > 0, strap, -1)), -1.0)
    belly = np.where(arm_part(w) < 0.3, np.minimum(DM * (c[:, 1] + 0.05), DM * (1.75 - c[:, 1])), -1.0)
    hip = np.where((np.abs(c[:, 0]) > 1.05) & (arm_part(w) < 0.3), np.minimum(DM * (np.abs(c[:, 0]) - 1.05), DM * np.minimum(c[:, 1] + 1.0, 0.5 - c[:, 1])), -1.0)
    return np.maximum.reduce([legs, belly, hip])


def vest(c, w):
    """Survival vest: open in front along the zip, deep arm holes."""
    neck = -DM * (collar(c) + 0.55 + 0.95 * smooth(0.2, 1.0, c[:, 2]) * smooth(1.0, 0.0, np.abs(c[:, 0])))
    front = np.where(c[:, 2] > 0.3, DM * (np.abs(c[:, 0]) - 0.10), 1.0)
    return np.minimum.reduce([neck, 0.16 * (0.26 - arm_part(w)), DM * (c[:, 1] - 1.75), front])


def torso_straps(c, w):
    """Harness: over the shoulders, across chest and back, and down to the legs."""
    x, y = np.abs(c[:, 0]), c[:, 1]
    body = arm_part(w) < 0.42
    line = np.interp(y, [-0.6, 1.2, 3.0, 4.6, 5.3], [1.55, 1.15, 0.92, 1.10, 1.24])
    up = np.where(body & (y > -0.4), DM * (0.235 - np.abs(x - line)), -1.0)
    chest = np.where(body & (c[:, 2] > 0.3) & (x < 1.05), DM * (0.215 - np.abs(y - 3.72)), -1.0)
    back = np.where(body & (c[:, 2] < 0.2) & (x < 1.05), DM * (0.22 - np.abs(np.abs(y - 3.9) - 0.75 * x)), -1.0)
    waist = np.where(body, DM * (0.21 - np.abs(y - 1.55)), -1.0)
    return np.maximum.reduce([up, chest, back, waist])


def leg_straps(c, w):
    """Slanted round the top of each thigh."""
    leg = np.maximum(leg_of(w, 1), leg_of(w, -1))
    out = np.abs(c[:, 0])
    return np.where(leg > 0.35, DM * (0.215 - np.abs(c[:, 1] + 1.55 - 0.72 * (out - 1.0))), -1.0)


def shin_pocket(c, w, side):
    s = np.where(leg_of(w, side) > 0.5, 1.0, -1.0)
    a = around(c) * 0.72
    return np.minimum(rect(a - 0.12, c[:, 1] + 5.55, 0.48, 0.72), s)


def thigh_pocket(c, w, side):
    s = np.where(leg_of(w, side) > 0.5, 1.0, -1.0)
    a = around(c) * 0.95
    return np.minimum(rect(a - 0.55, c[:, 1] + 1.78, 0.56, 0.62), s)


def sleeve_pocket(c, w):
    """For pens, on the left upper arm."""
    t = along(c, pb.SHOULDER, pb.ELBOW)
    d = unit(pb.ELBOW - pb.SHOULDER)
    n = unit(np.cross(d, V(0, 0, 1)))
    out = (c - pb.SHOULDER) @ (n if n[0] > 0 else -n)
    q = (c - pb.SHOULDER) @ unit(np.cross(d, n))
    return np.where((c[:, 0] > 0) & (out > 0) & (arm_part(w) > 0.5), rect(q, (t - 0.60) * 2.3, 0.34, 0.50), -1.0)


# --------------------------------------------------------------------------
# Helmet, visor and mask, canonical decimetres
# --------------------------------------------------------------------------
def brow(a):
    """Lower edge of the shell, `a` from the front: over the brows, down along the cheeks and round the nape."""
    a = abs(pg.wrap(a))
    return 7.86 - 1.42 * smooth(0.80, 1.16, a) + 0.30 * smooth(1.9, 2.7, a)


def helmet(s: pg.Skin) -> Mesh:
    return pg.shell(s, 0.33, brow, n=72, m=16, lip=0.12)


def edge_roll(s: pg.Skin) -> Mesh:
    """Rubber round the rim."""
    pts = []
    mid = V(0, 7.60, 0.22)
    for a in np.linspace(0, 2 * math.pi, 73)[:-1]:
        e = math.atan2(brow(a) - mid[1], 1.0)
        d = V(math.sin(a) * math.cos(e), math.sin(e), math.cos(a) * math.cos(e))
        pts.append(mid + d * (s.dome(d) + 0.27))
    p = np.array(pts)
    for _ in range(3):
        p = 0.5 * p + 0.25 * (np.roll(p, 1, 0) + np.roll(p, -1, 0))
    p = np.concatenate([p, p[:1]])
    return tube(p, 0.075, 8, caps=False)


def visor(s: pg.Skin) -> Mesh:
    """Dark visor, pulled down: one smooth sheet from over the brow to the mask."""
    a = np.linspace(-1.20, 1.20, 37)
    top = np.array([s.reach(q, 7.86) for q in a])
    top = np.convolve(np.r_[top[:3], top, top[-3:]], np.ones(7) / 7, "valid") + 0.42
    rows = []
    for f in np.linspace(0, 1, 11):
        low = 6.90 + 0.20 * smooth(0.45, 0.05, np.abs(a)) + 0.16 * smooth(0.8, 1.2, np.abs(a))
        y = 8.22 + (low - 8.22) * f
        bulge = 0.055 * math.sin(math.pi * f) - 0.13 * smooth(0.35, 0.0, f)
        r = top + bulge - 0.02 * f
        rows.append(np.stack([np.sin(a) * r, y, 0.25 + np.cos(a) * r * 1.02], 1))
    inner = [r - unit(r - V(0, 7.5, 0.25)) * 0.035 for r in rows[::-1]]
    return pk.grid([*rows, *inner, rows[0]])


def visor_track(s: pg.Skin) -> Mesh:
    """The knobs at the temples and the cover edge over the brow."""
    parts = []
    for side in (1, -1):
        d = unit(V(side * math.sin(1.22), 0.13, math.cos(1.22)))
        at = V(0, 7.60, 0.22) + d * (s.dome(d) + 0.33)
        k = lathe([(0, -0.03), (0.17, -0.03), (0.17, 0.07), (0.13, 0.10), (0, 0.10)], 14)
        x = unit(np.cross(V(0, 1, 0), d))
        k.p = k.p @ np.stack([x, d, np.cross(x, d)], 0) + at
        parts.append(pk.outward(k))
    a = np.linspace(-1.20, 1.20, 25)
    row = [V(0, 7.60, 0.22) + unit(V(math.sin(q), 0.62, math.cos(q))) * (s.dome(unit(V(math.sin(q), 0.62, math.cos(q)))) + 0.345) for q in a]
    parts.append(sweep(row, (0, 1, -0.5), 0.09, 0.035))
    return pk.join(parts)


MASK = ((1.02, 0.60, 0.50, 6.70), (1.22, 0.59, 0.53, 6.70), (1.50, 0.50, 0.50, 6.70), (1.76, 0.40, 0.43, 6.70), (1.95, 0.32, 0.34, 6.68), (2.06, 0.23, 0.25, 6.64), (2.08, 0.10, 0.10, 6.62))


def mask() -> Mesh:
    """Shell over nose, mouth and chin, narrower at the top."""
    rows = []
    th = np.arange(28) * 2 * math.pi / 28
    for z, hw, hh, cy in MASK:
        up = np.sin(th)
        x = hw * np.sign(np.cos(th)) * np.abs(np.cos(th)) ** 0.85 * (1 - 0.34 * np.clip(up, 0, 1) - 0.12 * np.clip(-up, 0, 1))
        rows.append(np.stack([x, cy + hh * up, z + 0.10 * np.clip(-up, 0, 1) * (z < 1.3) - 0.10 * np.abs(np.cos(th)) * (z < 1.6)], 1))
    rows.append([[0, 6.62, 2.08]] * 28)
    return pk.grid(rows, close=True)


def turned(profile, n, at, to) -> Mesh:
    """A lathe whose axis runs from `at` towards `to`."""
    m = lathe(profile, n)
    y = unit(V(*to))
    x = unit(np.cross(y, V(0.2, 0.3, 1.0)))
    m.p = m.p @ np.stack([x, y, np.cross(x, y)], 0) + V(*at)
    return pk.outward(m)


def mask_fittings(s: pg.Skin) -> Mesh:
    """Valves, microphone plug and the bayonets that hook into the helmet."""
    cup = [(0, 0), (0.165, 0), (0.175, 0.05), (0.15, 0.13), (0.10, 0.15), (0, 0.14)]
    parts = [turned(cup, 18, (0, 6.74, 2.03), (0, 0.12, 1)), turned([(0, 0), (0.17, 0), (0.17, 0.16), (0.14, 0.20), (0, 0.20)], 16, (0, 6.40, 1.80), (0, -0.75, 0.65))]
    for side in (1, -1):
        a, r = 1.13, s.reach(1.13, 6.95)
        end = V(side * math.sin(a) * (r + 0.36), 6.98, 0.25 + math.cos(a) * (r + 0.36))
        for y0, y1 in ((6.86, 0.05), (6.60, -0.06)):
            path = spline([(side * 0.40, y0, 1.60), (side * 0.66, 0.5 * (y0 + 6.98 + y1), 1.38), end + V(0, y1, 0)], 4)
            parts.append(sweep(path, (0, 1, 0), 0.11, 0.03))
        parts.append(block((0.10, 0.26, 0.24), 0.03, end))
    return pk.join(parts)


def hose(body: pb.Body, head: pg.Head) -> tuple[Mesh, Mesh]:
    """Ribbed oxygen hose from the mask to its connector on the harness, and that connector."""
    a = V(0, 6.27, 1.93) * head.k + head.o
    end = body.at((0.86, 3.30, 1.45)) + V(0.004, 0.0, 0.062)
    pts = [a, a + V(0.001, -0.034, 0.026), body.at((0.06, 5.25, 1.2)) + V(0.004, 0.0, 0.110), body.at((0.32, 4.35, 1.5)) + V(0.004, 0, 0.082), end + V(-0.004, 0.045, 0.008), end]
    path = spline(pts, 18)
    n = len(path)
    r = 0.0128 + 0.0021 * np.where(np.arange(n) % 2 == 0, 1.0, -1.0)
    m = tube(path, r, 12)
    top, low = a[1] - 0.012, end[1] + 0.13
    h = smooth(low, top, m.p[:, 1])
    m.c = m.p / DM
    m.w = np.zeros((len(m.p), len(pk.JOINTS)))
    m.w[:, JOINT["Head"]], m.w[:, JOINT["Chest"]] = h, 1 - h
    joint = pk.join([block((0.046, 0.030, 0.038), 0.006, end), turned([(0, 0), (0.019, 0), (0.019, 0.026), (0.015, 0.030), (0, 0.030)], 14, end + V(0, 0.010, 0), (0, 1, 0)),
                     block((0.030, 0.060, 0.010), 0.003, end + V(0, -0.03, -0.012))])
    joint.c = joint.p / DM
    return m, joint.rigid("Chest")


# --------------------------------------------------------------------------
# The pilot
# --------------------------------------------------------------------------
def pilot(base: pk.Base, body: pb.Body, cloth: Mesh) -> list[pg.Part]:
    skin, head = pg.Skin(base), pg.Head(body)
    parts: list[pg.Part] = []
    c, w = cloth.c, cloth.w

    def add(*a, **k):
        parts.append(pg.Part(*a, **k))
        return parts[-1]

    pressed = np.full(len(c), -1.0)

    def sewn(field, *a, **k):
        nonlocal pressed
        pressed = np.maximum(pressed, field)
        return pk.patch(cloth, field, *a, **k)

    def place(x, y, z=None):
        d = np.linalg.norm(c[:, :2] - V(x, y), axis=1) + (0 if z is None else np.abs(c[:, 2] - z)) + 9 * ((c[:, 2] < 0.3) if z is None else 0)
        d = d + 9 * (arm_part(w) > 0.4)
        i = np.argsort(d)[:12]
        return cloth.p[i].mean(0), unit(cloth.normals()[i].mean(0))

    # G-suit, vest and harness lie over each other.
    add("g suit", halves(sewn(g_suit(c, w), 0.0085, 0.006, soft=5)), "gsuit", (3600, 900, 170))
    add("vest", halves(sewn(vest(c, w), 0.010, 0.006, soft=10)), "vestcloth", (1700, 420, 90))
    for f, n, count in ((torso_straps(c, w), "straps", (2300, 520, 60)), (leg_straps(c, w), "leg straps", (700, 160, 20))):
        add(n, flat(largest(sewn(f, 0.0205 if n == "straps" else 0.0155, 0.0035, soft=8), 24)), "webbing", count, 1.0)
    for s in (1, -1):
        add("shin pocket", flat(sewn(shin_pocket(c, w, s), 0.018, 0.006, soft=8)), "gsuit", (260, 60, 0))
        add("thigh pocket", flat(sewn(thigh_pocket(c, w, s), 0.017, 0.006, soft=8)), "gsuit", (260, 60, 0))
    add("pen pocket", flat(sewn(sleeve_pocket(c, w), 0.007, 0.004, soft=6)), "flightsuit", (160, 40, 0))
    for n in "LR":
        cuff = np.where(w[:, JOINT["Forearm" + n]] + w[:, JOINT["Hand" + n]] > 0.5, DM * 2.9 * (0.050 - np.abs(forearm(c, w) - 0.89)), -1.0)
        add("cuff", flat(pk.patch(cloth, cuff, 0.006, 0.003, soft=3)), "flightsuit", (180, 40, 0))
    add("collar", flat(pg.neck_collar(body, skin)), "flightsuit", (520, 130, 20))

    # The suit itself. It gives way under every layer.
    edge = np.minimum.reduce([-DM * (collar(c) - 0.20), -DM * 3 * (forearm(c, w) - 0.93), DM * (c[:, 1] + 6.75)])
    under = cloth.copy()
    under.p = under.p - cloth.normals() * (0.007 * smooth(0.002, 0.010, pressed))[:, None]
    under, _ = pk.clip(under, edge)
    suit = halves(pk.weld(under))
    q = np.abs(suit.c) * V(1, 0, 0) + suit.c * V(0, 1, 1)
    near = np.min([np.linalg.norm(q - j, axis=1) / k for j, k in ((pb.ELBOW, 0.8), (pb.KNEE, 0.9), (pb.SHOULDER, 1.0), (pb.HIP, 1.3))], axis=0)
    parts.insert(0, pg.Part("suit", suit, "flightsuit", (7600, 1700, 330), keep=0.45 + 0.4 * smooth(1.3, 0.7, near)))

    # Pouches on the vest and the life preserver's packs under the arms.
    def pouch(name, at, n, size, mat, count, joint="Chest", tilt=0.0, lid=True):
        up = unit(V(0, 1, 0) - n * n[1])
        r = np.stack([np.cross(up, n), up, n], 1) @ pk.turn((0, 0, 1), tilt)
        m = [block(size, 0.35 * min(size))]
        if lid:
            m.append(block((size[0] * 1.04, size[1] * 0.40, size[2] * 0.30), 0.003, (0, size[1] * 0.32, size[2] * 0.42)))
            m.append(lathe([(0, 0), (0.005, 0), (0.005, 0.003), (0, 0.004)], 8).moved(pk.turn((1, 0, 0), 90), (0, size[1] * 0.17, size[2] * 0.57)))
        m = pk.join(m)
        m.c = m.p / DM
        m.p = m.p @ r.T + at + n * (0.45 * size[2] + 0.010)
        return add(name, flat(m.rigid(joint)), mat, count)

    for x, y, size in ((-0.62, 2.55, (0.082, 0.105, 0.034)), (0.55, 2.45, (0.078, 0.095, 0.032)), (-0.55, 4.25, (0.062, 0.075, 0.026))):
        pouch("pouch", *place(x, y), size, "vestcloth", (200, 60, 12))
    at, n = place(0.60, 4.55)
    radio = pouch("radio", at, n, (0.056, 0.115, 0.032), "vestcloth", (220, 60, 12))
    del radio
    for s in (1, -1):
        at, n = place(s * 1.55, 2.75, 0.25)
        n = unit(V(s, 0, 0.18))
        pouch("life preserver", at, n, (0.150, 0.190, 0.052), "preserver", (240, 80, 16), lid=False)
        # Beaded handle that inflates it.
        a = at + n * 0.055 + V(0, -0.09, 0.04)
        add("handle", flat(tube(spline([a, a + V(s * 0.006, -0.028, 0.012), a + V(s * 0.006, -0.040, 0.030), a + V(0, -0.012, 0.044)], 4), 0.0045, 6).rigid("Chest")), "yellow", (90, 30, 0))
        # Riser fitting on the collar bone, chest and hip buckles.
        for x, y, size, joint in ((1.00, 4.98, (0.050, 0.062, 0.017), "Chest"), (0.24, 3.72, (0.036, 0.052, 0.014), "Chest"), (1.22, 1.55, (0.055, 0.046, 0.015), "Hips")):
            at, n = place(s * x, y)
            up = unit(V(0, 1, 0) - n * n[1])
            r = np.stack([np.cross(up, n), up, n], 1)
            b = [block(size, 0.004), block((size[0] * 0.55, size[1] * 0.35, size[2] * 1.7), 0.003), turned([(0, 0), (0.007, 0), (0.007, 0.004), (0, 0.004)], 10, (0, -size[1] * 0.3, size[2] * 0.5), (0, 0, 1))]
            m = pk.join(b)
            m.c = m.p / DM
            m.p = m.p @ r.T + at + n * (0.022 + size[2] * 0.4)
            add("buckle", flat(m.rigid(joint)), "steel", (150, 44, 0))

    # Hose of the G-suit on the left hip.
    a, b = body.at((1.62, 0.95, 0.75)) + V(0.026, 0, 0.012), body.at((1.95, -1.1, 0.35)) + V(0.062, 0, 0.0)
    path = spline([a, a + V(0.040, -0.02, 0.016), 0.5 * (a + b) + V(0.036, 0, 0.012), b], 14)
    m = tube(path, 0.0125 + 0.0014 * np.where(np.arange(len(path)) % 2 == 0, 1, -1), 10)
    m.c = m.p / DM
    add("g hose", flat(m.rigid("Hips")), "rubber", (900, 200, 0))

    # Boots.
    boot = pg.Boot(base)
    for s in (1, -1):
        for name, m, count in (("upper", boot.upper, (900, 200, 26)), ("sole", boot.sole, (300, 80, 12)), ("laces", boot.laces, (256, 0, 0))):
            f = boot.fitted(m, body, s)
            f.c = m.c
            u = flat(m)
            f.uv = u.uv if s > 0 else u.uv[:, ::-1]
            add("boot " + name, f, {"upper": "blackboot", "sole": "sole", "laces": "blacklace"}[name], count, 0.95, "boot " + name)

    # Gloves over the cuffs.
    m = skin.cut(body, skin.hand, body.v)
    m, _ = pk.clip(m, DM * 3 * (forearm(m.c, m.w) - 0.93))
    k = smooth(1.0, 0.86, forearm(m.c, m.w))
    m.p = pk.relax(m.p, m.t, 2) + m.normals() * (0.0016 + 0.006 * k)[:, None]
    keep = smooth(1.0, 1.3, forearm(m.c, m.w))
    for s in (1, -1):
        add("hand", mirror(m, s), "flightglove", (1500, 330, 40), 1.4, "hand glove", keep)

    # The face shows between visor, mask and shell; the skull does not.
    m = pg.lips_shut(skin.cut(body, skin.head))
    m, _ = pk.clip(m, np.minimum.reduce([DM * (7.98 - m.c[:, 1]), DM * (m.c[:, 1] - 5.45), DM * (collar(m.c) + 0.14 - 0.22 * smooth(0.9, 0.2, m.c[:, 2]))]))
    add("head", m, "skin", (1900, 420, 60), 1.2)
    add("helmet", head(flat(helmet(skin))), "helmet55", (2300, 560, 130), 1.6)
    add("helmet edge", head(flat(edge_roll(skin))), "rubber", (800, 180, 0), 0.8)
    add("visor", head(flat(visor(skin))), "visor", (1100, 260, 60), 1.0)
    add("visor track", head(flat(visor_track(skin))), "darkmetal", (420, 100, 0))
    add("mask", head(flat(mask())), "mask", (420, 170, 44), 1.6)
    add("mask fittings", head(flat(mask_fittings(skin))), "darkmetal", (620, 150, 0), 1.2)
    tubes, joint = hose(body, head)
    add("hose", flat(tubes), "rubber", (2100, 420, 34), 0.9)
    add("connector", flat(joint), "steel", (240, 70, 0))
    return parts


# --------------------------------------------------------------------------
# The seat: a sled of the ACES II kind. Metres, hips at the origin, back along -Z.
# --------------------------------------------------------------------------
def solid(parts: list[Mesh]) -> Mesh:
    m = pk.join(parts)
    m.c = m.p.copy()
    return m.rigid("Hips")


def cushion(w, h, d, rows, cols, at, r=None) -> Mesh:
    """Quilted pad facing +Z."""
    n = 8
    u, v = np.linspace(-1, 1, cols * n + 1), np.linspace(-1, 1, rows * n + 1)
    grid = []
    for y in v:
        puff = np.abs(np.sin((u + 1) * 0.5 * cols * math.pi)) ** 0.45 * abs(math.sin((y + 1) * 0.5 * rows * math.pi)) ** 0.45
        side = smooth(1.0, 0.90, np.abs(u)) * smooth(1.0, 0.94, abs(y))
        grid.append(np.stack([u * w / 2, np.full_like(u, y * h / 2), d * side * (0.62 + 0.38 * puff)], 1))
    m = pk.grid(grid)
    if m.normals()[:, 2].mean() < 0:
        m.t = m.t[:, ::-1]
    return m.moved(np.eye(3) if r is None else r, at)


def plate_with(points, thick, axis_x) -> Mesh:
    """Flat plate in the Y-Z plane with this outline (y, z), at `axis_x`."""
    a = np.array(points, float)
    mid = a.mean(0)
    ring = lambda x, k: [(x, *(mid + (q - mid) * k)) for q in a]  # noqa: E731
    h = thick / 2
    return pk.outward(pk.grid([[(axis_x - h, *mid)] * len(a), ring(axis_x - h, 0.97), ring(axis_x - h * 0.4, 1.0), ring(axis_x + h * 0.4, 1.0), ring(axis_x + h, 0.97), [(axis_x + h, *mid)] * len(a)], close=True))


def rivets(points, normal, r=0.0042) -> list[Mesh]:
    return [turned([(0, 0), (r, 0), (r * 0.8, r * 0.5), (0, r * 0.65)], 6, p, normal) for p in points]


def seat() -> list[pg.Part]:
    parts: list[pg.Part] = []

    def add(name, m, mat, count, density=0.75):
        parts.append(pg.Part(name, flat(solid(m if isinstance(m, list) else [m])), mat, count, density))

    pan, back = -0.135, -0.175
    # Frame: two side beams, back shell, bucket.
    beam = [(-0.47, -0.06), (0.02, -0.05), (0.40, -0.115), (0.60, -0.15), (0.60, -0.31), (-0.44, -0.33), (-0.49, -0.18)]
    bucket = [(-0.47, 0.30), (-0.20, 0.34), (-0.075, 0.33), (-0.045, 0.27), (-0.035, 0.05), (0.02, -0.05), (-0.47, -0.06), (-0.49, 0.18)]
    add("sides", [plate_with(q, 0.020, s * 0.246) for s in (1, -1) for q in (beam, bucket)], "seatmetal", (440, 180, 64))
    add("shell", [block((0.480, 1.10, 0.030), 0.006, (0, 0.10, back - 0.065)), block((0.480, 0.026, 0.52), 0.006, (0, pan - 0.055, 0.045)), block((0.480, 0.30, 0.022), 0.005, (0, pan - 0.20, 0.300)),
                  block((0.480, 0.022, 0.50), 0.005, (0, -0.475, 0.04))], "seatmetal", (240, 140, 40))
    ribs = [block((0.030, 0.22, 0.012), 0.003, (s * x, pan - 0.20, 0.316)) for s in (1, -1) for x in (0.08, 0.19)]
    ribs += [block((0.44, 0.018, 0.016), 0.003, (0, y, back - 0.088)) for y in (-0.38, -0.18, 0.02, 0.22, 0.42)]
    add("ribs", ribs, "seatmetal", (420, 120, 0))
    bolts = [(s * 0.257, y, z) for s in (1, -1) for y, z in ((-0.42, 0.24), (-0.42, 0.0), (-0.42, -0.24), (-0.12, 0.28), (-0.10, 0.10), (-0.05, -0.12), (0.15, -0.16), (0.15, -0.28), (0.35, -0.18), (0.35, -0.29), (0.55, -0.20), (0.55, -0.28))]
    add("bolts", [q for p in bolts for q in rivets([p], (np.sign(p[0]), 0, 0))], "steel", (900, 0, 0))
    # Rails, rollers, catapult tube with its nozzle, and the pitch rocket below.
    rails = []
    for s in (1, -1):
        rails += [block((0.034, 1.24, 0.034), 0.005, (s * 0.150, 0.06, -0.300)), block((0.052, 1.24, 0.008), 0.002, (s * 0.150, 0.06, -0.318))]
        rails += [turned([(0, -0.016), (0.024, -0.016), (0.024, 0.016), (0, 0.016)], 14, (s * 0.186, y, -0.318), (1, 0, 0)) for y in (-0.40, 0.05, 0.52)]
    add("rails", rails, "steel", (620, 220, 32))
    barrel = [turned([(0, 0), (0.040, 0), (0.040, 0.02), (0.034, 0.03), (0.034, 1.02), (0.040, 1.03), (0.040, 1.07), (0, 1.07)], 18, (0, -0.52, -0.300), (0, 1, 0)),
              turned([(0.026, 0.0), (0.030, 0.0), (0.050, 0.085), (0.046, 0.085), (0.020, 0.0)], 18, (0, -0.51, -0.290), (0, -1, -0.45))]
    add("rocket", barrel, "burnt", (460, 170, 24))
    stapac = [turned([(0, 0), (0.046, 0), (0.046, 0.14), (0, 0.14)], 16, (-0.07, -0.515, 0.02), (1, 0, 0)), turned([(0.014, 0), (0.018, 0), (0.034, 0.05), (0.030, 0.05), (0.012, 0)], 14, (0.0, -0.545, 0.02), (0, -1, 0.1)),
              block((0.22, 0.05, 0.12), 0.008, (0, -0.505, -0.12))]
    add("pitch rocket", stapac, "burnt", (420, 120, 0))
    # Cushions.
    add("back pad", cushion(0.40, 0.50, 0.050, 3, 2, (0, 0.125, back - 0.045)), "cushion", (1500, 380, 40), 1.0)
    add("seat pad", cushion(0.41, 0.45, 0.055, 2, 2, (0, pan - 0.050, 0.075), pk.turn((1, 0, 0), -90)), "cushion", (1100, 300, 32), 1.0)
    # Parachute container that is the head rest, with its lid, straps and pad.
    box = [block((0.430, 0.300, 0.150), 0.030, (0, 0.600, -0.255)), block((0.440, 0.040, 0.160), 0.012, (0, 0.755, -0.255))]
    add("container", box, "container", (300, 130, 30), 0.9)
    add("head pad", cushion(0.24, 0.20, 0.045, 1, 2, (0, 0.610, -0.185)), "leatherpad", (560, 160, 16), 0.9)
    strap = [block((0.030, 0.315, 0.158), 0.006, (s * 0.150, 0.600, -0.255)) for s in (1, -1)] + [block((0.438, 0.026, 0.156), 0.006, (0, 0.520, -0.255))]
    add("container straps", strap, "webbing", (180, 80, 0))
    # Pitots, drogue gun, sequencer, bottles and lines.
    air = []
    for s in (1, -1):
        air += [block((0.030, 0.085, 0.050), 0.005, (s * 0.243, 0.690, -0.240)), tube([(s * 0.262, 0.700, -0.23), (s * 0.300, 0.725, -0.225), (s * 0.306, 0.728, -0.14)], (0.009, 0.008, 0.005), 8)]
    add("pitots", air, "steel", (260, 90, 0))
    add("drogue gun", [turned([(0, 0), (0.044, 0), (0.044, 0.02), (0.038, 0.025), (0.038, 0.17), (0.043, 0.175), (0.043, 0.19), (0.033, 0.19), (0.033, 0.15), (0, 0.15)], 18, (-0.292, 0.27, -0.235), (0, 1, -0.12)),
                       block((0.020, 0.10, 0.06), 0.004, (-0.262, 0.33, -0.235))], "darkmetal", (420, 130, 18))
    boxes = [block((0.040, 0.170, 0.110), 0.006, (0.276, 0.32, -0.235)), block((0.034, 0.105, 0.130), 0.005, (0.272, -0.28, 0.06)), block((0.030, 0.090, 0.080), 0.005, (-0.270, -0.28, 0.10))]
    boxes += [turned([(0, -0.055), (0.018, -0.05), (0.024, -0.04), (0.024, 0.055), (0.012, 0.07), (0.012, 0.085), (0, 0.085)], 14, (s * 0.280, 0.10, -0.24), (0, 1, 0)) for s in (1, -1)]
    add("boxes", boxes, "boxgrey", (420, 170, 20), 0.9)
    lines = []
    for s in (1, -1):
        lines.append(tube(spline([(s * 0.262, -0.24, 0.06), (s * 0.268, -0.10, -0.02), (s * 0.268, 0.03, -0.18), (s * 0.268, 0.16, -0.27), (s * 0.268, 0.30, -0.29)], 6), 0.0048, 6))
        lines.append(tube(spline([(s * 0.262, -0.30, 0.12), (s * 0.268, -0.35, 0.02), (s * 0.268, -0.36, -0.16), (s * 0.22, -0.40, -0.30)], 6), 0.0040, 6))
    add("lines", lines, "steel", (700, 160, 0), 0.5)
    # Guards for the arms, the handles and the belts.
    guard = [tube(spline([(s * 0.262, -0.085, 0.30), (s * 0.272, 0.055, 0.31), (s * 0.272, 0.095, 0.24), (s * 0.268, 0.090, 0.08), (s * 0.262, -0.02, 0.02)], 6), 0.0095, 8) for s in (1, -1)]
    add("arm guards", guard, "steel", (460, 130, 16))
    loop = [tube(spline([(s * 0.036, pan + 0.010, 0.285), (s * 0.040, 0.000, 0.315), (s * 0.028, 0.046, 0.326), (0, 0.055, 0.328)], 6), 0.0085, 9) for s in (1, -1)]
    side_pull = [tube(spline([(s * 0.262, -0.105, 0.290), (s * 0.268, -0.045, 0.350), (s * 0.268, -0.080, 0.385), (s * 0.262, -0.150, 0.335)], 6), 0.0080, 8) for s in (1, -1)]
    add("handles", loop + side_pull, "stripes", (720, 220, 20), 1.2)
    belts = []
    for s in (1, -1):
        belts.append(sweep(spline([(s * 0.10, 0.475, -0.195), (s * 0.105, 0.36, -0.130), (s * 0.10, 0.18, -0.105), (s * 0.12, 0.0, -0.095)], 6), (1, 0, 0), 0.044, 0.004))
        belts.append(sweep(spline([(s * 0.225, -0.10, -0.12), (s * 0.20, -0.095, 0.02), (s * 0.135, -0.090, 0.13), (s * 0.12, -0.092, 0.20)], 6), (s * 0.4, 0, 1), 0.044, 0.004))
    add("belts", belts, "webbing", (420, 130, 16), 0.9)
    add("buckles", [block((0.060, 0.050, 0.012), 0.004, (s * 0.12, y, z)) for s in (1, -1) for y, z in ((0.02, -0.088), (-0.085, 0.19))], "steel", (180, 60, 0))
    return parts


def kit() -> list[pg.Part]:
    """Survival kit that hangs on its line. Origin at the ring on top."""
    box = [block((0.37, 0.12, 0.32), 0.028, (0, -0.10, 0)), block((0.375, 0.022, 0.325), 0.008, (0, -0.045, 0))]
    straps = [block((0.034, 0.130, 0.328), 0.005, (x, -0.10, 0)) for x in (-0.11, 0.11)] + [block((0.378, 0.128, 0.034), 0.005, (0, -0.10, 0))]
    ring = [tube([(0.022 * math.cos(a), -0.012 + 0.022 * math.sin(a), 0) for a in np.linspace(0, 2 * math.pi, 15)], 0.0035, 6, caps=False)]
    return [pg.Part("box", flat(solid(box)), "container", (170, 90, 28)), pg.Part("straps", flat(solid(straps)), "webbing", (130, 90, 24)), pg.Part("ring", flat(solid(ring)), "steel", (170, 40, 0))]


def raft() -> list[pg.Part]:
    """One-man raft, inflated. Origin in the middle of the floor; it is long along Z."""
    n, k = 44, 12
    rows = []
    for a in np.arange(n) * 2 * math.pi / n:
        # Narrow at the feet.
        x, z = 0.40 * math.sin(a) * (1 - 0.22 * smooth(-0.2, 1.0, math.cos(a))), 0.70 * math.cos(a)
        out = unit(V(math.sin(a) / 0.42, 0, math.cos(a) / 0.70))
        r = 0.128 + 0.018 * float(smooth(0.2, -0.9, math.cos(a))) + 0.0025 * math.cos(11 * a)
        rows.append([V(x, 0.10, z) + r * (math.cos(b) * out + math.sin(b) * V(0, 1, 0)) for b in np.arange(k) * 2 * math.pi / k])
    ring = pk.grid([*rows, rows[0]], close=True)
    a = np.arange(28) * 2 * math.pi / 28
    disc = [[(0.43 * f * math.sin(q) * (1 - 0.22 * float(smooth(-0.2, 1.0, math.cos(q)))), 0.02 + 0.018 * math.sin(9 * f + 2 * q) * f * (1 - f) * 4, 0.73 * f * math.cos(q)) for q in a] for f in (0, 0.2, 0.4, 0.6, 0.8, 1.0)]
    floor = pk.grid(disc, close=True)
    line = tube([(0.555 * math.sin(q) * (1 - 0.18 * float(smooth(-0.2, 1.0, math.cos(q)))), 0.14 + 0.018 * math.cos(16 * q), 0.835 * math.cos(q)) for q in np.linspace(0, 2 * math.pi, 65)], 0.005, 5, caps=False)
    return [pg.Part("ring", flat(solid([ring])), "raft", (1000, 420, 88), 0.6), pg.Part("floor", flat(solid([floor])), "raftfloor", (280, 110, 26), 0.4), pg.Part("line", flat(solid([line])), "webbing", (640, 160, 0), 0.4)]


def lobes(body: pb.Body) -> list[pg.Part]:
    """The life preserver, inflated: a lobe on each side of the chest that meets the other behind the neck."""
    parts = []
    for s in (1, -1):
        pts = [body.at((s * 1.30, 2.60, 0.95)) + V(s * 0.05, 0, 0.075), body.at((s * 0.95, 3.70, 1.35)) + V(s * 0.035, 0, 0.088), body.at((s * 0.85, 4.80, 1.0)) + V(s * 0.03, 0.03, 0.085),
               body.at((s * 0.95, 5.50, 0.35)) + V(s * 0.028, 0.085, 0.015), body.at((s * 0.45, 5.65, -0.55)) + V(0, 0.070, -0.055), body.at((0, 5.6, -0.7)) + V(0, 0.075, -0.075)]
        path = spline(pts, 5)
        t = np.linspace(0, 1, len(path))
        r = 0.088 * np.clip(np.sin(math.pi * np.clip(t * 0.86 + 0.09, 0, 1)), 0.35, 1) ** 0.6
        m = tube(path, r * (1 - 0.25 * smooth(0.55, 0.9, t)), 14)
        m.c = m.p / DM
        parts.append(pg.Part("lobe", flat(m.rigid("Chest")), "lobe", (440, 140, 28)))
    return parts
